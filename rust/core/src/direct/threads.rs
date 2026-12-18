use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use futures_util::future::BoxFuture;
use tokio::sync::watch;

use super::{Agent, Permission, Reply, Request};
use crate::{
    Result,
    brain_model::BrainModel,
    chat_image::ChatImage,
    client::{Question, Snapshot, Started},
    connection::Mode,
    orders::ThreadRef,
    overview,
    provider::{Capabilities, NewThread, Provider},
};

/// Threads that T3Bot runs itself, each a conversation with an agent on this computer. They're kept on disk, so
/// they can go on after a restart. The programs end with T3Bot.
pub struct Direct {}

/// A request in a thread, for the user to see.
#[derive(Debug, Clone, PartialEq)]
pub struct Waiting {
    pub thread: String,
    pub title: String,
    pub request: Request,
}

impl Direct {
    /// `folder` is where the threads are kept.
    pub fn new(_agent: Arc<dyn Agent>, _folder: &Path) -> Arc<Self> {
        todo!()
    }

    /// Where new threads may work, and what they may do there without asking. Only the user adds a folder.
    pub fn allow(&self, _projects: Vec<PathBuf>, _permission: Permission) {
        todo!()
    }

    /// Starts a thread that works in one of the allowed projects. `Provider::start` starts a bot's own.
    pub async fn launch(&self, _new: NewThread<'_>) -> Result<Started> {
        todo!()
    }

    /// The threads in the user's projects, as the overview lists them. Bots' own conversations aren't among them.
    pub fn threads(&self) -> Vec<overview::Thread> {
        todo!()
    }

    pub fn projects(&self) -> Vec<overview::Project> {
        todo!()
    }

    pub fn rename(&self, _thread: &str, _title: &str) -> Result<()> {
        todo!()
    }

    /// Every open request, in bots' own conversations too, the oldest first.
    pub fn waiting(&self) -> Vec<Waiting> {
        todo!()
    }

    /// An error means it's no longer open, or that the reply doesn't fit what was asked.
    pub fn respond(&self, _thread: &str, _request: &str, _reply: Reply) -> Result<()> {
        todo!()
    }

    /// Stops what the thread is doing, and returns once it has.
    pub async fn interrupt(&self, _thread: &str) -> Result<()> {
        todo!()
    }

    /// Whether quitting now would cut something off.
    pub fn is_busy(&self) -> bool {
        todo!()
    }

    /// Changes whenever a thread's status, title or requests do.
    pub fn changes(&self) -> watch::Receiver<u64> {
        todo!()
    }

    /// Ends every program, for quitting.
    pub async fn close(&self) {
        todo!()
    }
}

impl Provider for Direct {
    fn can(&self) -> Capabilities {
        Capabilities { archives: true, other_computers: false, is_quick: true, images: true, asks_here: true }
    }

    fn start<'a>(&'a self, _new: NewThread<'a>) -> BoxFuture<'a, Result<Started>> {
        todo!()
    }

    fn send<'a>(
        &'a self, _thread: &'a ThreadRef, _message: &'a str, _mode: Mode, _images: &'a [ChatImage],
    ) -> BoxFuture<'a, Result<Started>> {
        todo!()
    }

    fn show<'a>(&'a self, _thread: &'a ThreadRef, _messages: usize) -> BoxFuture<'a, Result<Snapshot>> {
        todo!()
    }

    fn questions<'a>(&'a self, _thread: &'a ThreadRef) -> BoxFuture<'a, Result<Vec<Question>>> {
        todo!()
    }

    fn configure<'a>(&'a self, _thread: &'a ThreadRef, _model: &'a BrainModel) -> BoxFuture<'a, Result<()>> {
        todo!()
    }

    fn archive<'a>(&'a self, _thread: &'a ThreadRef, _is_archived: bool) -> BoxFuture<'a, Result<()>> {
        todo!()
    }
}
