mod mcp;

use std::{
    collections::{HashMap, VecDeque},
    env, fs,
    path::{Path, PathBuf},
    time::Duration,
};

use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use tokio::{
    process::Command as Invocation,
    sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
    time::timeout,
};

use super::{Agent, Command, Ending, Found, Happening, Opening, Reply, Request, Session, program::Program};
use crate::{Error, Result, brain_model::BrainModel, client::find_program, permissions::ANTIGRAVITY_TOOL, place};

pub const PROVIDER: &str = "antigravity";
const WAIT: Duration = Duration::from_secs(30);

pub struct Antigravity {
    executable: PathBuf,
    path: std::ffi::OsString,
    account: Option<PathBuf>,
}

/// Only select a managed account when there is no ambiguity. The server owns its sign-in.
pub fn profile() -> Result<Option<PathBuf>> {
    let profiles = place::t3_home().join("userdata/providers/antigravity");
    let entries = match fs::read_dir(profiles) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Error::new("GucciBot can't read the Antigravity profiles in T3 Code.")),
    };
    let mut profiles = entries.flatten().map(|e| e.path()).filter(|p| p.join("antigravity-acp").is_dir());
    let first = profiles.next();
    if profiles.next().is_some() {
        return Err(Error::new(
            "Multiple Antigravity profiles found. Set GUCCIBOT_ANTIGRAVITY to use a signed-in standalone CLI.",
        ));
    }
    Ok(first)
}

fn managed() -> Option<PathBuf> {
    let os = match env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        other => other,
    };
    let arch = match env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        _ => return None,
    };
    let root = place::t3_home().join("tools/antigravity-acp").join(format!("{os}-{arch}"));
    let active: Value = serde_json::from_slice(&fs::read(root.join("active.json")).ok()?).ok()?;
    let release = active["releaseId"].as_str()?;
    if release.is_empty() || !release.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    Some(root.join("versions").join(release).join(format!("antigravity{}", env::consts::EXE_SUFFIX)))
}

impl Antigravity {
    pub fn new(executable: Option<PathBuf>, path: std::ffi::OsString) -> Result<Self> {
        let names = if cfg!(windows) { ["agy.exe", "antigravity.exe"] } else { ["agy", "antigravity"] };
        let own = [place::home().join(".local/bin")];
        let executable = executable.or_else(|| env::var_os("GUCCIBOT_ANTIGRAVITY").map(PathBuf::from));
        if let Some(file) = &executable
            && (!file.is_absolute() || !crate::client::is_executable(file))
        {
            return Err(Error::new("Set GUCCIBOT_ANTIGRAVITY to the absolute path of an executable Antigravity CLI."));
        }
        let account = if executable.is_none() { profile()? } else { None };
        let binary =
            executable.or_else(|| account.as_ref().and_then(|_| managed()).filter(|file| crate::client::is_executable(file)));
        let exe = find_program(binary, "GUCCIBOT_ANTIGRAVITY", &names, &own, &path)
            .ok_or_else(|| Error::new("Install Antigravity CLI or set up Antigravity in T3 Code, then reopen GucciBot."))?;
        Ok(Self { executable: exe, path, account })
    }

    fn start(&self, folder: &Path) -> Result<Program> {
        let mut command = Invocation::new(&self.executable);
        command.env("PATH", &self.path).current_dir(folder).args([
            "acp",
            "--stdio",
            "--sandbox",
            "--include-default-customizations=false",
        ]);
        if let Some(profile) = &self.account {
            command.arg("--gemini-dir").arg(profile).args(["--app-data-dir", "antigravity-acp"]);
        }
        #[cfg(windows)]
        command.creation_flags(0x0800_0000);
        Program::start(command).ok_or_else(stopped)
    }
}

fn stopped() -> Error {
    Error::new("Antigravity stopped. Check your installation and sign-in.")
}

fn request(program: &Program, id: u64, method: &str, params: Value) {
    program.send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}));
}

