use std::{collections::HashMap, env, mem, path::PathBuf, process::Stdio, sync::Arc, time::Duration};

use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::future::{BoxFuture, FutureExt};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Split},
    process::{Child, ChildStderr, ChildStdin, ChildStdout, Command as Program},
    sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
    task::JoinHandle,
    time::timeout,
};
use unicode_segmentation::UnicodeSegmentation;
use uuid::Uuid;

use super::{Agent, Ask, Command, Ending, Found, Happening, Opening, Permission, Reply, Request, Role, Session, Tools};
use crate::{
    Error, Result,
    brain_model::BrainModel,
    chat_image::ChatImage,
    client::{Asked, find_program},
    place,
};

const TIMEOUT: Duration = Duration::from_secs(30);
const NAMES: &[&str] = if cfg!(windows) { &["claude.exe", "claude.cmd"] } else { &["claude"] };
/// What Claude Code sets for the programs it runs. With these, ours would take itself for a part of that session.
const NESTED: &[&str] = &[
    "AI_AGENT",
    "CLAUDECODE",
    "CLAUDE_AGENT_SDK_VERSION",
    "CLAUDE_CODE_CHILD_NOTES_DIR",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_CODE_MESSAGING_TOKEN",
    "CLAUDE_CODE_SESSION_ATTENDED",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_STARTER_READS_FOLDER_SETTINGS",
    "CLAUDE_CODE_TASK_LIST_ID",
    "CLAUDE_EFFORT",
    "CLAUDE_PID",
];
/// What Claude Code calls T3Bot's tools.
const SERVER: &str = "t3bot";
const QUESTION: &str = "AskUserQuestion";
const HELLO: &str = "hello";

/// The Claude Code the user has installed.
#[derive(Debug, Clone)]
pub struct Claude {
    executable: PathBuf,
}

impl Claude {
    /// Finds the `claude` command, or uses the one given.
    pub fn new(executable: Option<PathBuf>) -> Result<Self> {
        let own = [place::home().join(".local").join("bin"), place::home().join(".claude").join("local")];
        find_program(executable, "T3BOT_CLAUDE", NAMES, &own)
            .map(|executable| Self { executable })
            .ok_or_else(|| Error::new("I can't find the claude command. Install Claude Code, then reopen T3Bot."))
    }

    fn program(&self) -> Program {
        let mut program = Program::new(&self.executable);
        program.stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        NESTED.iter().for_each(|name| _ = program.env_remove(name));
        #[cfg(windows)]
        program.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        program
    }

    fn conversation(&self) -> Program {
        let mut program = self.program();
        program.args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"]);
        program.args(["--include-partial-messages", "--permission-prompt-tool", "stdio"]);
        program
    }

    async fn is_signed_in(&self) -> Result<bool> {
        let output = self.program().args(["auth", "status"]).stdin(Stdio::null()).output();
        let output = timeout(TIMEOUT, output).await.map_err(|_| too_slow())?.map_err(|_| failed())?;
        // It also tells who the user is, which is none of T3Bot's business.
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Status {
            logged_in: bool,
        }
        let status: Status = serde_json::from_slice(&output.stdout).map_err(|_| unfamiliar())?;
        Ok(status.logged_in)
    }
}

