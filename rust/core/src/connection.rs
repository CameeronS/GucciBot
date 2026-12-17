use std::{sync::Arc, time::Duration};

use serde::de::DeserializeOwned;
use serde_json::Value;
use url::Url;

use crate::{
    Result,
    chat_image::ChatImage,
    client::{Snapshot, Started},
};

/// How a message reaches a thread that is busy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// It waits its turn.
    Queue,
    /// Whatever the agent was doing stops.
    Restart,
    /// The agent sees it while it works.
    Auto,
}

/// How long a tool call may take.
pub const TIMEOUT: Duration = Duration::from_secs(15);

/// A direct line to T3 Code's MCP server, for when launching the `t3` command is too slow.
/// Copies share one session.
#[derive(Debug, Clone)]
pub struct T3Connection {
    #[allow(dead_code)]
    shared: Arc<Shared>,
}

#[derive(Debug)]
struct Shared {}

impl T3Connection {
    pub fn new(_origin: &Url, _token: &str) -> Self {
        todo!()
    }

    /// Calls one of T3 Code's tools. `arguments` is a JSON object.
    pub async fn call<T: DeserializeOwned>(&self, _tool: &str, _arguments: Value) -> Result<T> {
        todo!()
    }

    pub async fn send(
        &self, _thread: &str, _message: &str, _environment: Option<&str>, _mode: Mode, _images: &[ChatImage],
    ) -> Result<Started> {
        todo!()
    }

    /// `archive` or `unarchive`, among others.
    pub async fn organize(&self, _thread: &str, _action: &str) -> Result<()> {
        todo!()
    }

    pub async fn show(&self, _thread: &str, _messages: usize, _environment: Option<&str>) -> Result<Snapshot> {
        todo!()
    }
}