fn failure(reply: &Value) -> Error {
    if reply["error"]["message"].as_str().is_some_and(|s| s.contains("Authentication required")) {
        Error::new("Sign in to Antigravity in T3 Code or run agy acp --login for the standalone CLI.")
    } else {
        Error::new("Antigravity rejected the request. Check the selected model, session and account.")
    }
}

async fn ask(program: &mut Program, id: u64, method: &str, params: Value) -> Result<Value> {
    request(program, id, method, params);
    while let Some(mut message) = program.next().await {
        if message.get("method").is_some() {
            // Loading replays history. Never repeat an old message or permission.
            if !message["id"].is_null() {
                reject(program, &message);
            }
        } else if message["id"] == id {
            if method == "session/load" && message["error"]["code"] == -32002 {
                return Err(Error::MissingThread("Antigravity no longer has this conversation.".into()));
            }
            if message.get("error").is_some() || !message["result"].is_object() {
                return Err(failure(&message));
            }
            return Ok(message["result"].take());
        }
    }
    Err(stopped())
}

fn reject(program: &Program, message: &Value) {
    program.send(json!({"jsonrpc":"2.0","id":message["id"],"error":{"code":-32601,"message":"Unsupported request"}}));
}

async fn connect(agent: &Antigravity, folder: &Path, resume: Option<&str>, servers: Vec<Value>) -> Result<(Program, Value)> {
    let mut program = agent.start(folder)?;
    let init = ask(
        &mut program,
        1,
        "initialize",
        json!({"protocolVersion":1,"clientCapabilities":{},
        "clientInfo":{"name":"guccibot","version":env!("CARGO_PKG_VERSION")}}),
    )
    .await?;
    let caps = &init["agentCapabilities"];
    if init["protocolVersion"] != 1
        || caps["loadSession"] != true
        || caps["promptCapabilities"]["image"] != true
        || caps["mcpCapabilities"]["http"] != true
    {
        return Err(Error::new("Update Antigravity for session loading, images and HTTP tools."));
    }
    let mut params = json!({"cwd":folder,"mcpServers":servers});
    let method = if let Some(id) = resume {
        params["sessionId"] = json!(id);
        "session/load"
    } else {
        "session/new"
    };
    let session = ask(&mut program, 2, method, params).await?;
    if session["modes"]["currentModeId"].as_str().is_some_and(|mode| mode != "default") {
        let session_id = resume.or_else(|| session["sessionId"].as_str()).ok_or_else(stopped)?;
        ask(&mut program, 0, "session/set_mode", json!({"sessionId": session_id,"modeId":"default"})).await?;
    }
    Ok((program, session))
}

fn models(session: &Value) -> Vec<BrainModel> {
    session["models"]["availableModels"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let slug = m["modelId"].as_str()?;
            slug.starts_with("gemini-").then(|| BrainModel {
                provider: PROVIDER.into(),
                provider_name: "Antigravity".into(),
                slug: slug.into(),
                name: m["name"].as_str().unwrap_or(slug).into(),
                is_legacy: false,
                fast_option: None,
            })
        })
        .collect()
}

async fn select(program: &mut Program, session: &str, model: &BrainModel) -> Result<()> {
    if model.provider != PROVIDER || !model.slug.starts_with("gemini-") {
        return Err(Error::new("Choose a Gemini model."));
    }
    ask(program, 3, "session/set_model", json!({"sessionId":session,"modelId":model.slug})).await?;
    Ok(())
}

async fn bounded<T>(future: impl Future<Output = Result<T>>) -> Result<T> {
    timeout(WAIT, future).await.map_err(|_| Error::new("Antigravity didn't respond in time."))?
}

