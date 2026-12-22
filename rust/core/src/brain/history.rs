use std::collections::HashMap;

use super::{Brain, Input, Kind, Line, STILL_TALKING, TYPED_MARKER, conversation, find};
use crate::{
    Error, Result,
    client::{Message, Snapshot},
    handoff::{self, PROBLEM, Part},
    orders::ThreadRef,
    provider::Before,
};

pub const PAGE_TURNS: usize = 24;
pub const PAGE_BYTES: usize = 64 * 1024;
const READ: usize = 60;

#[derive(Clone, Debug)]
pub struct HistoryPage {
    /// Oldest first, ready to prepend.
    pub lines: Vec<Line>,
    pub earlier: Option<HistoryCursor>,
}

#[derive(Clone, Debug)]
pub struct HistoryCursor {
    thread: Option<ThreadRef>,
    before: Option<Before>,
    unread: Vec<Message>,
    activity: Vec<crate::activity::Step>,
    other_ends: HashMap<String, usize>,
    next_speaker: (String, Option<String>),
}

impl Brain {
    pub async fn history_page(&self) -> Result<HistoryPage> {
        self.page(None).await
    }

    pub async fn earlier(&self, cursor: &HistoryCursor) -> Result<HistoryPage> {
        self.page(Some(cursor)).await
    }

    async fn page(&self, cursor: Option<&HistoryCursor>) -> Result<HistoryPage> {
        let thread = self.thread();
        if cursor.is_some_and(|cursor| cursor.thread != thread) {
            return Err(Error::new("This conversation has changed."));
        }
        let past = self.state().past.clone();
        let runner = past.as_ref().map(|past| past.runner.clone()).unwrap_or_default();
        let mut parts = past.map(|past| (past.others)(thread.as_ref().map(|thread| thread.id.as_str()))).unwrap_or_default();
        for part in &mut parts {
            if let Some(cursor) = cursor {
                let end = cursor.other_ends.get(&part.thread).copied().unwrap_or_default();
                part.messages.truncate(end.saturating_sub(part.first));
            }
            for message in &mut part.messages {
                if message.role == PROBLEM {
                    message.role = "assistant".into();
                }
            }
        }
        let own = parts.len();
        let mut before = cursor.and_then(|cursor| cursor.before);
        let mut next = cursor.map(|cursor| cursor.next_speaker.clone()).unwrap_or_else(|| (runner.clone(), None));
        parts.push(Part {
            thread: thread.as_ref().map(|thread| thread.id.clone()).unwrap_or_default(),
            runner,
            first: 0,
            messages: cursor.map(|cursor| cursor.unread.clone()).unwrap_or_default(),
        });

        let mut activity = cursor.map(|c| c.activity.clone()).unwrap_or_default();
        let mut read = cursor.is_none();
        let (mut turns, mut bytes) = (Vec::new(), 0);
        loop {
            if read && let Some(thread) = &thread {
                let page = self.client().read_with_activity(thread, READ, before).await.map_err(|error| self.seen_afar(error))?;
                let newer = std::mem::take(&mut activity);
                crate::activity::merge(&mut activity, page.snapshot.activity.into_iter().chain(newer));
                let Snapshot { thread: now, mut messages, .. } = page.snapshot;
                if self.thread().as_ref() != Some(thread) {
                    return Err(Error::new("This conversation has changed."));
                }
                if before.is_none() {
                    self.keep(&thread.id, &now, &mut messages);
                }
                messages.append(&mut parts[own].messages);
                parts[own].messages = messages;
                before = page.earlier;
            }
            let order = turn_order(&parts, before.is_some());
            for (index, start) in order.into_iter().rev() {
                let part = &mut parts[index];
                let messages = part.messages[start..].to_vec();
                let mut steps = vec![];
                if index == own {
                    for run in messages.iter().filter_map(|m| m.run_id.as_ref()) {
                        steps.extend(activity.extract_if(.., |step| &step.run == run));
                    }
                }
                let mut lines = if index == own { self.display(messages) } else { conversation(messages, |_| vec![]) };
                let size = lines.iter().map(|line| line.text.len()).sum::<usize>();
                if !lines.is_empty() && !turns.is_empty() && (turns.len() == PAGE_TURNS || bytes + size > PAGE_BYTES) {
                    activity.extend(steps);
                    break;
                }
                part.messages.truncate(start);
                if lines.is_empty() {
                    continue;
                }
                if !steps.is_empty() {
                    let at = usize::from(matches!(lines[0].kind, Kind::User | Kind::News(_) | Kind::Note));
                    lines.insert(
                        at,
                        Line {
                            created_at: lines[0].created_at.clone(),
                            kind: Kind::Activity(steps),
                            text: String::new(),
                            input: Input::Spoken,
                            image_count: 0,
                        },
                    );
                }
                bytes += size;
                let (runner, at) = std::mem::replace(&mut next, (part.runner.clone(), lines[0].created_at.clone()));
                if runner != part.runner {
                    lines.push(Line {
                        created_at: at,
                        kind: Kind::Moved(runner),
                        text: String::new(),
                        input: Input::Spoken,
                        image_count: 0,
                    });
                }
                turns.push(lines);
            }
            if !turns.is_empty() || before.is_none() {
                break;
            }
            read = true;
        }

        let unread = parts.pop().unwrap().messages;
        let has_user = |messages: &[Message]| messages.iter().any(|message| message.role == "user");
        let other_ends: HashMap<_, _> = parts
            .into_iter()
            .filter(|part| has_user(&part.messages))
            .map(|part| (part.thread, part.first + part.messages.len()))
            .collect();
        let more = before.is_some() || !other_ends.is_empty() || has_user(&unread);
        let earlier = more.then_some(HistoryCursor { thread, before, unread, activity, other_ends, next_speaker: next });
        Ok(HistoryPage { lines: turns.into_iter().rev().flatten().collect(), earlier })
    }
}

fn turn_order(parts: &[Part], has_earlier: bool) -> Vec<(usize, usize)> {
    let own = parts.len() - 1;
    let mut starts = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        let mut turns = vec![];
        for (start, message) in part.messages.iter().enumerate() {
            if message.role != "user" {
                continue;
            }
            let previous = start.checked_sub(1).map(|i| &part.messages[i]);
            if (!turns.is_empty() || (index == own && has_earlier)) && continues_turn(message, previous) {
                continue;
            }
            turns.push((message.created_at.clone(), (index, start)));
        }
        starts.push(turns);
    }
    let mut order = handoff::in_order(starts);
    if has_earlier {
        // Until we read more of our own thread we can't place anything older in another one.
        let first = order.iter().position(|&(index, _)| index == own).unwrap_or(order.len());
        order.drain(..first);
    }
    order
}

fn continues_turn(message: &Message, previous: Option<&Message>) -> bool {
    // A user message at a read boundary may have steered a run that began on the previous page.
    (message.run_id.is_some() && previous.is_none_or(|old| old.run_id == message.run_id))
        || (find(&message.text, STILL_TALKING).is_some() && find(&message.text, TYPED_MARKER).is_none())
}
