use std::{
    collections::{HashMap, VecDeque},
    env,
    ffi::OsString,
    fs, mem,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::future::{BoxFuture, FutureExt};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use tokio::{
    process::Command as Invocation,
    sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
    time::timeout,
};

use uuid::Uuid;

use super::{
    Agent, Command, DECLINED, Ending, Found, Happening, Opening, Reply, Request, Session, SignIn, Tool, Tools,
    program::{Program, complaint, run_once},
};
use crate::{Error, Result, brain_model::BrainModel, chat_image::ChatImage, client::find_program, place};

const NAME: &str = "Codex";
/// What T3 Code calls it, so a bot keeps its model when the user changes between the two.
pub const PROVIDER: &str = "codex";
const TIMEOUT: Duration = Duration::from_secs(30);
const NAMES: &[&str] = if cfg!(windows) { &["codex.exe", "codex.cmd"] } else { &["codex"] };
/// What Codex sets for the programs it runs. With these, ours would take itself for a part of that session.
const NESTED: &[&str] = &[
    "CODEX_INTERNAL_ORIGINATOR_OVERRIDE",
    "CODEX_PERMISSION_PROFILE",
    "CODEX_SANDBOX",
    "CODEX_SANDBOX_NETWORK_DISABLED",
    "CODEX_THREAD_ID",
    "CODEX_TOOL_CALL_ID",
];
/// What a bot does without. Codex runs the commands that the user's rules allow without asking, and can't be told to
/// leave those rules out, so its own shell is disabled. The rest would hand a bot the user's connected apps, screen and pictures.
/// A Codex that doesn't know one of these says so and ends, rather than leave it on.
const LEFT_OUT: &[&str] = &[
    "apps",
    "browser_use",
    "computer_use",
    "goals",
    "hooks",
    "image_generation",
    "plugins",
    "shell_tool",
    "unified_exec",
    "view_image",
];
/// What Codex calls GucciBot's tools.
const GROUP: &str = "guccibot";

const START: &str = "thread/start";
const RESUME: &str = "thread/resume";
const SAY: &str = "turn/start";

/// The Codex the user has installed. It's spoken to through its app server, one for each conversation. Requests have
/// their method as their id, since the answers to two of the same kind mean the same.
#[derive(Debug, Clone)]
pub struct Codex {
    executable: PathBuf,
    path: OsString,
}

impl Codex {
    /// Finds the `codex` command, or uses the one given. It runs with `path` as its PATH.
    pub fn new(executable: Option<PathBuf>, path: OsString) -> Result<Self> {
        let own = [place::home().join(".local").join("bin")];
        find_program(executable, "GUCCIBOT_CODEX", NAMES, &own, &path)
            .map(|executable| Self { executable, path })
            .ok_or_else(|| Error::new("I can't find the codex command. Install Codex, then reopen GucciBot."))
    }

    /// Its command, in this folder, with what a bot does without.
    fn command(&self, what: &str, folder: &Path) -> Invocation {
        let mut command = Invocation::new(&self.executable);
        command.arg(what).env("PATH", &self.path).current_dir(folder);
        LEFT_OUT.iter().for_each(|feature| _ = command.args(["--disable", feature]));
        // A bot's helpers are threads in T3 Code, where the user sees them.
        command.args(["-c", "agents.enabled=false"]);
        NESTED.iter().for_each(|name| _ = command.env_remove(name));
        #[cfg(windows)]
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        command
    }

    /// Starts it and introduces GucciBot.
    async fn greet(&self, folder: PathBuf) -> Result<(Program, Hello)> {
        let command = self.command("app-server", &folder);
        let mut program = Program::start(command).ok_or_else(failed)?;
        let client = json!({"name": "guccibot", "title": "GucciBot", "version": env!("CARGO_PKG_VERSION")});
        // Tools over the same pipe are still experimental there.
        let capabilities = json!({"experimentalApi": true, "requestAttestation": false});
        let hello = ask(&mut program, "initialize", json!({"clientInfo": client, "capabilities": capabilities})).await?;
        program.send(json!({"method": "initialized"}));
        Ok((program, hello))
    }
}

impl Agent for Codex {
    fn provider(&self) -> &'static str {
        PROVIDER
    }

    fn check(&self) -> BoxFuture<'_, Result<Found>> {
        async {
            let (mut program, hello) = self.greet(env::temp_dir()).await?;
            let signed: Account = ask(&mut program, "account/read", json!({"refreshToken": false})).await?;
            if signed.requires_openai_auth && signed.account.is_none() {
                return Err(Error::NotSignedIn(NAME));
            }
            let models: Models = ask(&mut program, "model/list", json!({"limit": 100})).await?;
            let mut models: Vec<_> = models.data.into_iter().filter(|model| !model.hidden).collect();
            models.sort_by_key(|model| !model.is_default);
            if models.is_empty() {
                return Err(unfamiliar());
            }
            // It tells its own version behind the name it was given, as in "guccibot/0.179.0 (Mac OS 27.2.0; arm64)".
            let version = hello.user_agent.split(['/', ' ']).nth(1).unwrap_or_default();
            let name = format!("{NAME} {version}").trim_end().into();
            Ok(Found { name, models: models.into_iter().map(Model::into).collect() })
        }
        .boxed()
    }

    fn sign_in(&self) -> Option<BoxFuture<'_, Result<SignIn>>> {
        let sign_in = async {
            let (mut program, _) = self.greet(env::temp_dir()).await?;
            let login: Login = ask(&mut program, "account/login/start", json!({"type": "chatgpt"})).await?;
            let page = super::page(&login.auth_url).ok_or_else(unfamiliar)?;
            // The browser brings the answer to this same program.
            let done = async move {
                while let Some(said) = program.next().await {
                    if said["method"] == "account/login/completed" {
                        let result = &said["params"];
                        return match result["success"] == true {
                            true => Ok(()),
                            false => Err(super::not_signed_in(NAME, result["error"].as_str().unwrap_or_default())),
                        };
                    }
                }
                Err(super::not_signed_in(NAME, &program.reason(NAME).await))
            };
            Ok(SignIn { page, opens_itself: false, codes: None, done: done.boxed() })
        };
        Some(sign_in.boxed())
    }

    fn open(&self, opening: Opening) -> BoxFuture<'_, Result<Session>> {
        async move {
            let Opening { conversation, is_resuming, folder, model, tools, is_task, task_web_search, workspace } = opening;
            let (mut program, _) = self.greet(folder.clone()).await?;
            // The user's other tools are for their own work. Some could act without asking.
            let Configured { config } = ask(&mut program, "config/read", json!({"cwd": folder})).await?;
            let servers = config.mcp_servers.unwrap_or_default().into_iter();
            let servers: Map<_, _> = servers.map(|(name, _)| (name, json!({"enabled": false}))).collect();
            let mut thread = json!({
                "cwd": folder,
                "model": model.slug,
                "approvalPolicy": "untrusted",
                "approvalsReviewer": "user",
                "sandbox": "read-only",
                "config": {"mcp_servers": servers, "web_search": "live"},
            });
            let method = if is_resuming {
                thread["threadId"] = conversation.into();
                thread["excludeTurns"] = true.into();
                RESUME
            } else {
                START
            };
            let allows_web = is_task && task_web_search && tools.is_some();
            let mut writable_roots: Vec<PathBuf> = Vec::new();
            let full_access = tools.is_some() && workspace.full_access;
            if tools.is_some() && (allows_web || !workspace.writable_roots.is_empty()) {
                writable_roots.push(folder.clone());
                for root in &workspace.writable_roots {
                    if !writable_roots.contains(root) {
                        writable_roots.push(root.clone());
                    }
                }
            }
            if is_task {
                thread["ephemeral"] = true.into();
                if !allows_web {
                    thread["config"]["web_search"] = "disabled".into();
                }
            }
            if full_access {
                thread["sandbox"] = "danger-full-access".into();
            } else if !writable_roots.is_empty() {
                thread["sandbox"] = "workspace-write".into();
                thread["config"]["sandbox_workspace_write"] = json!({"network_access": true, "writable_roots": writable_roots});
            }
            // A conversation keeps the tools it began with.
            if let (Some(tools), false) = (&tools, is_resuming) {
                let tools: Vec<_> = tools.list().into_iter().map(described).collect();
                thread["dynamicTools"] = json!([{
                    "type": "namespace",
                    "name": GROUP,
                    "description": "GucciBot tools, including run_command for shell commands under the user's permissions.",
                    "tools": tools,
                }]);
            }
            let opened: Opened = ask(&mut program, method, thread).await?;
            let allows_network = allows_web || full_access || !writable_roots.is_empty();
            if is_task && (!opened.thread.ephemeral || (!allows_network && opened.sandbox["networkAccess"] != false)) {
                return Err(Error::new("Codex couldn't start a temporary task with network access disabled."));
            }
            // Whoever manages this computer may have decided otherwise.
            let is_asking = opened.approval_policy == "untrusted" && opened.approvals_reviewer == "user";
            let sandbox_ok = opened.sandbox["type"] == "readOnly"
                || (!writable_roots.is_empty() && opened.sandbox["type"] == "workspaceWrite")
                || (full_access && opened.sandbox["type"] == "dangerFullAccess");
            if !is_asking || !sandbox_ok {
                return Err(Error::new("Codex is set up so that it wouldn't ask you before it does something, so I left it."));
            }
            let conversation = opened.thread.id;
            let (commands, orders) = unbounded_channel();
            let (happenings, happened) = unbounded_channel();
            let running = Running {
                program,
                happenings,
                conversation: conversation.clone(),
                writable_roots,
                full_access,
                model,
                tools,
                calls: super::Calls::default(),
                open: HashMap::new(),
                changes: HashMap::new(),
                turn: Turn::None,
                said: VecDeque::new(),
                refused: vec![],
                streamed: HashMap::new(),
                is_leaving: false,
            };
            tokio::spawn(running.run(orders));
            Ok(Session { conversation, commands, happenings: happened })
        }
        .boxed()
    }

    fn judge(&self, question: String, schema: Value) -> BoxFuture<'_, Result<Value>> {
        async move {
            let folder = Scratch(env::temp_dir().join(format!("guccibot-check-{}", Uuid::new_v4())));
            let (rules, answer) = (folder.0.join("schema.json"), folder.0.join("answer.json"));
            fs::create_dir_all(&folder.0).and_then(|()| fs::write(&rules, schema.to_string())).map_err(|_| failed())?;
            let mut command = self.command("exec", &folder.0);
            command.args(["--ephemeral", "--skip-git-repo-check", "--sandbox", "read-only", "--ignore-rules"]);
            command.args(["-c", "model_reasoning_effort=low", "--output-schema"]).arg(&rules).arg("-o").arg(&answer).arg("-");
            let output = run_once(command, question).await.ok_or_else(failed)?;
            let Ok(written) = fs::read_to_string(&answer) else {
                let said = complaint(&output).unwrap_or_else(|| "nothing".into());
                return Err(Error::new(format!("Codex gave no answer. It said: {said}")));
            };
            // It may write the answer twice.
            let first = serde_json::Deserializer::from_str(&written).into_iter::<Value>().next();
            first.and_then(|first| first.ok()).ok_or_else(unfamiliar)
        }
        .boxed()
    }
}

