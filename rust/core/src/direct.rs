//! Runs the bots' own conversations with the user's own coding agent, outside T3 Code. The threads they start are still
//! T3 Code's. The `direct` feature has all of it, and is on unless a build leaves it out.
//!
//! An `Agent` knows one command-line tool and turns what it writes into `Happening`s. `threads::Direct` is the
//! provider: it keeps the conversations, and knows nothing of any one tool. `tools::T3Tools` lets a bot use T3 Code
//! and its skills, and `secrets` the Vault.

pub mod antigravity;
mod checklist;
pub mod claude;
pub mod codex;
mod program;
mod rounds;
mod secrets;
pub mod threads;
mod tools;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::{
    sync::mpsc::{UnboundedReceiver, UnboundedSender},
    time::timeout,
};
use url::Url;

pub use program::search_path;
pub use secrets::{REQUEST_SECRET, RUN_WITH_SECRETS};

use crate::{
    Error, Result,
    brain_model::BrainModel,
    chat_image::ChatImage,
    permissions::Screened,
    vault::{Secret, SecretName},
};

/// What the user knows the agent of this provider by.
pub fn known_as(provider: &str) -> &str {
    match provider {
        antigravity::PROVIDER => "Antigravity",
        claude::PROVIDER => "Claude Code",
        codex::PROVIDER => "Codex",
        other => other,
    }
}

/// A command-line coding agent the user installed. GucciBot starts it as it is, and has it sign the user in when they ask
/// for that. It never signs in for them, or reads, passes on or keeps a login.
pub trait Agent: Send + Sync {
    /// What its models have as their `provider`.
    fn provider(&self) -> &'static str;

    /// Looks whether it's installed, signed in and speaks the way GucciBot expects, without asking it anything.
    /// The error says what's wrong in words the user can act on.
    fn check(&self) -> BoxFuture<'_, Result<Found>>;

    /// Has it begin to sign the user in, in their browser. None for one that has to be signed in to elsewhere.
    fn sign_in(&self) -> Option<BoxFuture<'_, Result<SignIn>>> {
        None
    }

    /// Starts its program for one conversation. An error that comes later ends the session instead.
    fn open(&self, opening: Opening) -> BoxFuture<'_, Result<Session>>;

    /// Answers one question with JSON in the shape of `schema`, quickly and with no tools, keeping nothing.
    fn judge(&self, question: String, schema: Value) -> BoxFuture<'_, Result<Value>>;
}

/// A sign-in that waits for the user. Dropping it gives up and ends the agent's program.
pub struct SignIn {
    /// Where they sign in. It's theirs alone, so it doesn't belong in a log.
    pub page: Url,
    /// Whether the agent opens the page itself.
    pub opens_itself: bool,
    /// Takes the code that this page can give the user, for an agent that has a use for it.
    pub codes: Option<UnboundedSender<String>>,
    done: BoxFuture<'static, Result<()>>,
}

impl SignIn {
    /// Waits until the user is signed in.
    pub async fn done(self) -> Result<()> {
        const PATIENCE: Duration = Duration::from_secs(600);
        let too_late = |_| Error::no_answer("Signing in took too long. Try again.");
        timeout(PATIENCE, self.done).await.map_err(too_late)?
    }
}

/// The address of a sign-in page, as an agent wrote it.
fn page(address: &str) -> Option<Url> {
    Url::parse(address).ok().filter(|page| page.scheme() == "https")
}

/// Why a sign-in failed, in the agent's words unless they hold an address.
fn not_signed_in(name: &str, said: &str) -> Error {
    match said.lines().next_back().unwrap_or_default().trim() {
        said if said.is_empty() || said.contains("://") => Error::new(format!("{name} didn't sign you in. Try again.")),
        said => Error::new(said),
    }
}

/// Sandbox write boundaries for a bot's provider session.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkspaceAccess {
    /// Bot has Full access (unrestricted sandbox).
    pub full_access: bool,
    /// Additional writable roots (besides the bot's own workspace) under Workspace-only access.
    pub writable_roots: Vec<PathBuf>,
}

/// Decides what becomes of a request before the user sees it. See `permissions`.
pub trait Gate: Send + Sync {
    /// `folder` is the thread's, which tells whose it is from its first turn on. `agent` is the one the thread runs
    /// with, for a check.
    fn screen<'a>(
        &'a self, folder: &'a Path, request: &'a Request, agent: Arc<dyn Agent>, errand: Option<Errand<'a>>,
    ) -> BoxFuture<'a, Screened>;

    /// Sandbox access for the bot owning `folder`.
    fn workspace(&self, _folder: &Path) -> WorkspaceAccess {
        WorkspaceAccess::default()
    }
}

