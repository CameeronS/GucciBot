use std::path::PathBuf;

use serde::Deserialize;

use crate::{Result, brain_model::BrainModel, chat_image::ChatImage, connection::T3Connection, orders::ThreadRef};

/// A message T3 Code has accepted, and the turn that will answer it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Started {
    pub thread_id: String,
    pub run_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Snapshot {
    pub thread: ThreadState,
    pub messages: Vec<Message>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadState {
    pub status: String,
    pub latest_run_id: Option<String>,
    pub title: Option<String>,
    pub archived: Option<bool>,
    pub pending_request_count: Option<i64>,
    pub pending_background_tasks: Option<Vec<serde::de::IgnoredAny>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub role: String,
    pub run_id: Option<String>,
    pub text: String,
}

/// Drives T3 Code through its `t3` command, which already knows how to reach the running app.
/// Once the user has approved a direct connection, the calls every reply needs go that way instead.
#[derive(Debug, Clone)]
pub struct T3Client {
    executable: PathBuf,
    pub connection: Option<T3Connection>,
}

impl T3Client {
    /// Finds the `t3` command, or uses the one given.
    pub fn new(_executable: Option<PathBuf>) -> Result<Self> {
        todo!()
    }

    pub async fn add_project(&self, _path: &str, _title: &str) -> Result<()> {
        todo!()
    }

    pub async fn start(&self, _project: &str, _title: &str, _model: &BrainModel, _message: &str) -> Result<Started> {
        todo!()
    }

    /// With `cutting_in`, whatever the agent was doing stops and it answers this instead. The `t3` command
    /// can't do that, so there the message waits its turn.
    pub async fn send(&self, _thread: &str, _message: &str, _cutting_in: bool, _images: &[ChatImage]) -> Result<Started> {
        todo!()
    }

    /// Delivers the user's words to one of their threads. A busy agent sees them while it works.
    pub async fn tell(&self, _thread: &ThreadRef, _message: &str, _images: &[ChatImage]) -> Result<()> {
        todo!()
    }

    pub async fn show(&self, _thread: &ThreadRef, _messages: usize) -> Result<Snapshot> {
        todo!()
    }

    pub async fn configure(&self, _thread: &str, _model: &BrainModel) -> Result<()> {
        todo!()
    }
}
