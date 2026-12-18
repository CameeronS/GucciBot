//! Runs the user's own coding agents on this computer, without T3 Code. Only in builds with the `direct` feature,
//! which the public ones don't have.
//!
//! An `Agent` knows one command-line tool and turns what it writes into `Happening`s. `threads::Direct` is the
//! provider: it keeps the threads, and knows nothing of any one tool. `tools::BotTools` is what a bot can do with them.

pub mod claude;
pub mod threads;
pub mod tools;

use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use crate::{Result, brain_model::BrainModel, chat_image::ChatImage, client::Asked};

/// A command-line coding agent the user installed and signed in to themselves. T3Bot starts it as it is, and never
/// signs in for them, or reads, passes on or keeps a login.
pub trait Agent: Send + Sync {
    /// The permission modes this agent has itself. One it lacks is never imitated.
    fn permissions(&self) -> &'static [Permission];

    /// Looks whether it's installed, signed in and speaks the way T3Bot expects, without asking it anything.
    /// The error says what's wrong in words the user can act on.
    fn check(&self) -> BoxFuture<'_, Result<Found>>;

    /// Starts its program for one conversation. An error that comes later ends the session instead.
    fn open(&self, opening: Opening) -> BoxFuture<'_, Result<Session>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Such as "Claude Code 2.1.352".
    pub name: String,
    pub models: Vec<BrainModel>,
}

/// What an agent may do without asking. These are its own modes, not T3Bot's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Permission {
    #[default]
    Ask,
    AcceptEdits,
    Plan,
    Auto,
}

pub struct Opening {
    /// A UUID chosen by T3Bot.
    pub conversation: String,
    /// Picks up a conversation from an earlier session. If there is none, that's an error and not a new one.
    pub is_resuming: bool,
    pub folder: PathBuf,
    pub model: BrainModel,
    pub role: Role,
}

#[derive(Clone)]
pub enum Role {
    /// One of T3Bot's own bots. It has these tools and the web, and everything else is asked about.
    Bot(Arc<dyn Tools>),
    /// A thread that works in one of the user's projects, with their own settings for the agent.
    Work(Permission),
}

/// What T3Bot itself offers an agent to call, without a server or a port.
pub trait Tools: Send + Sync {
    /// Each as MCP's `tools/list` has it: `name`, `description` and `inputSchema`.
    fn list(&self) -> Vec<Value>;

    /// The text for the agent. An error goes to it as a failed call, and the turn goes on.
    fn call<'a>(&'a self, name: &'a str, arguments: Value) -> BoxFuture<'a, Result<String>>;
}

/// A running program. Dropping `commands` lets it finish what it's saying and has in the background, and end.
/// Dropping `happenings` ends it at once.
pub struct Session {
    pub commands: UnboundedSender<Command>,
    /// Ends when the program has. The last one is always `Gone`.
    pub happenings: UnboundedReceiver<Happening>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Begins a turn. During one, the agent sees it while it works, or takes it up right after.
    Say { text: String, images: Vec<ChatImage> },
    /// Answers the request with this id. Nothing happens if it's no longer open.
    Reply { request: String, reply: Reply },
    /// Stops the turn. The session can be used afterwards.
    Interrupt,
    /// From the next turn on.
    Use(BrainModel),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Happening {
    /// A turn began, because of a `Say` or by itself, such as when something in the background is done.
    Began,
    /// More of what the agent says to the user. The pieces of one message share its id, and leave out what
    /// agents under this one say.
    Text {
        message: String,
        piece: String,
    },
    /// It waits for the user. Nothing it asks is ever allowed by itself.
    Asks(Request),
    /// The agent no longer waits for the request with this id.
    Withdrawn(String),
    /// How many things it left running in the background.
    Background(usize),
    Finished(Ending),
    /// The program ended, and with it every open request. The reason is there if it wasn't asked to.
    Gone(Option<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ending {
    Completed,
    Interrupted,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    /// The agent's own, unchanged.
    pub id: String,
    pub ask: Ask,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    Questions(Vec<Asked>),
    /// The tool and its input exactly as the agent sent them. `about` is the agent's own description.
    Approval {
        tool: String,
        input: Value,
        about: Option<String>,
    },
}

/// Every request can be declined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// For each question's id, the chosen options or the user's own words.
    Answers(BTreeMap<String, Vec<String>>),
    /// This once.
    Allow,
    Decline,
}
