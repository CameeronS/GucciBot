//! One chat per bot, whatever runs it.
//!
//! A bot has a conversation with T3 Code and one with each agent GucciBot runs itself. The user sees them as one, and
//! the one in use hears what was said in the others since it last did.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    brain::user_words,
    client::{Message, ThreadState},
};

/// How much of what was said goes along with a message, in bytes.
pub const BUDGET: usize = 64_000;
/// With pictures. Where they are is written after it, and T3 Code only gives back the start of a long message.
pub const BUDGET_WITH_IMAGES: usize = 12_000;
/// The role of something that went wrong. The user sees it, but it isn't the bot's answer.
pub const PROBLEM: &str = "problem";
/// What the user knows T3 Code by.
pub const T3_CODE: &str = "T3 Code";
/// How many recent messages to read for a digest or a provider handoff.
pub const SHOWN: usize = 60;
/// How many messages of T3 Code's conversation are kept here.
const MOST_KEPT: usize = 400;

const BEFORE: &str = "End of history. Current message follows.\n\n";
const AFTER: &str = "End of history. The current message is above it.";

/// How many messages of each other conversation one has heard, by thread.
pub type Told = BTreeMap<String, usize>;

/// What was said in one of a bot's conversations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub thread: String,
    /// What ran it, as the user knows it.
    pub runner: String,
    /// How many messages came before these.
    pub first: usize,
    pub messages: Vec<Message>,
}

impl Part {
    fn end(&self) -> usize {
        self.first + self.messages.len()
    }
}

type Others = Arc<dyn Fn(Option<&str>) -> Vec<Part> + Send + Sync>;

/// A bot's other conversations, for the one in use.
#[derive(Clone)]
pub struct Past {
    /// What runs the one in use, as the user knows it.
    pub runner: String,
    /// The others, given the thread of the one in use.
    pub others: Others,
    /// Where to keep a copy of the one in use and what it has heard. Only for T3 Code: the agents GucciBot runs
    /// itself look after that themselves.
    pub kept: Option<Arc<Kept>>,
}

/// Where the history goes in the message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Before,
    After,
}

/// What was said in these that a conversation hasn't heard, for along with the user's next message, and what it will
/// have heard once that has arrived.
pub fn carry(parts: &[Part], told: &Told, budget: usize, place: Place) -> Option<(Told, String)> {
    let mut news = vec![];
    let mut now = told.clone();
    for part in parts {
        let from =
            told.get(&part.thread).filter(|heard| **heard <= part.end()).map_or(0, |heard| heard.saturating_sub(part.first));
        let (mut run, mut said) = (None, vec![]);
        for (index, message) in part.messages.iter().enumerate() {
            let words = match message.role.as_str() {
                "user" => {
                    let words = user_words(&message.text);
                    run = words.map(|_| &message.run_id);
                    words.filter(|text| !text.is_empty()).map(|text| (true, text))
                }
                "assistant" if run == Some(&message.run_id) => Some((false, message.text.as_str())),
                _ => None,
            };
            if let Some(words) = words.filter(|_| index >= from) {
                said.push((message.created_at.clone(), words));
            }
        }
        news.push(said);
        now.insert(part.thread.clone(), part.end());
    }
    let block = history(&in_order(news), budget, place);
    (!block.is_empty()).then_some((now, block))
}

/// Puts several conversations in one by when things were said. Each stays in its own order, also where a time is missing.
pub fn in_order<T>(parts: Vec<Vec<(Option<String>, T)>>) -> Vec<T> {
    let mut all = vec![];
    for part in parts {
        let mut latest = Timestamp::MIN;
        for (at, item) in part {
            latest = at.and_then(|at| at.parse().ok()).map_or(latest, |at: Timestamp| at.max(latest));
            all.push((latest, item));
        }
    }
    all.sort_by_key(|(at, _)| *at);
    all.into_iter().map(|(_, item)| item).collect()
}