/// Result of a bot asking the user for a Vault secret mid-turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretRequestOutcome {
    /// Already saved in the Vault and linked to this bot.
    Ready,
    /// Newly saved (and linked) after prompting the user.
    Saved,
    /// The user cancelled or declined the prompt.
    Declined,
}

/// Lends a bot the user's secrets for one command, which it names and never sees. See `vault`.
pub trait Secrets: Send + Sync {
    /// The names the bot in this folder may use, or why it may use none. It may wait for the system.
    fn names(&self, folder: &Path) -> std::result::Result<Vec<SecretName>, String>;

    /// Only these names can be used in a Round or without individual approval in Full Access.
    fn linked(&self, _folder: &Path) -> std::result::Result<Vec<SecretName>, String> {
        Ok(vec![])
    }

    /// Check the bot and its links again when lending the values.
    fn lend_linked(&self, _folder: &Path, _names: &[SecretName]) -> std::result::Result<Vec<(SecretName, Secret)>, String> {
        Err("No linked secrets.".into())
    }

    fn destinations(&self, _folder: &Path) -> std::result::Result<Vec<crate::vault::Grant>, String> {
        Ok(vec![])
    }

    fn fetch(&self, _folder: PathBuf, _grant: crate::vault::Grant) -> BoxFuture<'static, Result<String>> {
        Box::pin(async { Err(crate::Error::new("This Vault has no approved destinations.")) })
    }

    /// Ask the user to save (and link) a named secret mid-turn, or confirm it is already ready.
    fn request_secret(
        &self, _folder: PathBuf, _name: SecretName, _why: String,
    ) -> BoxFuture<'static, Result<SecretRequestOutcome>> {
        Box::pin(async { Err(crate::Error::new("This Vault doesn't support requesting secrets.")) })
    }

    /// The values for one run the user allowed, or why there are none.
    fn lend(&self, folder: &Path, names: &[SecretName]) -> std::result::Result<Vec<(SecretName, Secret)>, String>;
}

/// The skills a bot may run: workflows the user installed on this computer, or had it save.
pub trait Skills: Send + Sync {
    /// The name and description of each one for the bot in this folder. It may read many files.
    fn list(&self, folder: &Path) -> std::result::Result<Vec<(String, String)>, String>;

    /// What this one says to do, or why the bot can't have it.
    fn read(&self, folder: &Path, name: &str) -> std::result::Result<String, String>;
}

/// Summary metadata for one local bot in fleet listings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotSummary {
    pub id: String,
    pub name: String,
    pub tag: String,
    pub job_preview: String,
    pub model: Option<String>,
    pub voice: String,
    pub is_on_team: bool,
    pub rule_count: usize,
    pub skill_count: usize,
    pub round_count: usize,
    pub last_activity_at: Option<i64>,
}

/// Summary metadata for one round attached to a bot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoundSummary {
    pub id: String,
    pub name: String,
    pub source: crate::rounds::Source,
    pub minutes: u32,
    pub schedule: Option<crate::rounds::Schedule>,
    pub weekday: Option<crate::rounds::Weekday>,
    pub run_in: crate::rounds::RunPlace,
    pub paused: bool,
    pub last: Option<i64>,
    pub failures: u8,
    pub result: String,
}

/// Full local bot details returned by `read_bot` and `create_bot`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotDetail {
    pub id: String,
    pub name: String,
    pub tag: String,
    pub job: String,
    pub voice: String,
    pub model: Option<String>,
    pub reasoning: Option<String>,
    pub is_on_team: bool,
    pub rules: Vec<crate::bundle::BundleRule>,
    pub owned_skills: Vec<String>,
    pub rounds: Vec<RoundSummary>,
    pub last_activity_at: Option<i64>,
}

/// One model available to assign to a bot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSummary {
    pub id: String,
    pub name: String,
    pub provider: String,
}

/// One transcript entry returned by `read_bot_chat`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    pub role: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
}

/// Bounded read-only transcript returned by `read_bot_chat`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotChat {
    pub id: String,
    pub name: String,
    pub lines: Vec<ChatMessage>,
}

/// Structured receipt returned by `stop_bot`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StopReceipt {
    pub id: String,
    pub name: String,
    pub stopped: bool,
    pub detail: String,
}

/// Local fleet inspection, bot creation, and turn control for built-in fleet tools.
pub trait Fleet: Send + Sync {
    fn list_bots(&self) -> BoxFuture<'static, Result<Vec<BotSummary>>>;
    fn read_bot(&self, id_or_name: String) -> BoxFuture<'static, Result<BotDetail>>;
    fn read_bot_chat(&self, id_or_name: String, limit: usize) -> BoxFuture<'static, Result<BotChat>>;
    fn list_models(&self) -> BoxFuture<'static, Result<Vec<ModelSummary>>>;
    fn create_bot(&self, bundle: crate::bundle::BotBundle) -> BoxFuture<'static, Result<BotDetail>>;
    fn stop_bot(&self, id_or_name: String) -> BoxFuture<'static, Result<StopReceipt>>;
}

