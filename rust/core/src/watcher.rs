use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
    time::Duration,
};

use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use crate::{Result, client::Snapshot, orders::ThreadRef};

/// Something a watched thread did that the user should hear about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct News {
    /// The bot the thread was watched for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    pub thread: ThreadRef,
    pub name: String,
    pub needs_answer: bool,
    pub status: String,
    pub text: String,
}

/// One thread the user is waiting for. Saved the way the Swift app saves it, so a wait survives the switch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Watch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    pub thread: ThreadRef,
    #[serde(with = "crate::place::apple_time")]
    pub since: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub told: Option<String>,
    #[serde(default)]
    pub has_asked: bool,
}

type Later<T> = Pin<Box<dyn Future<Output = T> + Send>>;
pub type Look = Arc<dyn Fn(ThreadRef) -> Later<Result<Snapshot>> + Send + Sync>;
pub type Save = Arc<dyn Fn(Vec<u8>) + Send + Sync>;
pub type Tell = Arc<dyn Fn(News) -> Later<()> + Send + Sync>;

/// Keeps an eye on threads the user is waiting for, and says when one finishes or needs an answer.
/// Copies watch the same threads.
#[derive(Clone)]
pub struct Watcher {
    shared: Arc<Shared>,
}

struct Shared {
    look: Look,
    save: Save,
    tell: Tell,
    state: Mutex<State>,
}

struct State {
    watches: Vec<Watch>,
    is_watching: bool,
}

impl Watcher {
    /// `saved` is what `save` was last given, so a wait survives restarting the app. `save` must not call back here.
    pub fn new(saved: Option<&[u8]>, look: Look, save: Save, tell: Tell) -> Self {
        let watches = saved.and_then(|data| serde_json::from_slice(data).ok()).unwrap_or_default();
        Self { shared: Arc::new(Shared { look, save, tell, state: Mutex::new(State { watches, is_watching: false }) }) }
    }

    pub fn add(&self, thread: ThreadRef) {
        self.add_for(thread, None);
    }

    pub fn add_for(&self, thread: ThreadRef, owner: Option<String>) {
        {
            let mut state = self.shared.state.lock().unwrap();
            state.watches.retain(|watch| watch.thread != thread);
            state.watches.push(Watch { owner, thread, since: Timestamp::now(), told: None, has_asked: false });
            self.shared.store(&state);
        }
        self.start();
    }

    pub fn start(&self) {
        let mut state = self.shared.state.lock().unwrap();
        if state.is_watching || state.watches.is_empty() {
            return;
        }
        state.is_watching = true;
        let shared = Arc::downgrade(&self.shared);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(3)).await;
                // The app has another watcher by now, which would say the same.
                let Some(shared) = shared.upgrade() else { return };
                shared.check().await;
                // One lock for both, so a watch added right now either keeps this going or starts it again.
                let mut state = shared.state.lock().unwrap();
                if state.watches.is_empty() {
                    state.is_watching = false;
                    return;
                }
            }
        });
    }
}

impl Shared {
    async fn check(&self) {
        let watches = self.state.lock().unwrap().watches.clone();
        for watch in watches {
            let snapshot = (self.look)(watch.thread.clone()).await.ok();
            let Some(news) = self.update(&watch, snapshot.as_ref()) else { continue };
            if let Some(news) = news {
                (self.tell)(news).await;
            }
            // Only now, so when the app quits in between, they hear it twice rather than never.
            self.store(&self.state.lock().unwrap());
        }
    }

    /// Returns nothing when the thread is as it was, and otherwise any news.
    fn update(&self, watch: &Watch, snapshot: Option<&Snapshot>) -> Option<Option<News>> {
        let mut state = self.state.lock().unwrap();
        // It may have been replaced or dropped while we were looking.
        let index = state.watches.iter().position(|other| other == watch)?;
        let (next, news) = step(watch, snapshot, Timestamp::now());
        match next {
            Some(next) if next == *watch => return None,
            Some(next) => state.watches[index] = next,
            None => {
                state.watches.remove(index);
            }
        }
        Some(news)
    }

    /// Takes the locked state, so that saves happen in the order things changed.
    fn store(&self, state: &State) {
        if let Ok(data) = serde_json::to_vec(&state.watches) {
            (self.save)(data);
        }
    }
}

/// What one look means: the watch to carry on with, if any, and anything worth saying.
pub fn step(watch: &Watch, snapshot: Option<&Snapshot>, now: Timestamp) -> (Option<Watch>, Option<News>) {
    if now.duration_since(watch.since) > SignedDuration::from_hours(24) {
        return (None, None);
    }
    let mut next = watch.clone();
    let Some(Snapshot { thread, messages, .. }) = snapshot else { return (Some(next), None) };
    let news = |needs_answer| {
        let last = messages.iter().rfind(|message| message.role == "assistant" && message.run_id == thread.latest_run_id);
        News {
            owner: watch.owner.clone(),
            thread: watch.thread.clone(),
            name: thread.title.clone().unwrap_or_else(|| "That thread".into()),
            needs_answer,
            status: thread.status.clone(),
            text: last.map(|message| message.text.clone()).unwrap_or_default(),
        }
    };
    if thread.pending_request_count.unwrap_or(0) > 0 {
        next.has_asked = true;
        return (Some(next), (!watch.has_asked).then(|| news(true)));
    }
    next.has_asked = false;
    if !["completed", "failed", "interrupted", "cancelled", "rolled_back", "idle"].contains(&thread.status.as_str()) {
        return (Some(next), None);
    }
    // Work left running in the background will wake the thread again, so stay for that.
    let is_done = thread.pending_background_tasks.as_ref().is_none_or(Vec::is_empty);
    if thread.latest_run_id.is_some() && thread.latest_run_id == watch.told {
        return ((!is_done).then_some(next), None);
    }
    next.told = thread.latest_run_id.clone();
    ((!is_done).then_some(next), Some(news(false)))
}