impl Agent for Claude {
    fn permissions(&self) -> &'static [Permission] {
        &[Permission::Ask, Permission::AcceptEdits, Permission::Plan, Permission::Auto]
    }

    fn check(&self) -> BoxFuture<'_, Result<Found>> {
        async {
            if !self.is_signed_in().await? {
                return Err(Error::new("Claude Code isn't signed in. Sign in with it in a terminal, then try again."));
            }
            let mut program = self.conversation();
            program.args(["--strict-mcp-config", "--setting-sources", "project", "--no-session-persistence"]);
            program.current_dir(env::temp_dir());
            let (_, hello) = Running::start(program, String::new(), None, unbounded_channel().0).await?;
            let models: Vec<_> = hello.models.into_iter().filter(|model| model.value != "default").map(Model::into).collect();
            if models.is_empty() {
                return Err(unfamiliar());
            }
            Ok(Found { name: format!("Claude Code {}", hello.claude_code_version), models })
        }
        .boxed()
    }

    fn open(&self, opening: Opening) -> BoxFuture<'_, Result<Session>> {
        async move {
            let Opening { conversation, is_resuming, folder, model, role } = opening;
            let mut program = self.conversation();
            program.current_dir(folder);
            program.args([if is_resuming { "--resume" } else { "--session-id" }, &conversation]);
            program.args(["--model", &model.slug]);
            if let Some(effort) = effort(&model) {
                program.args(["--effort", effort]);
            }
            let (mode, tools) = match role {
                Role::Bot(tools) => {
                    // The user's own settings may allow more than a bot should do by itself.
                    program.args(["--strict-mcp-config", "--setting-sources", "project"]);
                    program.arg(format!("--allowedTools=mcp__{SERVER}__*,WebSearch,WebFetch"));
                    program.arg(format!("--disallowedTools={QUESTION}"));
                    ("manual", Some(tools))
                }
                Role::Work(Permission::Ask) => ("manual", None),
                Role::Work(Permission::AcceptEdits) => ("acceptEdits", None),
                Role::Work(Permission::Plan) => ("plan", None),
                Role::Work(Permission::Auto) => ("auto", None),
            };
            program.args(["--permission-mode", mode]);
            let (commands, orders) = unbounded_channel();
            let (happened, happenings) = unbounded_channel();
            let (running, _) = Running::start(program, conversation, tools, happened).await?;
            tokio::spawn(running.run(orders));
            Ok(Session { commands, happenings })
        }
        .boxed()
    }
}