impl Agent for Antigravity {
    fn provider(&self) -> &'static str {
        PROVIDER
    }
    fn check(&self) -> BoxFuture<'_, Result<Found>> {
        Box::pin(bounded(async {
            let (_program, session) = connect(self, &env::temp_dir(), None, vec![]).await?;
            let models = models(&session);
            if models.is_empty() {
                return Err(Error::new("Antigravity offered no Gemini models."));
            }
            Ok(Found { name: "Antigravity".into(), models })
        }))
    }
    fn open(&self, opening: Opening) -> BoxFuture<'_, Result<Session>> {
        Box::pin(bounded(async move {
            let Opening { conversation, is_resuming, folder, model, tools, is_task, .. } = opening;
            let mut servers = vec![];
            let mut guard = None;
            if let Some(tools) = &tools {
                let (server, handle) = mcp::serve(tools.clone()).await?;
                guard = Some(handle);
                servers.push(server);
            }
            let resume = is_resuming.then_some(conversation.as_str());
            let (mut program, session) = connect(self, &folder, resume, servers).await?;
            let id = resume.or_else(|| session["sessionId"].as_str()).filter(|s| !s.is_empty()).ok_or_else(stopped)?.to_owned();
            select(&mut program, &id, &model).await?;
            let (commands, rx) = unbounded_channel();
            let (tx, happenings) = unbounded_channel();
            let conversation = id.clone();
            tokio::spawn(async move {
                let _guard = guard;
                let mut running = Running { program, id, tx, permissions: HashMap::new(), tools, is_task };
                let closed = running.tx.clone();
                let result = tokio::select! {
                    _=closed.closed()=>return,
                    result=running.run(rx)=>result,
                };
                _ = running.tx.send(Happening::Gone(result.err().map(|e| e.to_string())));
            });
            Ok(Session { conversation, commands, happenings })
        }))
    }
    fn judge(&self, _question: String, _schema: Value) -> BoxFuture<'_, Result<Value>> {
        Box::pin(async { Err(Error::new("Antigravity can't run a tool-free permission check. Ask for approval.")) })
    }
}

struct Running {
    program: Program,
    id: String,
    tx: UnboundedSender<Happening>,
    permissions: HashMap<String, Value>,
    tools: Option<std::sync::Arc<dyn super::Tools>>,
    is_task: bool,
}

fn outcome(options: &Value, allow: bool) -> Value {
    let kind = if allow { "allow_once" } else { "reject_once" };
    let option = options.as_array().into_iter().flatten().find(|o| o["kind"] == kind);
    match option.and_then(|o| o["optionId"].as_str()) {
        Some(id) => json!({"outcome":"selected","optionId":id}),
        None => json!({"outcome":"cancelled"}),
    }
}

impl Running {
    fn answer(&self, message: &Value, allow: bool) {
        let outcome = outcome(&message["params"]["options"], allow);
        self.program.send(json!({"jsonrpc":"2.0","id":message["id"],"result":{"outcome":outcome}}));
    }

    fn is_our_tool(&self, call: &Value) -> bool {
        let args = &call["rawInput"];
        call["name"] == "call_mcp_tool"
            && args["ServerName"] == "guccibot"
            && self.tools.as_ref().is_some_and(|tools| tools.list().iter().any(|t| t.spec["name"] == args["ToolName"]))
    }

    fn permission(&mut self, message: Value) {
        let call = &message["params"]["toolCall"];
        if self.is_our_tool(call) {
            return self.answer(&message, true);
        }
        let local = matches!(
            call["name"].as_str(),
            Some(
                "run_command"
                    | "view_file"
                    | "write_to_file"
                    | "replace_file_content"
                    | "multi_replace_file_content"
                    | "list_dir"
                    | "grep_search"
                    | "find_by_name"
            )
        );
        if call["name"].as_str().is_none() || (self.is_task && !local) {
            return self.answer(&message, false);
        }
        let id = message["id"].to_string();
        let about = call["title"].as_str().map(String::from);
        _ = self.tx.send(Happening::Asks(Request { id: id.clone(), tool: ANTIGRAVITY_TOOL.into(), input: call.clone(), about }));
        self.permissions.insert(id, message);
    }

    fn withdraw(&mut self) {
        for (id, message) in self.permissions.drain() {
            self.program.send(json!({"jsonrpc":"2.0","id":message["id"],"result":{"outcome":{"outcome":"cancelled"}}}));
            _ = self.tx.send(Happening::Withdrawn(id));
        }
    }

