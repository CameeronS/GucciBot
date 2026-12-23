//! A bot's conversations on their way to another home. The agent's own session stays where it ran, so in the new home
//! nobody goes on in these: the bot's next conversation is handed them, as after any change of what runs it.

use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{Direct, Model, Said, Saved, Thread};
use crate::{
    Result,
    brain::strip_archive,
    client::{Message, T3Client},
    handoff::{self, T3_CODE, Told},
    lasting,
    orders::ThreadRef,
    provider::Provider,
};

/// How many messages to ask T3 Code for at once.
const READ: usize = 60;

#[derive(Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Carried(Saved);

impl Carried {
    /// One that T3 Code ran.
    pub fn from_t3_code(thread: &str, messages: Vec<Message>) -> Self {
        let said = |Message { created_at, role, run_id, mut text, .. }: Message| {
            if role == "user" {
                strip_archive(&mut text);
            }
            let run = run_id.unwrap_or_default();
            Said { created_at, role, agent_id: Some(run.clone()), run, text }
        };
        let at = |message: Option<&Message>| message.and_then(|it| it.created_at.clone());
        let now = || Timestamp::now().to_string();
        Self(Saved {
            id: thread.into(),
            title: T3_CODE.into(),
            folder: Default::default(),
            model: Model {
                provider: T3_CODE.into(),
                provider_name: T3_CODE.into(),
                slug: String::new(),
                name: String::new(),
                is_legacy: false,
                fast_option: None,
            },
            created_at: at(messages.first()).unwrap_or_else(now),
            updated_at: at(messages.last()).unwrap_or_else(now),
            archived: false,
            is_round: false,
            has_begun: true,
            conversation: None,
            told: Told::new(),
            delivered: None,
            pending: None,
            runs: vec![],
            messages: messages.into_iter().map(said).collect(),
        })
    }

    pub fn id(&self) -> &str {
        &self.0.id
    }
}

/// Everything T3 Code still has of a conversation, and whether that's all there was. Nothing while an agent works there.
pub async fn read_whole(client: &T3Client, thread: &ThreadRef) -> Result<Option<(Vec<Message>, bool)>> {
    let (mut pages, mut before) = (vec![], None);
    loop {
        let is_first = before.is_none();
        let page = client.read_with_activity(thread, READ, before).await?;
        if is_first && handoff::working(&page.snapshot.thread).is_some() {
            return Ok(None);
        }
        // Without the connection there's only the end of it.
        let is_whole = client.connection.is_some() || page.snapshot.messages.len() < READ;
        pages.push(page.snapshot.messages);
        before = page.earlier;
        if before.is_none() {
            return Ok(Some((pages.into_iter().rev().flatten().collect(), is_whole)));
        }
    }
}

impl Direct {
    /// The conversations of the bot in this folder that its chat is made of.
    pub fn carried(&self, folder: &Path) -> Vec<Carried> {
        let state = self.lock();
        let own = state.threads.values().filter(|thread| thread.belongs_to(folder));
        let as_text = |saved: &Saved| Saved {
            folder: Default::default(),
            conversation: None,
            told: Told::new(),
            pending: None,
            ..saved.clone()
        };
        let mut own: Vec<_> = own.map(|thread| Carried(as_text(&thread.saved))).collect();
        own.sort_by(|one, other| one.id().cmp(other.id()));
        own
    }

    /// Adds these to what the bot in this folder has, and returns the ids of the new ones. What was said here since stays.
    pub fn take_in(&self, folder: &Path, carried: Vec<Carried>) -> io::Result<Vec<String>> {
        let mut added = vec![];
        for Carried(mut new) in carried {
            if Path::new(&new.id).file_name() != Some(new.id.as_ref()) {
                return self.leave_out(&added, io::Error::other("A chat has a name that can't be used."));
            }
            (new.folder, new.archived) = (folder.into(), false);
            let mut state = self.lock();
            let known = state.threads.get(&new.id).map(|known| &known.saved);
            match known {
                Some(known) if known.folder != folder => new.id = Uuid::new_v4().to_string(),
                Some(known) if !known.archived && known.messages.len() >= new.messages.len() => continue,
                _ => {}
            }
            if let Err(error) = self.persist(&new).and_then(|()| lasting::settle(&self.file(&new.id))) {
                if !state.threads.contains_key(&new.id) {
                    _ = fs::remove_file(self.file(&new.id));
                }
                drop(state);
                return self.leave_out(&added, error);
            }
            let id = new.id.clone();
            if state.threads.insert(id.clone(), Thread::new(new)).is_none() {
                added.push(id);
            }
            state.is_changed = true;
        }
        lasting::settle_name(&self.file(""));
        Ok(added)
    }

    fn file(&self, id: &str) -> PathBuf {
        self.folder.join(format!("{id}.json"))
    }

    fn leave_out<T>(&self, added: &[String], why: io::Error) -> io::Result<T> {
        added.iter().for_each(|id| self.forget_thread(id));
        Err(why)
    }

    /// The bot started over elsewhere, so of its conversations here only these are still part of its chat.
    pub fn put_away_others(&self, folder: &Path, known: &HashSet<String>) {
        let mut state = self.lock();
        let old: Vec<_> = state
            .threads
            .values_mut()
            .filter(|thread| thread.belongs_to(folder) && !known.contains(&thread.saved.id))
            .map(|thread| {
                thread.saved.archived = true;
                thread.saved.id.clone()
            })
            .collect();
        old.iter().for_each(|id| state.changed(id));
    }
}