/// The unattended task a request comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Errand<'a> {
    pub access: Option<&'a crate::rounds::RoundAccess>,
    pub instruction: Option<&'a str>,
    /// Whether the user let the task do this when they set it up. Their rules still count.
    pub is_granted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Such as "Claude Code 2.1.352".
    pub name: String,
    pub models: Vec<BrainModel>,
}

#[derive(Clone)]
pub struct Opening {
    /// What to resume. For a new one it's a UUID the agent may take, or it makes up its own.
    pub conversation: String,
    /// Picks up a conversation from an earlier session. If there is none, that's an error and not a new one.
    pub is_resuming: bool,
    pub folder: PathBuf,
    pub model: BrainModel,
    /// A chat may use these and the web. A task may not use the web, and has these only if the user let it.
    pub tools: Option<Arc<dyn Tools>>,
    /// Runs once while nobody watches, and is kept nowhere.
    pub is_task: bool,
    /// Whether this unattended task may use native Codex search.
    pub task_web_search: bool,
    /// Sandbox write boundaries for this session.
    pub workspace: WorkspaceAccess,
}

/// What GucciBot itself offers an agent to call, without a server or a port.
pub trait Tools: Send + Sync {
    fn list(&self) -> Vec<Tool>;

    /// The result, as MCP has it. An error goes to the agent as a failed call, and the turn goes on.
    fn call<'a>(&'a self, name: &'a str, arguments: Value) -> BoxFuture<'a, Result<Value>>;
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tool {
    /// As MCP's `tools/list` has it: `name`, `description` and `inputSchema`.
    pub spec: Value,
    /// Needed all the time, so the agent should know all about it from the start. Others it may look up.
    pub is_usual: bool,
}

/// A running program. Dropping `commands` lets it finish what it's saying and has in the background, and end.
/// Dropping `happenings` ends it at once.
pub struct Session {
    /// What to resume it by.
    pub conversation: String,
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
    /// A local identifier, fixed tool category and status for the chat timeline.
    Activity {
        id: uuid::Uuid,
        tool: crate::activity::Tool,
        status: crate::activity::Status,
    },
    /// It waits for the user, or the gate. Nothing it asks is ever allowed by itself.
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

/// A tool the agent wants to use, with its input exactly as the agent sent it.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    /// The agent's own, unchanged.
    pub id: String,
    pub tool: String,
    pub input: Value,
    /// The agent's own description.
    pub about: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// This once.
    Allow,
    /// With what the agent hears, if it can.
    Deny(String),
}

/// What the agent hears when nobody is left to answer it.
pub const DECLINED: &str = "The user declined this.";

/// Provider call IDs stay here for the turn. Some tools arrive twice (streamed and whole),
/// or only on completion. Claude results carry only the ID.
#[derive(Default)]
struct Calls(std::collections::HashMap<String, (uuid::Uuid, crate::activity::Tool, crate::activity::Status)>);

impl Calls {
    fn update(&mut self, key: &Value, tool: Option<crate::activity::Tool>, status: crate::activity::Status) -> Option<Happening> {
        use crate::activity::Status;
        let key = key.as_str().filter(|key| !key.is_empty())?;
        let (id, tool) = match self.0.get(key) {
            Some(&(id, tool, Status::Running)) if status != Status::Running => (id, tool),
            Some(_) => return None,
            None => (uuid::Uuid::new_v4(), tool?),
        };
        self.0.insert(key.into(), (id, tool, status));
        Some(Happening::Activity { id, tool, status })
    }
}

async fn serve(tools: &dyn Tools, message: Value, describe: fn(Tool) -> Value) -> Value {
    let (id, params) = (&message["id"], &message["params"]);
    let result = match message["method"].as_str().unwrap_or_default() {
        "initialize" => json!({
            "protocolVersion": params["protocolVersion"],
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "guccibot", "version": env!("CARGO_PKG_VERSION")},
        }),
        "tools/list" => json!({"tools": tools.list().into_iter().map(describe).collect::<Vec<_>>()}),
        "tools/call" => {
            let called = tools.call(params["name"].as_str().unwrap_or_default(), params["arguments"].clone()).await;
            let failed = |error: crate::Error| json!({"content": [{"type": "text", "text": error.to_string()}], "isError": true});
            called.unwrap_or_else(failed)
        }
        "ping" => json!({}),
        _ => return json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "Method not found"}}),
    };
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}