/// A folder of its own for one check, gone afterwards, even when the check is given up on.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Hello {
    user_agent: String,
}

/// It also tells who the user is, which is none of GucciBot's business.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Account {
    account: Option<serde::de::IgnoredAny>,
    requires_openai_auth: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Login {
    auth_url: String,
}

#[derive(Deserialize)]
struct Configured {
    config: Config,
}

#[derive(Deserialize)]
struct Config {
    mcp_servers: Option<HashMap<String, serde::de::IgnoredAny>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Opened {
    thread: Thread,
    approval_policy: Value,
    approvals_reviewer: String,
    sandbox: Value,
}

#[derive(Deserialize)]
struct Thread {
    id: String,
    #[serde(default)]
    ephemeral: bool,
}

#[derive(Deserialize)]
struct Models {
    data: Vec<Model>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Model {
    model: String,
    display_name: String,
    hidden: bool,
    is_default: bool,
    supported_reasoning_efforts: Vec<Effort>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Effort {
    reasoning_effort: String,
}

impl From<Model> for BrainModel {
    fn from(model: Model) -> Self {
        let is_low = |effort: &Effort| effort.reasoning_effort == "low";
        Self {
            provider: PROVIDER.into(),
            provider_name: NAME.into(),
            slug: model.model,
            name: model.display_name,
            is_legacy: false,
            fast_option: model.supported_reasoning_efforts.iter().any(is_low).then(|| "reasoningEffort=low".into()),
        }
    }
}

struct Running {
    calls: super::Calls,
    program: Program,
    happenings: UnboundedSender<Happening>,
    conversation: String,
    writable_roots: Vec<PathBuf>,
    full_access: bool,
    model: BrainModel,
    tools: Option<Arc<dyn Tools>>,
    /// What waits for the user: the ids as Codex wrote them, by how GucciBot does.
    open: HashMap<String, Value>,
    /// The edits it's about to make, by item. It asks about one without saying again what it is.
    changes: HashMap<String, Value>,
    turn: Turn,
    /// What it was told and hasn't answered yet, the oldest first.
    said: VecDeque<(Value, Place)>,
    /// What it wouldn't take during the turn, for after it.
    refused: Vec<Value>,
    streamed: HashMap<String, String>,
    /// Nobody is left to tell it anything, so it ends after its turn.
    is_leaving: bool,
}

/// Where a message goes.
enum Place {
    Own,
    /// Into the turn that was going when it was sent.
    Joining,
    /// It couldn't join, so it got a turn of its own after that one.
    After,
}

enum Turn {
    None,
    /// It got a message, and hasn't said yet which turn that began. Whether it should stop once it has.
    Beginning {
        is_stopping: bool,
    },
    Going(String),
}

impl Running {
    async fn run(mut self, mut commands: UnboundedReceiver<Command>) {
        loop {
            tokio::select! {
                said = self.program.next() => match said {
                    Some(said) => self.hear(said),
                    None => break,
                },
                command = commands.recv(), if !self.is_leaving => match command {
                    Some(command) => self.obey(command),
                    None => {
                        self.is_leaving = true;
                        for id in mem::take(&mut self.open).into_values() {
                            self.decide(id, Reply::Deny(DECLINED.into()));
                        }
                    }
                },
                () = self.happenings.closed() => return,
            }
            if self.is_leaving && matches!(self.turn, Turn::None) {
                self.program.end();
            }
        }
        let was_asked = self.program.is_ending();
        let reason = self.program.reason(NAME).await;
        self.tell(Happening::Gone((!was_asked).then_some(reason)));
    }

    fn obey(&mut self, command: Command) {
        match command {
            // During a turn, this joins it.
            Command::Say { text, images } => {
                let text = (!text.is_empty()).then(|| json!({"type": "text", "text": text, "text_elements": []}));
                let input: Vec<_> = text.into_iter().chain(images.iter().map(picture)).collect();
                let mut turn = json!({"threadId": self.conversation, "input": input, "model": self.model.slug});
                if let Some((_, effort)) = self.model.fast_option.as_ref().and_then(|option| option.split_once('=')) {
                    turn["effort"] = effort.into();
                }
                if self.full_access {
                    turn["sandboxPolicy"] = json!({"type": "dangerFullAccess"});
                } else if !self.writable_roots.is_empty() {
                    turn["sandboxPolicy"] = json!({
                        "type": "workspaceWrite",
                        "writableRoots": self.writable_roots,
                        "networkAccess": true,
                    });
                }
                let place = if matches!(self.turn, Turn::None) { Place::Own } else { Place::Joining };
                self.start(turn, place);
            }
            Command::Reply { request, reply } => {
                if let Some(id) = self.open.remove(&request) {
                    self.decide(id, reply);
                }
            }
            Command::Interrupt => match &mut self.turn {
                Turn::None => {}
                Turn::Beginning { is_stopping } => *is_stopping = true,
                Turn::Going(turn) => {
                    let turn = json!({"threadId": self.conversation, "turnId": turn});
                    request(&self.program, "turn/interrupt", turn);
                }
            },
            Command::Use(model) => self.model = model,
        }
    }

    fn start(&mut self, turn: Value, place: Place) {
        request(&self.program, SAY, turn.clone());
        self.said.push_back((turn, place));
        if matches!(self.turn, Turn::None) {
            self.turn = Turn::Beginning { is_stopping: false };
        }
    }

    fn hear(&mut self, said: Value) {
        let (method, params) = (said["method"].as_str().unwrap_or_default(), &said["params"]);
        if !said["id"].is_null() {
            return match method {
                "" => self.answered(&said),
                _ => self.asked(&said["id"], method, params),
            };
        }
        let item = &params["item"];
        if method == "item/started" && item["type"] == "fileChange" {
            self.changes.insert(text(&item["id"]), item["changes"].clone());
        }
        if method == "item/fileChange/patchUpdated" {
            self.changes.insert(text(&params["itemId"]), params["changes"].clone());
        }
        if method == "serverRequest/resolved" {
            let id = params["requestId"].to_string();
            if self.open.remove(&id).is_some() {
                self.tell(Happening::Withdrawn(id));
            }
        }
        // Agents under this one are its own business, except for what they ask.
        if params["threadId"] != *self.conversation {
            return;
        }
        match method {
            "turn/started" => self.began(text(&params["turn"]["id"])),
            "item/agentMessage/delta" => {
                let message = text(&params["itemId"]);
                let piece = text(&params["delta"]);
                self.streamed.entry(message.clone()).or_default().push_str(&piece);
                self.tell(Happening::Text { message, piece });
            }
            "item/completed" if item["type"] == "agentMessage" => {
                let message = text(&item["id"]);
                let sent = self.streamed.remove(&message).unwrap_or_default();
                if let Some(rest) = text(&item["text"]).strip_prefix(&sent).filter(|rest| !rest.is_empty()) {
                    self.tell(Happening::Text { message, piece: rest.into() });
                }
            }
            "item/started" | "item/completed" => {
                use crate::activity::{Status, Tool};
                let Turn::Going(turn) = &self.turn else { return };
                if params["turnId"].as_str().is_some_and(|id| id != turn) {
                    return;
                }
                let tool = match item["type"].as_str() {
                    Some("commandExecution") => Tool::Command,
                    Some("fileChange") => Tool::Edit,
                    Some("webSearch") => Tool::Web,
                    Some("imageView") => Tool::Read,
                    Some("mcpToolCall" | "dynamicToolCall" | "collabAgentToolCall" | "imageGeneration") => Tool::Tool,
                    _ => return,
                };
                let status = match item["status"].as_str() {
                    _ if method == "item/started" => Status::Running,
                    Some("declined" | "cancelled" | "canceled" | "interrupted") => Status::Stopped,
                    Some("failed") => Status::Failed,
                    _ if item["success"] == false
                        || item["exitCode"].as_i64().is_some_and(|code| code != 0)
                        || !item["error"].is_null()
                        || item["result"]["isError"] == true =>
                    {
                        Status::Failed
                    }
                    Some("completed") => Status::Succeeded,
                    _ if item["success"] == true || item["exitCode"] == 0 => Status::Succeeded,
                    _ => Status::Unknown,
                };
                if let Some(event) = self.calls.update(&item["id"], Some(tool), status) {
                    self.tell(event);
                }
            }
            "turn/completed" => {
                self.calls = super::Calls::default();
                self.turn = Turn::None;
                self.changes.clear();
                self.streamed.clear();
                self.tell(Happening::Finished(ending(&params["turn"])));
                mem::take(&mut self.refused).into_iter().for_each(|turn| self.start(turn, Place::After));
            }
            _ => {}
        }
    }

    fn began(&mut self, turn: String) {
        let is_stopping = matches!(self.turn, Turn::Beginning { is_stopping: true });
        self.turn = Turn::Going(turn);
        self.tell(Happening::Began);
        if is_stopping {
            self.obey(Command::Interrupt);
        }
    }

    /// An answer to a request of GucciBot's. Only whether it took a message matters.
    fn answered(&mut self, answer: &Value) {
        if answer["id"] != SAY {
            return;
        }
        let Some((turn, place)) = self.said.pop_front().filter(|_| !answer["error"].is_null()) else { return };
        match (place, &self.turn) {
            // The turn it was to join may have ended just before the answer.
            (Place::Joining, Turn::None) => return self.start(turn, Place::After),
            (Place::Joining, _) => return self.refused.push(turn),
            // The turn before it is over, and the problem needs one to be told in.
            (Place::After, _) => self.tell(Happening::Began),
            (Place::Own, _) => {}
        }
        self.turn = Turn::None;
        self.tell(Happening::Finished(Ending::Failed(text(&answer["error"]["message"]))));
    }

    fn asked(&mut self, id: &Value, method: &str, params: &Value) {
        let (tool, input) = match method {
            "item/tool/call" if let Some(tools) = &self.tools => return self.call(id.clone(), params, tools.clone()),
            "item/commandExecution/requestApproval" => ("Command", Some(params.clone())),
            "item/fileChange/requestApproval" => {
                let changes = self.changes.get(&text(&params["itemId"]));
                ("Edit", changes.map(|changes| json!({"changes": changes, "grantRoot": params["grantRoot"]})))
            }
            _ => {
                let error = json!({"code": -32601, "message": "GucciBot doesn't know this request."});
                return self.program.send(json!({"id": id, "error": error}));
            }
        };
        // Nobody can say yes to what they can't see, or once nobody listens.
        let Some(input) = input.filter(|_| !self.is_leaving) else {
            return self.decide(id.clone(), Reply::Deny(DECLINED.into()));
        };
        self.open.insert(id.to_string(), id.clone());
        let about = params["reason"].as_str().map(String::from);
        self.tell(Happening::Asks(Request { id: id.to_string(), tool: tool.into(), input, about }));
    }

    /// On its own, since a tool may take long.
    fn call(&self, id: Value, params: &Value, tools: Arc<dyn Tools>) {
        let Some(input) = self.program.input() else { return };
        let (name, arguments) = (text(&params["tool"]), params["arguments"].clone());
        tokio::spawn(async move {
            let result = match tools.call(&name, arguments).await {
                Ok(result) => shown(&result),
                Err(error) => json!({"success": false, "contentItems": [{"type": "inputText", "text": error.to_string()}]}),
            };
            _ = input.send(json!({"id": id, "result": result}));
        });
    }

    /// Codex has no way to tell it why.
    fn decide(&self, id: Value, reply: Reply) {
        let decision = match reply {
            Reply::Allow => "accept",
            Reply::Deny(_) => "decline",
        };
        self.program.send(json!({"id": id, "result": {"decision": decision}}));
    }

    fn tell(&self, happening: Happening) {
        _ = self.happenings.send(happening);
    }
}

fn request(program: &Program, method: &str, params: Value) {
    program.send(json!({"id": method, "method": method, "params": params}));
}

/// Asks before there is a conversation, when nothing else it says matters.
async fn ask<T: DeserializeOwned>(program: &mut Program, method: &str, params: Value) -> Result<T> {
    request(program, method, params);
    let answer = async {
        while let Some(said) = program.next().await {
            if said["id"] == method {
                return Some(said);
            }
        }
        None
    };
    let answer = timeout(TIMEOUT, answer).await.map_err(|_| Error::no_answer("Codex took too long to answer."))?;
    let Some(mut answer) = answer else { return Err(Error::new(program.reason(NAME).await)) };
    if let Some(problem) = answer["error"]["message"].as_str() {
        return Err(match problem.contains("no rollout found") {
            true => Error::MissingThread("Codex no longer has this conversation.".into()),
            false => Error::new(format!("Codex said: {problem}")),
        });
    }
    serde_json::from_value(answer["result"].take()).map_err(|_| unfamiliar())
}

fn described(Tool { spec, is_usual }: Tool) -> Value {
    json!({
        "type": "function",
        "name": spec["name"],
        "description": spec["description"].as_str().unwrap_or_default(),
        "inputSchema": spec["inputSchema"],
        "deferLoading": !is_usual,
    })
}

/// A tool's result from MCP, as Codex takes it.
fn shown(result: &Value) -> Value {
    let content = result["content"].as_array().into_iter().flatten();
    let content: Vec<_> = content
        .filter_map(|part| match part["type"].as_str()? {
            "text" => Some(json!({"type": "inputText", "text": part["text"]})),
            "image" => {
                let address = format!("data:{};base64,{}", text(&part["mimeType"]), text(&part["data"]));
                Some(json!({"type": "inputImage", "imageUrl": address}))
            }
            _ => Some(json!({"type": "inputText", "text": part.to_string()})),
        })
        .collect();
    json!({"success": result["isError"] != true, "contentItems": content})
}

fn ending(turn: &Value) -> Ending {
    match turn["status"].as_str() {
        Some("completed") => Ending::Completed,
        Some("interrupted") => Ending::Interrupted,
        _ => Ending::Failed(turn["error"]["message"].as_str().unwrap_or("Codex stopped with an error.").into()),
    }
}

fn picture(image: &ChatImage) -> Value {
    json!({"type": "image", "url": format!("data:{};base64,{}", image.mime_type, STANDARD.encode(&image.data))})
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().into()
}

fn failed() -> Error {
    Error::new("I couldn't start Codex.")
}

fn unfamiliar() -> Error {
    Error::new("This version of Codex answers in a way I don't understand. Try updating it, or GucciBot.")
}