    async fn run(&mut self, mut rx: UnboundedReceiver<Command>) -> Result<()> {
        let mut queued = VecDeque::new();
        let mut turn = 3u64;
        let mut calls = super::Calls::default();
        let mut active = false;
        let mut cancelling = None;
        let mut closing = false;
        loop {
            if !active {
                match queued.pop_front() {
                    Some(Command::Use(model)) => {
                        bounded(select(&mut self.program, &self.id, &model)).await?;
                        continue;
                    }
                    Some(Command::Say { text, images }) => {
                        let mut prompt = vec![json!({"type":"text","text":text})];
                        prompt.extend(
                            images.into_iter().map(
                                |image| json!({"type":"image","mimeType":image.mime_type,"data":STANDARD.encode(image.data)}),
                            ),
                        );
                        turn += 1;
                        calls.0.clear();
                        request(&self.program, turn, "session/prompt", json!({"sessionId":self.id,"prompt":prompt}));
                        active = true;
                        _ = self.tx.send(Happening::Began);
                    }
                    None if closing => return Ok(()),
                    _ => {}
                }
            }
            let message = tokio::select! {
                command = rx.recv(), if !closing => {
                    match command {
                        Some(Command::Interrupt) => {
                            queued.retain(|c| matches!(c, Command::Use(_)));
                            if active && cancelling.is_none() {
                                self.withdraw();
                                cancelling = Some(tokio::time::Instant::now() + WAIT);
                                self.program.send(json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":self.id}}));
                            }
                        }
                        Some(Command::Reply { request, reply }) => {
                            if let Some(message) = self.permissions.remove(&request) {
                                self.answer(&message, reply == Reply::Allow);
                            }
                        }
                        Some(command) => queued.push_back(command),
                        None => closing = true,
                    }
                    continue;
                }
                message = self.program.next() => message.ok_or_else(stopped)?,
                _ = async { if let Some(deadline) = cancelling { tokio::time::sleep_until(deadline).await } }, if cancelling.is_some() => return Err(stopped()),
            };
            let params = &message["params"];
            let current = active && cancelling.is_none() && params["sessionId"] == self.id;
            match message["method"].as_str() {
                Some("session/update") if current => {
                    let update = &params["update"];
                    if matches!(update["sessionUpdate"].as_str(), Some("tool_call" | "tool_call_update")) {
                        use crate::activity::{Status, Tool};
                        let status = match update["status"].as_str() {
                            Some("completed") => Status::Succeeded,
                            Some("failed") => Status::Failed,
                            Some("pending" | "in_progress") => Status::Running,
                            None if update["sessionUpdate"] == "tool_call" => Status::Running,
                            _ => continue,
                        };
                        let tool = match update["kind"].as_str() {
                            Some("execute") => Tool::Command,
                            Some("read") => Tool::Read,
                            Some("edit" | "delete" | "move") => Tool::Edit,
                            Some("search") => Tool::Search,
                            Some("fetch") => Tool::Web,
                            _ => Tool::Tool,
                        };
                        if let Some(event) = calls.update(&update["toolCallId"], Some(tool), status) {
                            _ = self.tx.send(event);
                        }
                    } else if update["sessionUpdate"] == "agent_message_chunk"
                        && update["content"]["type"] == "text"
                        && let Some(text) = update["content"]["text"].as_str()
                    {
                        _ = self.tx.send(Happening::Text { message: turn.to_string(), piece: text.into() });
                    }
                }
                Some("session/request_permission") if current && !message["id"].is_null() => self.permission(message),
                Some(_) if !message["id"].is_null() => reject(&self.program, &message),
                None if active && message["id"] == turn => {
                    active = false;
                    self.withdraw();
                    let ending = match message["result"]["stopReason"].as_str() {
                        _ if cancelling.take().is_some() => Ending::Interrupted,
                        Some("end_turn") => Ending::Completed,
                        Some("cancelled") => Ending::Interrupted,
                        Some("max_tokens") => Ending::Failed("Gemini reached its response limit.".into()),
                        Some("refusal") => Ending::Failed("Gemini declined the request.".into()),
                        _ => Ending::Failed(failure(&message).to_string()),
                    };
                    _ = self.tx.send(Happening::Finished(ending));
                }
                _ => {}
            }
        }
    }
}
