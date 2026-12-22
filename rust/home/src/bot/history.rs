mod reports;

use std::{fs, path::PathBuf, rc::Rc};

use guccibot_core::{
    brain::{Brain, HistoryCursor, Kind, PAGE_BYTES, PAGE_TURNS},
    orders::ThreadRef,
    roster::Profile,
};
use serde::{Deserialize, Serialize};

use super::{Bots, Setup, State, write_whole};
use crate::view::{Earlier, Line};

#[derive(Default)]
pub(super) struct Pages {
    read: Rc<()>,
    earlier: Option<(Rc<HistoryCursor>, Earlier)>,
    prepended: usize,
    reports: Option<reports::Reports>,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    thread: ThreadRef,
    lines: Vec<SavedLine>,
}

#[derive(Serialize, Deserialize)]
struct SavedLine {
    created_at: Option<String>,
    kind: Kind,
    text: String,
    image_count: usize,
}

impl Setup {
    pub(super) fn page(&self, bot: &str) -> PathBuf {
        self.support.join("pages").join(format!("{bot}.json"))
    }

    pub(super) fn forget_page(&self, bot: &str) {
        _ = fs::remove_file(self.page(bot));
    }

    fn save_page(&self, bot: &str, thread: ThreadRef, lines: &[Line]) {
        let lines = lines
            .iter()
            .filter(|line| line.kind != Kind::Found)
            .map(|line| SavedLine {
                created_at: line.created_at.clone(),
                kind: line.kind.clone(),
                text: line.text.clone(),
                image_count: line.image_count,
            })
            .collect();
        if let Ok(data) = serde_json::to_vec(&Saved { thread, lines })
            && let Err(error) = write_whole(&self.page(bot), &data)
        {
            log::warn!("Couldn't save the latest chat page: {error}");
        }
    }
}

impl State {
    pub(super) fn saved_lines(&mut self, setup: &Setup, bot: &Profile) -> Option<Vec<Line>> {
        let saved: Saved = serde_json::from_slice(&fs::read(setup.page(&bot.id)).ok()?).ok()?;
        if Some(&saved.thread.id) != bot.thread.as_ref() || saved.thread.environment != bot.home {
            return None;
        }
        Some(
            saved
                .lines
                .into_iter()
                .map(|line| {
                    self.last_line += 1;
                    Line {
                        id: self.last_line,
                        created_at: line.created_at,
                        kind: line.kind,
                        text: line.text,
                        image_count: line.image_count,
                        images: vec![],
                    }
                })
                .collect(),
        )
    }

    pub(super) fn earlier(&self) -> Option<Earlier> {
        let pages = self.pages.get(&self.view.shown().id)?;
        pages.earlier.as_ref().map(|(_, status)| *status).or_else(|| pages.reports.as_ref()?.earlier())
    }
}

impl Bots {
    pub(super) fn save_reply(&self, id: &str) {
        let state = self.now();
        if state.current() != id {
            return;
        }
        let Some(thread) = state.brain.as_ref().and_then(Brain::thread) else { return };
        let start = state.pages.get(id).map_or(0, |pages| pages.prepended);
        let lines = &state.view.lines[start..];
        let (mut from, mut bytes, mut turns) = (lines.len(), 0, 0);
        for (i, line) in lines.iter().enumerate().rev() {
            bytes += line.text.len();
            if matches!(line.kind, Kind::User | Kind::News(_)) {
                if turns > 0 && (turns == PAGE_TURNS || bytes > PAGE_BYTES) {
                    break;
                }
                turns += 1;
                from = i;
            }
        }
        if from < lines.len() {
            self.setup.save_page(id, thread, &lines[from..]);
        }
    }

    pub(super) async fn history(&self, id: &str, brain: &Brain) -> Option<Vec<Line>> {
        let read = Rc::new(());
        {
            let state = &mut *self.state.borrow_mut();
            if state.current() != id && state.view.shown().id != id {
                return None;
            }
            state.pages.entry(id.into()).or_default().read = read.clone();
        }
        let page = brain.history_page().await.ok()?;
        let mut lines = self.display(page.lines);
        let state = &mut *self.change();
        let pages = state.pages.get_mut(id)?;
        if !Rc::ptr_eq(&read, &pages.read) || !state.brains.get(id).is_some_and(|known| known.is_same(brain)) {
            return None;
        }
        if let Some(thread) = brain.thread() {
            self.setup.save_page(id, thread, &lines);
        }
        if pages.prepended > 0
            && let Some(previous) = state.view.lines_for(id)
            && let Some(join) = (pages.prepended..previous.len()).find(|&at| {
                let tail = &previous[at..];
                tail.len() <= lines.len()
                    && tail
                        .iter()
                        .zip(&lines)
                        .all(|(old, new)| old.created_at == new.created_at && old.kind == new.kind && old.text == new.text)
            })
        {
            lines.splice(..0, previous[..join].iter().cloned());
            pages.prepended = join;
        } else {
            pages.earlier = page.earlier.map(|cursor| (Rc::new(cursor), Earlier::Ready));
            pages.prepended = 0;
        }
        Some(lines)
    }

    pub(super) fn load_earlier(self: &Rc<Self>, id: String) {
        let (brain, cursor) = {
            let state = &mut *self.change();
            if state.view.shown().id != id {
                return;
            }
            if let Some(reports) = state.pages.get_mut(&id).and_then(|pages| pages.reports.as_mut()) {
                reports.load_earlier(&self.setup, &id, &mut state.last_line);
            }
            let Some(brain) = state.brains.get(&id).cloned() else { return };
            let Some((cursor, status)) = state.pages.get_mut(&id).and_then(|pages| pages.earlier.as_mut()) else { return };
            if *status == Earlier::Loading {
                return;
            }
            *status = Earlier::Loading;
            (brain, cursor.clone())
        };
        let this = self.clone();
        self.spawn(async move {
            let result = brain.earlier(&cursor).await;
            let lines = result.map(|page| (this.display(page.lines), page.earlier));
            let state = &mut *this.change();
            let Some(pages) = state.pages.get_mut(&id) else { return };
            let Some((current, status)) = &mut pages.earlier else { return };
            if !Rc::ptr_eq(current, &cursor) {
                return;
            }
            let Ok((older, next)) = lines else {
                *status = Earlier::Failed;
                return;
            };
            let Some(lines) = state.view.lines_for(&id) else { return };
            pages.prepended += older.len();
            lines.splice(..0, older);
            pages.earlier = next.map(|cursor| (Rc::new(cursor), Earlier::Ready));
        });
    }
}