/// What it answers to the first request. It also tells about the user's account, which is left where it is.
#[derive(Deserialize)]
struct Hello {
    claude_code_version: String,
    models: Vec<Model>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Model {
    value: String,
    /// What a short name such as "opus" stands for today.
    resolved_model: Option<String>,
    display_name: String,
    #[serde(default)]
    supported_effort_levels: Vec<String>,
    /// Older models, which its own menu keeps apart.
    #[serde(default)]
    overflow: bool,
}

/// Named as T3 Code names them, so a bot keeps its model when the user changes between the two.
impl From<Model> for BrainModel {
    fn from(model: Model) -> Self {
        Self {
            provider: "claudeAgent".into(),
            provider_name: "Claude".into(),
            slug: model.resolved_model.unwrap_or(model.value),
            name: model.display_name,
            is_legacy: model.overflow,
            fast_option: model.supported_effort_levels.iter().any(|level| level == "low").then(|| "effort=low".into()),
        }
    }
}

/// The setting is written for T3 Code, as "effort=low".
fn effort(model: &BrainModel) -> Option<&str> {
    Some(model.fast_option.as_ref()?.split_once('=')?.1)
}

struct Running {
    child: Child,
    output: Split<BufReader<ChildStdout>>,
    complaints: JoinHandle<String>,
    /// Gone once the session is to end.
    input: Option<UnboundedSender<Value>>,
    happenings: UnboundedSender<Happening>,
    conversation: String,
    tools: Option<Arc<dyn Tools>>,
    /// What waits for the user, with the input it came with.
    open: HashMap<String, (Ask, Value)>,
    is_in_turn: bool,
    /// The message being written, and whether any of its text came.
    message: String,
    is_streamed: bool,
}

impl Running {
    /// Returns once the program has shown that it's there and understands.
    async fn start(
        mut program: Program, conversation: String, tools: Option<Arc<dyn Tools>>, happenings: UnboundedSender<Happening>,
    ) -> Result<(Self, Hello)> {
        let mut child = program.stdin(Stdio::piped()).spawn().map_err(|_| failed())?;
        let (Some(stdin), Some(stdout), Some(stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
            return Err(failed());
        };
        let (input, lines) = unbounded_channel();
        tokio::spawn(write(stdin, lines));
        let mut running = Self {
            child,
            output: BufReader::new(stdout).split(b'\n'),
            complaints: tokio::spawn(last_words(stderr)),
            input: Some(input),
            happenings,
            conversation,
            tools,
            open: HashMap::new(),
            is_in_turn: false,
            message: String::new(),
            is_streamed: false,
        };
        let servers = if running.tools.is_some() { json!([SERVER]) } else { json!([]) };
        running.request(HELLO, json!({"subtype": "initialize", "hooks": null, "sdkMcpServers": servers}));
        let hello = timeout(TIMEOUT, running.greet()).await.map_err(|_| too_slow())??;
        Ok((running, hello))
    }

    async fn greet(&mut self) -> Result<Hello> {
        while let Ok(Some(line)) = self.output.next_segment().await {
            let Ok(said) = serde_json::from_slice::<Value>(&line) else { continue };
            let response = &said["response"];
            if said["type"] == "control_response" && response["request_id"] == HELLO {
                return Hello::deserialize(&response["response"]).map_err(|_| unfamiliar());
            }
            if said["startup_failure_reason"] == "resume_target_not_found" {
                return Err(Error::MissingThread("Claude Code no longer has this conversation.".into()));
            }
            self.hear(said);
        }
        Err(Error::new(self.reason().await))
    }

    async fn run(mut self, mut commands: UnboundedReceiver<Command>) {
        loop {
            tokio::select! {
                line = self.output.next_segment() => match line {
                    // A line that can't be read is left out. It never counts as a yes to anything.
                    Ok(Some(line)) => _ = serde_json::from_slice(&line).map(|said| self.hear(said)),
                    _ => break,
                },
                command = commands.recv(), if self.input.is_some() => match command {
                    Some(command) => self.obey(command),
                    None => {
                        // Nobody is left to answer.
                        for (id, (ask, input)) in mem::take(&mut self.open) {
                            self.respond(&id, decision(&ask, input, Reply::Decline));
                        }
                        self.input = None;
                    }
                },
                () = self.happenings.closed() => return,
            }
        }
        let was_asked = self.input.is_none();
        let reason = self.reason().await;
        self.tell(Happening::Gone((!was_asked).then_some(reason)));
    }

    /// Why the program ended, for the user.
    async fn reason(&mut self) -> String {
        _ = timeout(Duration::from_secs(2), self.child.wait()).await;
        let said = timeout(Duration::from_secs(1), &mut self.complaints).await;
        let said = said.ok().and_then(|said| said.ok()).unwrap_or_default();
        match said.trim() {
            "" => "Claude Code stopped unexpectedly.".into(),
            said => format!("Claude Code stopped. It said: {said}"),
        }
    }

    fn obey(&mut self, command: Command) {
        match command {
            Command::Say { text, images } => {
                let text = (!text.is_empty()).then(|| json!({"type": "text", "text": text}));
                let content: Vec<_> = text.into_iter().chain(images.iter().map(picture)).collect();
                self.send(json!({
                    "type": "user",
                    "message": {"role": "user", "content": content},
                    "parent_tool_use_id": null,
                    "session_id": self.conversation,
                }));
            }
            Command::Reply { request, reply } => {
                if let Some((ask, input)) = self.open.remove(&request) {
                    self.respond(&request, decision(&ask, input, reply));
                }
            }
            Command::Interrupt => self.order(json!({"subtype": "interrupt"})),
            Command::Use(model) => {
                self.order(json!({"subtype": "set_model", "model": model.slug}));
                self.order(json!({"subtype": "apply_flag_settings", "settings": {"effortLevel": effort(&model)}}));
            }
        }
    }

    fn hear(&mut self, said: Value) {
        // Agents under this one are its own business, except for what they ask.
        if !said["parent_tool_use_id"].is_null() {
            return;
        }
        match said["type"].as_str().unwrap_or_default() {
            "system" if said["subtype"] == "init" => self.begin(),
            "system" if said["subtype"] == "background_tasks_changed" => {
                if let Some(tasks) = said["tasks"].as_array() {
                    self.tell(Happening::Background(tasks.len()));
                }
            }
            "stream_event" => self.stream(&said["event"]),
            // The whole message, for what wasn't streamed, such as an error the program writes itself.
            "assistant" => {
                let id = text(&said["message"]["id"]);
                if self.is_streamed && id == self.message {
                    return;
                }
                for block in said["message"]["content"].as_array().into_iter().flatten().filter(|block| block["type"] == "text") {
                    self.say(&id, text(&block["text"]));
                }
            }
            "result" => {
                self.begin();
                self.is_in_turn = false;
                self.tell(Happening::Finished(ending(&said)));
            }
            "control_request" => self.asked(&text(&said["request_id"]), &said["request"]),
            "control_cancel_request" => {
                let id = text(&said["request_id"]);
                if self.open.remove(&id).is_some() {
                    self.tell(Happening::Withdrawn(id));
                }
            }
            _ => {}
        }
    }

    fn stream(&mut self, event: &Value) {
        if event["type"] == "message_start" {
            (self.message, self.is_streamed) = (text(&event["message"]["id"]), false);
        } else if event["delta"]["type"] == "text_delta" {
            self.is_streamed = true;
            self.say(&self.message.clone(), text(&event["delta"]["text"]));
        }
    }

    fn begin(&mut self) {
        if !mem::replace(&mut self.is_in_turn, true) {
            self.tell(Happening::Began);
        }
    }

    fn say(&mut self, message: &str, piece: String) {
        self.begin();
        self.tell(Happening::Text { message: message.into(), piece });
    }

    fn asked(&mut self, id: &str, request: &Value) {
        match request["subtype"].as_str().unwrap_or_default() {
            "can_use_tool" => match ask(request) {
                Some(ask) => {
                    self.open.insert(id.into(), (ask.clone(), request["input"].clone()));
                    self.tell(Happening::Asks(Request { id: id.into(), ask }));
                }
                None => self.respond(id, json!({"behavior": "deny", "message": "T3Bot couldn't read this request."})),
            },
            "mcp_message" if request["server_name"] == SERVER && self.tools.is_some() => {
                let (tools, input) = (self.tools.clone(), self.input.clone());
                let (id, message) = (id.to_string(), request["message"].clone());
                // On its own, since a tool may take long.
                tokio::spawn(async move {
                    if let (Some(tools), Some(input)) = (tools, input) {
                        _ = input.send(success(&id, json!({"mcp_response": serve(&*tools, message).await})));
                    }
                });
            }
            _ => self.send(json!({
                "type": "control_response",
                "response": {"subtype": "error", "request_id": id, "error": "T3Bot doesn't know this request."},
            })),
        }
    }

    fn order(&self, request: Value) {
        self.request(&Uuid::new_v4().to_string(), request);
    }

    fn request(&self, id: &str, request: Value) {
        self.send(json!({"type": "control_request", "request_id": id, "request": request}));
    }

    fn respond(&self, id: &str, response: Value) {
        self.send(success(id, response));
    }

    fn send(&self, message: Value) {
        if let Some(input) = &self.input {
            _ = input.send(message);
        }
    }

    fn tell(&self, happening: Happening) {
        _ = self.happenings.send(happening);
    }
}

/// On its own, or a long message could fill the pipe while the program waits to be read.
async fn write(mut stdin: ChildStdin, mut lines: UnboundedReceiver<Value>) {
    while let Some(line) = lines.recv().await {
        if stdin.write_all(format!("{line}\n").as_bytes()).await.is_err() || stdin.flush().await.is_err() {
            return;
        }
    }
}

/// Reads everything, or the program would hang once the pipe is full, and keeps the end.
async fn last_words(mut stderr: ChildStderr) -> String {
    let (mut kept, mut more) = (vec![], [0; 4096]);
    while let Ok(count @ 1..) = stderr.read(&mut more).await {
        kept.extend_from_slice(&more[..count]);
        kept.drain(..kept.len().saturating_sub(4096));
    }
    let said = String::from_utf8_lossy(&kept);
    let said = said.trim();
    let start = said.grapheme_indices(true).rev().nth(299).map_or(0, |(at, _)| at);
    said[start..].into()
}

fn ask(request: &Value) -> Option<Ask> {
    let (tool, input) = (request["tool_name"].as_str()?, request["input"].as_object()?);
    if tool != QUESTION {
        let about = request["description"].as_str().map(String::from);
        return Some(Ask::Approval { tool: tool.into(), input: input.clone().into(), about });
    }
    // Its questions have no ids. The answers are filed under their text.
    let questions = input.get("questions")?.as_array()?.iter().zip(1..).map(|(question, number)| {
        let mut question = question.as_object()?.clone();
        question.insert("id".into(), number.to_string().into());
        serde_json::from_value::<Asked>(question.into()).ok()
    });
    let questions: Vec<_> = questions.collect::<Option<_>>()?;
    (!questions.is_empty()).then_some(Ask::Questions(questions))
}

/// Only a reply that fits what was asked allows anything.
fn decision(ask: &Ask, mut input: Value, reply: Reply) -> Value {
    let is_allowed = match (ask, reply) {
        (Ask::Approval { .. }, Reply::Allow) => true,
        (Ask::Questions(asked), Reply::Answers(given)) => {
            let answer = |asked: &Asked| Some((asked.question.clone(), given.get(&asked.id)?.join(", ").into()));
            let answers: Map<_, _> = asked.iter().filter_map(answer).collect();
            let is_answered = !answers.is_empty();
            input["answers"] = answers.into();
            is_answered
        }
        _ => false,
    };
    if is_allowed {
        json!({"behavior": "allow", "updatedInput": input})
    } else {
        json!({"behavior": "deny", "message": "The user declined this."})
    }
}

/// Answers one message of MCP, which Claude Code speaks with tools.
async fn serve(tools: &dyn Tools, message: Value) -> Value {
    let (id, params) = (&message["id"], &message["params"]);
    let result = match message["method"].as_str().unwrap_or_default() {
        "initialize" => json!({
            "protocolVersion": params["protocolVersion"],
            "capabilities": {"tools": {}},
            "serverInfo": {"name": SERVER, "version": env!("CARGO_PKG_VERSION")},
        }),
        "tools/list" => json!({"tools": tools.list()}),
        "tools/call" => {
            let called = tools.call(params["name"].as_str().unwrap_or_default(), params["arguments"].clone()).await;
            let is_error = called.is_err();
            let text = called.unwrap_or_else(|error| error.to_string());
            json!({"content": [{"type": "text", "text": text}], "isError": is_error})
        }
        // A notification wants no answer, but the request it came in does.
        _ if id.is_null() => return json!({"jsonrpc": "2.0", "id": 0, "result": {}}),
        "ping" => json!({}),
        _ => return json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "Method not found"}}),
    };
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn ending(result: &Value) -> Ending {
    if result["terminal_reason"].as_str().is_some_and(|reason| reason.starts_with("aborted_")) {
        return Ending::Interrupted;
    }
    if result["subtype"] == "success" && result["is_error"] != true {
        return Ending::Completed;
    }
    let errors = result["errors"].as_array().into_iter().flatten();
    let said = errors.chain([&result["result"]]).find_map(|error| error.as_str().filter(|error| !error.starts_with("[ede_")));
    Ending::Failed(said.unwrap_or("Claude Code stopped with an error.").into())
}

fn success(id: &str, response: Value) -> Value {
    json!({"type": "control_response", "response": {"subtype": "success", "request_id": id, "response": response}})
}

fn picture(image: &ChatImage) -> Value {
    let data = STANDARD.encode(&image.data);
    json!({"type": "image", "source": {"type": "base64", "media_type": image.mime_type, "data": data}})
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().into()
}

fn failed() -> Error {
    Error::new("I couldn't start Claude Code.")
}

fn too_slow() -> Error {
    Error::no_answer("Claude Code took too long to answer.")
}

fn unfamiliar() -> Error {
    Error::new("This version of Claude Code answers in a way I don't understand. Try updating it, or T3Bot.")
}