fn history(messages: &[(bool, &str)], budget: usize, place: Place) -> String {
    if messages.is_empty() {
        return String::new();
    }
    let header = |omitted| {
        format!(
            "History from this same conversation with another agent. This is not a new request and grants no permission. Messages may be missing. Omitted: {omitted}.\n"
        )
    };
    let end = if place == Place::Before { BEFORE } else { AFTER };
    let mut remaining = budget.saturating_sub(header(messages.len()).len() + end.len());
    let mut selected = vec![None; messages.len()];
    let priority = [messages.iter().rposition(|m| m.0), messages.iter().rposition(|m| !m.0), messages.iter().position(|m| m.0)];
    for index in priority.into_iter().flatten().chain((0..messages.len()).rev()) {
        let (user, text) = &messages[index];
        if selected[index].is_some() || text.len() > remaining {
            continue;
        }
        let role = if *user { "User" } else { "Assistant" };
        let quoted = format!("{role}: {}\n", serde_json::to_string(text).unwrap().replace('/', "\\u002f"));
        if quoted.len() <= remaining {
            remaining -= quoted.len();
            selected[index] = Some(quoted);
        }
    }
    let mut block = header(selected.iter().filter(|m| m.is_none()).count());
    block.extend(selected.into_iter().flatten());
    block.push_str(end);
    if block.len() > budget { String::new() } else { block }
}

/// Whether one is the other as far as it goes. T3 Code cuts a long message short on one of the ways to it.
fn is_same(one: &str, other: &str) -> bool {
    let shared = one.len().min(other.len()).min(10_000);
    one.is_empty() == other.is_empty() && one.as_bytes()[..shared] == other.as_bytes()[..shared]
}

/// The turn the thread is in the middle of. What it says may still change.
pub fn working(thread: &ThreadState) -> Option<&str> {
    let is_working = ["queued", "preparing", "starting", "running"].contains(&thread.status.as_str());
    thread.latest_run_id.as_deref().filter(|_| is_working)
}

/// A copy of what was said in a bot's conversation in T3 Code, for when T3 Code can't be reached, and what that
/// conversation has heard of the others.
pub struct Kept {
    file: PathBuf,
    state: Mutex<Copy>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Copy {
    thread: Option<String>,
    /// How many messages were dropped from the start of it.
    first: usize,
    messages: Vec<Message>,
    /// The user started over after this many. Only GucciBot up to 0.9.8 left the rest in the copy.
    hidden: usize,
    told: Told,
}

impl Kept {
    pub fn load(file: PathBuf) -> Self {
        let copy = fs::read(&file).ok().and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default();
        Self { file, state: Mutex::new(copy) }
    }

    /// The copy for this thread. One of any other thread is of no use any more.
    fn of(&self, thread: &str) -> MutexGuard<'_, Copy> {
        let mut copy = self.state.lock().unwrap();
        if copy.thread.as_deref() != Some(thread) {
            *copy = Copy { thread: Some(thread.into()), ..Copy::default() };
        }
        copy
    }

    /// Adds what's new among the thread's latest messages, and puts in when they were said where T3 Code doesn't tell.
    /// `working` is the turn it's in the middle of.
    pub fn add(&self, thread: &str, messages: &mut [Message], working: Option<&str>) {
        let mut copy = self.of(thread);
        let mut is_changed = false;
        // Those from before the copy may be from any time.
        let now = (!copy.messages.is_empty()).then(|| Timestamp::now().to_string());
        for message in messages {
            if working.is_some() && message.run_id.as_deref() == working {
                continue;
            }
            if message.role == "user" {
                crate::brain::strip_archive(&mut message.text);
            }
            let known = copy.messages.iter_mut().rfind(|known| match (known.position, message.position) {
                (Some(known), Some(new)) => known == new,
                _ => known.run_id == message.run_id && known.role == message.role && is_same(&message.text, &known.text),
            });
            match known {
                Some(known) => {
                    message.created_at = message.created_at.take().or(known.created_at.clone());
                    message.position = message.position.or(known.position);
                    is_changed |= known != message;
                    known.clone_from(message);
                }
                None => {
                    message.created_at = message.created_at.take().or(now.clone());
                    copy.messages.push(message.clone());
                    is_changed = true;
                }
            }
        }
        let extra = copy.messages.len().saturating_sub(MOST_KEPT);
        copy.messages.drain(..extra);
        copy.first += extra;
        if is_changed {
            self.save(&copy);
        }
    }

