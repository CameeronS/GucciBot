use std::path::Path;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::{Result, connection::T3Connection};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<Icon>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Icon {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// A thread and who started it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartedThread {
    pub thread_id: String,
    pub project_id: String,
    pub created_by: Option<String>,
    pub created_at: String,
    pub group: Option<Group>,
}

/// What T3 Code shows next to a chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub folder: String,
    pub name: Option<String>,
    pub icon: Option<String>,
    pub is_grouped: bool,
}

/// Puts the bots' chats where the user finds them in T3 Code: together in one group, each under the
/// bot's own name and face. T3 Code shows a project's icon next to a thread, so every bot has a project.
#[derive(Debug, Clone)]
pub struct Shelf {
    #[allow(dead_code)]
    connection: T3Connection,
    /// The group's id, made once for this computer.
    #[allow(dead_code)]
    group: String,
    #[allow(dead_code)]
    name: String,
}

impl Shelf {
    /// The group is called Bots unless it's a test that needs its own.
    pub fn new(connection: T3Connection, group: &str, name: &str) -> Self {
        Self { connection, group: group.into(), name: name.into() }
    }

    /// Gives the bot's project its name and face. `icon` is a file name in `folder`.
    pub async fn label(&self, _folder: &Path, _name: &str, _icon: &str) -> Result<()> {
        todo!()
    }

    /// Takes a deleted bot's project out of the list. Its conversation stays in the archive.
    pub async fn put_away(&self, _folder: &Path) -> Result<()> {
        todo!()
    }

    pub async fn look(&self, _thread: &str) -> Result<Option<Shown>> {
        todo!()
    }

    pub async fn rename(&self, _thread: &str, _name: &str) -> Result<()> {
        todo!()
    }

    /// Puts a chat in the Bots group, in plain sight. Only do this once, so the user can move it later.
    pub async fn place(&self, _thread: &str) -> Result<()> {
        todo!()
    }

    /// T3 Code puts a thread in the group of the chat that started it, or makes a group named after that chat.
    /// For work a bot started, that's the wrong place: it belongs with the other threads of its project.
    pub async fn file_work(&self, _started_after: Timestamp, _bots: &[&str]) -> Result<()> {
        todo!()
    }
}

/// New threads made by an agent that are in the bots' group, or in one named after a bot.
pub fn strays<'a>(_threads: &'a [StartedThread], _group: &str, _bots: &[&str], _after: Timestamp) -> Vec<&'a StartedThread> {
    todo!()
}

/// The group most of the project's threads are in, if any.
pub fn home<'a>(_threads: &'a [StartedThread], _group: &str, _bots: &[&str]) -> Option<&'a Group> {
    todo!()
}
