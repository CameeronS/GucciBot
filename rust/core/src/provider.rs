use std::{path::Path, sync::Arc};

use futures_util::future::BoxFuture;

use crate::{
    Error, Result,
    brain_model::BrainModel,
    chat_image::ChatImage,
    client::{Question, Snapshot, Started},
    connection::{Mode, T3Connection},
    orders::ThreadRef,
};

/// What runs the bots' conversations, such as T3 Code: it starts them, passes messages on and tells what they're
/// doing. It also reaches the threads the bots work with, wherever those are.
/// Copies share everything.
pub trait Provider: Send + Sync {
    /// What works right now. Anything left out must fail in plain words rather than pretend.
    fn can(&self) -> Capabilities;

    /// Whether this thread can take a message while its agent is working.
    fn can_steer(&self, _thread: &ThreadRef, _has_images: bool) -> bool {
        false
    }

    /// Some agents answer words sent mid-turn in a separate run, without returning its id when sent.
    fn continuation(&self, _thread: &ThreadRef, _run: &str) -> Option<Continuation> {
        None
    }

    fn start<'a>(&'a self, new: NewThread<'a>) -> BoxFuture<'a, Result<Started>>;

    fn send<'a>(
        &'a self, thread: &'a ThreadRef, message: &'a str, mode: Mode, images: &'a [ChatImage],
    ) -> BoxFuture<'a, Result<Started>>;

    /// How the thread is doing, with its latest messages.
    fn show<'a>(&'a self, thread: &'a ThreadRef, messages: usize) -> BoxFuture<'a, Result<Snapshot>>;

    /// Poll a reply with tool progress when available.
    fn show_with_activity<'a>(&'a self, thread: &'a ThreadRef, limit: usize) -> BoxFuture<'a, Result<Snapshot>> {
        self.show(thread, limit)
    }

    /// Page through history with tool progress when available.
    fn read_with_activity<'a>(
        &'a self, thread: &'a ThreadRef, limit: usize, before: Option<Before>,
    ) -> BoxFuture<'a, Result<MessagePage>> {
        self.read(thread, limit, before)
    }

    /// Older messages for display. A provider with only a latest snapshot stops there.
    fn read<'a>(&'a self, thread: &'a ThreadRef, limit: usize, before: Option<Before>) -> BoxFuture<'a, Result<MessagePage>> {
        Box::pin(async move {
            if before.is_some() {
                return Err(Error::new("This connection can't load older messages."));
            }
            Ok(MessagePage { snapshot: self.show(thread, limit).await?, earlier: None })
        })
    }

    /// What the thread is waiting for the user to answer. Approvals aren't among them.
    fn questions<'a>(&'a self, thread: &'a ThreadRef) -> BoxFuture<'a, Result<Vec<Question>>>;

    /// Changes what the thread thinks with.
    fn configure<'a>(&'a self, thread: &'a ThreadRef, model: &'a BrainModel) -> BoxFuture<'a, Result<()>>;

    /// Puts the thread away, or brings it back.
    fn archive<'a>(&'a self, thread: &'a ThreadRef, is_archived: bool) -> BoxFuture<'a, Result<()>>;

    /// The same provider over another connection to T3 Code, or without one. Nothing for providers that have none.
    fn with_connection(&self, _connection: Option<T3Connection>) -> Option<Arc<dyn Provider>> {
        None
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Before {
    Position(i64),
    #[cfg(feature = "direct")]
    Saved(usize),
}

pub struct MessagePage {
    pub snapshot: Snapshot,
    pub earlier: Option<Before>,
}

pub enum Continuation {
    Pending,
    Next { run: String, completed_previous: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capabilities {
    /// Put threads away and bring them back.
    pub archives: bool,
    /// Reach threads on the user's other computers.
    pub other_computers: bool,
    /// Tell how a thread is doing in no time, so it can be asked many times a second.
    pub is_quick: bool,
    /// Take pictures along with a message.
    pub images: bool,
    /// Have the user approve what a bot wants in GucciBot, and not in an app of the provider's own.
    pub asks_here: bool,
}

pub struct NewThread<'a> {
    pub folder: &'a Path,
    pub title: &'a str,
    pub model: &'a BrainModel,
    pub message: &'a str,
}