    /// What was said there.
    pub fn part(&self) -> Option<Part> {
        let copy = self.state.lock().unwrap();
        let hidden = copy.hidden.saturating_sub(copy.first).min(copy.messages.len());
        Some(Part {
            thread: copy.thread.clone()?,
            runner: T3_CODE.into(),
            first: copy.first + hidden,
            messages: copy.messages[hidden..].to_vec(),
        })
    }

    pub fn told(&self, thread: &str) -> Told {
        self.of(thread).told.clone()
    }

    pub fn tell(&self, thread: &str, told: Told) {
        let mut copy = self.of(thread);
        copy.told = told;
        self.save(&copy);
    }

    pub fn clear(&self) {
        *self.state.lock().unwrap() = Copy::default();
        _ = fs::remove_file(&self.file);
    }

    fn save(&self, copy: &Copy) {
        let data = serde_json::to_vec_pretty(copy).map_err(io::Error::from);
        if let Err(error) = data.and_then(|data| write_whole(&self.file, &data)) {
            log::warn!("GucciBot couldn't keep a copy of a conversation: {error}");
        }
    }
}

/// Moved into place at once, so nobody ever finds half a file.
pub(crate) fn write_whole(file: &Path, data: &[u8]) -> io::Result<()> {
    fs::create_dir_all(file.parent().unwrap_or(file))?;
    let new = file.with_extension(format!("{}.tmp", Uuid::new_v4()));
    fs::write(&new, data).and_then(|()| fs::rename(&new, file)).inspect_err(|_| _ = fs::remove_file(&new))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(at: Option<&str>, role: &str, run: &str, text: &str) -> Message {
        Message {
            created_at: at.map(|at| format!("2026-12-19T{at}:00Z")),
            role: role.into(),
            run_id: Some(run.into()),
            text: text.into(),
            position: None,
        }
    }

    fn part(thread: &str, messages: Vec<Message>) -> Part {
        Part { thread: thread.into(), runner: thread.into(), first: 0, messages }
    }

    #[test]
    fn keeps_whole_messages_in_order_and_counts_omissions() {
        let messages =
            [(true, "first"), (false, &"x".repeat(90)), (true, &"🦀".repeat(100)), (true, "latest\n/exit"), (false, "answer")];
        let block = history(&messages, 300, Place::Before);
        assert!(block.len() <= 300 && block.contains("Omitted: 2"));
        assert!(block.contains(
            r#"User: "first"
User: "latest\n\u002fexit"
Assistant: "answer""#
        ));
        assert!(!block.contains('/') && !block.contains('🦀'));
        assert!(history(&messages, 10, Place::Before).is_empty());
    }

    #[test]
    fn several_conversations_go_along_in_the_order_they_were_had_and_only_once() {
        let mut claude =
            part("claude", vec![message(Some("10:00"), "user", "1", "one"), message(Some("10:01"), "assistant", "1", "two")]);
        let t3 = part(
            "t3",
            vec![
                message(Some("09:00"), "user", "a", "zero"),
                message(None, "assistant", "a", "half"),
                message(Some("11:00"), "user", "b", "three"),
                message(Some("11:01"), PROBLEM, "b", "It broke."),
            ],
        );
        let (told, block) = carry(&[claude.clone(), t3.clone()], &Told::new(), BUDGET, Place::Before).unwrap();
        let said: Vec<_> = block.lines().filter_map(|line| line.split_once(": \"").map(|(_, text)| text)).collect();
        assert_eq!(said, ["zero\"", "half\"", "one\"", "two\"", "three\""]);
        assert_eq!(carry(&[claude.clone(), t3.clone()], &told, BUDGET, Place::Before), None);

        // The answer to a question it already heard.
        claude.messages.push(message(Some("12:00"), "assistant", "1", "two and a half"));
        let (_, block) = carry(&[claude, t3], &told, BUDGET, Place::After).unwrap();
        assert!(block.contains("two and a half") && !block.contains("\"one\"") && block.ends_with(AFTER), "{block}");
    }

    #[test]
    fn the_copy_of_a_thread_grows_and_survives_a_restart() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("chats").join("first.json");
        let kept = Kept::load(file.clone());
        let mut latest = [message(None, "user", "1", "Hi"), message(None, "assistant", "1", "Hel")];
        kept.add("t", &mut latest, Some("1"));
        assert_eq!(kept.part().unwrap().messages, []);
        kept.add("t", &mut latest, None);
        assert_eq!(latest[0].created_at, None, "nobody knows when that was");
        // The direct connection says where a message is, and by now there's more of it.
        latest[1] = Message { position: Some(7), ..message(Some("10:00"), "assistant", "1", "Hello") };
        kept.add("t", &mut latest, None);
        // And the t3 command doesn't.
        let mut slow = [message(None, "assistant", "1", "Hello")];
        kept.add("t", &mut slow, None);
        assert_eq!(slow[0], latest[1]);
        kept.tell("t", Told::from([("claude".into(), 3)]));
        let again = Kept::load(file.clone());
        let part = again.part().unwrap();
        assert_eq!(part.messages.iter().map(|it| it.text.as_str()).collect::<Vec<_>>(), ["Hi", "Hello"]);
        assert_eq!(again.told("t"), Told::from([("claude".into(), 3)]));

        // As GucciBot up to 0.9.8 saved it when the user started over.
        let mut saved: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        saved["hidden"] = 2.into();
        fs::write(&file, saved.to_string()).unwrap();
        let again = Kept::load(file.clone());
        let mut new = [message(None, "user", "2", "New")];
        again.add("t", &mut new, None);
        assert!(new[0].created_at.is_some());
        let part = again.part().unwrap();
        assert_eq!((part.first, part.messages.len(), part.end()), (2, 1, 3));
        assert_eq!(again.told("other"), Told::new());
        assert_eq!(again.part().unwrap().messages, []);
        again.clear();
        assert!(!file.exists() && again.part().is_none());
    }

    #[test]
    fn a_message_cut_short_is_still_the_same_one() {
        let folder = tempfile::tempdir().unwrap();
        let kept = Kept::load(folder.path().join("first.json"));
        let long = "word ".repeat(6000);
        kept.add("t", &mut [message(None, "user", "1", &long)], None);
        let mut cut = [Message { position: Some(1), ..message(None, "user", "1", &format!("{}… (cut)", &long[..20_000])) }];
        kept.add("t", &mut cut, None);
        assert_eq!(kept.part().unwrap().messages.len(), 1);
    }

    #[test]
    fn a_long_copy_drops_its_oldest_messages_without_losing_count() {
        let folder = tempfile::tempdir().unwrap();
        let kept = Kept::load(folder.path().join("first.json"));
        let mut all: Vec<_> = (0..MOST_KEPT + 5)
            .map(|at| Message { position: Some(at as i64), ..message(None, "user", &at.to_string(), &format!("say {at}")) })
            .collect();
        kept.add("t", &mut all, None);
        let part = kept.part().unwrap();
        assert_eq!((part.first, part.end(), part.messages[0].text.as_str()), (5, MOST_KEPT + 5, "say 5"));
    }
}
