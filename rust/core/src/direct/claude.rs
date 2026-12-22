use std::{collections::HashMap, env, ffi::OsString, mem, path::PathBuf, process::Stdio, sync::Arc, time::Duration};

use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::future::{BoxFuture, FutureExt};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command as Invocation,
    sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
    time::timeout,
};
use uuid::Uuid;

use super::{
    Agent, Command, DECLINED, Ending, Found, Happening, Opening, Reply, Request, Session, SignIn, Tool, Tools,
    program::{Program, Whole, complaint, last_words, run_once},
};
use crate::{Error, Result, brain_model::BrainModel, chat_image::ChatImage, client::find_program, place};

const NAME: &str = "Claude Code";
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
/// What Claude Code calls GucciBot's tools.
const SERVER: &str = "guccibot";
/// What T3 Code calls it, so a bot keeps its model when the user changes between the two.
pub const PROVIDER: &str = "claudeAgent";
const HELLO: &str = "hello";
/// Claude Code runs some commands it takes for harmless without asking. Its hook for these makes it ask about every one.
const SHELLS: &str = "Bash|PowerShell";
const ASK: &str = "guccibot-ask";
/// With many tools, Claude Code shows only their names until it looks one up. It then may guess what one takes, and
/// start a thread without its task. A tool with this in its `_meta` is there in full from the start.
const ALWAYS: &str = "anthropic/alwaysLoad";

/// The Claude Code the user has installed.
#[derive(Debug, Clone)]
pub struct Claude {
    executable: PathBuf,
    path: OsString,
}

impl Claude {
    /// Finds the `claude` command, or uses the one given. It runs with `path` as its PATH.
    pub fn new(executable: Option<PathBuf>, path: OsString) -> Result<Self> {
        let own = [place::home().join(".local").join("bin"), place::home().join(".claude").join("local")];
        find_program(executable, "GUCCIBOT_CLAUDE", NAMES, &own, &path)
            .map(|executable| Self { executable, path })
            .ok_or_else(|| Error::new("I can't find the claude command. Install Claude Code, then reopen GucciBot."))
    }

    fn program(&self) -> Invocation {
        let mut program = Invocation::new(&self.executable);
        program.env("PATH", &self.path).kill_on_drop(true);
        NESTED.iter().for_each(|name| _ = program.env_remove(name));
        #[cfg(windows)]
        program.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        program
    }

    fn conversation(&self) -> Invocation {
        let mut program = self.program();
        program.args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"]);
        program.args(["--include-partial-messages", "--permission-prompt-tool", "stdio"]);
        program
    }

    async fn is_signed_in(&self) -> Result<bool> {
        let output = self.program().args(["auth", "status"]).stdin(Stdio::null()).output();
        let output = timeout(TIMEOUT, output).await.map_err(|_| too_slow())?.map_err(|_| failed())?;
        // It also tells who the user is, which is none of GucciBot's business.
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Status {
            logged_in: bool,
        }
        let status: Status = serde_json::from_slice(&output.stdout).map_err(|_| unfamiliar())?;
        Ok(status.logged_in)
    }
}

/// All that a model which reads what nobody should trust may have. Claude Code takes the answer's shape with it.
const ANSWERS: &str = "StructuredOutput";

impl Claude {
    /// Has a model read text that strangers wrote, such as mail, and answer in the shape of `schema`. It has no tools and
    /// keeps nothing, so whatever the text tells it to do, it can only write an answer. Claude Code says what it gave the
    /// model before the model starts. If that's anything more, this ends it there. `instructions` is one line, as Windows
    /// can't pass more to a `.cmd`.
    pub async fn read_untrusted(&self, instructions: &str, text: String, schema: &Value) -> Result<Value> {
        let mut program = self.program();
        program.env("ENABLE_CLAUDEAI_MCP_SERVERS", "false").current_dir(env::temp_dir());
        program.args(["-p", "--model", "sonnet", "--tools", "", "--strict-mcp-config", "--safe-mode", "--setting-sources", ""]);
        program.args(["--disable-slash-commands", "--no-session-persistence", "--system-prompt", instructions]);
        program.args(["--input-format", "stream-json", "--output-format", "stream-json", "--verbose"]);
        program.args(["--json-schema", &schema.to_string()]);
        let mut program = Program::start(program).ok_or_else(failed)?;
        program.send(json!({"type": "user", "message": {"role": "user", "content": text}}));
        program.end();
        let mut is_harmless = false;
        while let Some(mut said) = program.next().await {
            if said["type"] == "system" && said["subtype"] == "init" {
                let has_only_answers = said["tools"].as_array().is_some_and(|tools| tools.iter().all(|tool| tool == ANSWERS));
                is_harmless = has_only_answers && said["mcp_servers"].as_array().is_some_and(Vec::is_empty);
                if !is_harmless {
                    return Err(Error::new("Claude Code gave the reader tools, so GucciBot stopped it. Try updating GucciBot."));
                }
            } else if said["type"] == "result" {
                if !is_harmless {
                    return Err(unfamiliar());
                }
                if let Ending::Failed(why) = ending(&said) {
                    return Err(Error::new(why));
                }
                return match said["structured_output"].take() {
                    Value::Null => Err(Error::new("Claude Code gave no answer.")),
                    answer => Ok(answer),
                };
            }
        }
        Err(Error::new(program.reason(NAME).await))
    }
}

impl Agent for Claude {
    fn provider(&self) -> &'static str {
        PROVIDER
    }

    fn check(&self) -> BoxFuture<'_, Result<Found>> {
        async {
            if !self.is_signed_in().await? {
                return Err(Error::NotSignedIn(NAME));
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

    fn sign_in(&self) -> Option<BoxFuture<'_, Result<SignIn>>> {
        let sign_in = async {
            let mut login = self.program();
            login.args(["auth", "login", "--claudeai"]).current_dir(env::temp_dir());
            let mut login = Whole::start(login).ok_or_else(failed)?;
            let pipes = (login.0.stdin.take(), login.0.stdout.take(), login.0.stderr.take());
            let (Some(mut stdin), Some(stdout), Some(stderr)) = pipes else { return Err(failed()) };
            let (mut said, complaints) = (BufReader::new(stdout).lines(), tokio::spawn(last_words(stderr)));
            let page = async {
                while let Ok(Some(line)) = said.next_line().await {
                    if let Some(page) = super::page(line.trim()) {
                        return Some(page);
                    }
                }
                None
            };
            let Some(page) = timeout(TIMEOUT, page).await.map_err(|_| too_slow())? else {
                return Err(super::not_signed_in(NAME, &complaints.await.unwrap_or_default()));
            };
            let (codes, mut given) = unbounded_channel::<String>();
            let claude = self.clone();
            let done = async move {
                loop {
                    tokio::select! {
                        said = said.next_line() => if !matches!(said, Ok(Some(_))) { break; },
                        Some(code) = given.recv() => { _ = stdin.write_all(format!("{code}\n").as_bytes()).await; }
                    }
                }
                _ = login.0.wait().await;
                match claude.is_signed_in().await? {
                    true => Ok(()),
                    false => Err(super::not_signed_in(NAME, &complaints.await.unwrap_or_default())),
                }
            };
            Ok(SignIn { page, opens_itself: true, codes: Some(codes), done: done.boxed() })
        };
        Some(sign_in.boxed())
    }

    fn open(&self, opening: Opening) -> BoxFuture<'_, Result<Session>> {
        async move {
            let Opening { conversation, is_resuming, folder, model, tools, is_task, .. } = opening;
            let mut program = self.conversation();
            program.current_dir(folder);
            program.args([if is_resuming { "--resume" } else { "--session-id" }, &conversation]);
            program.args(["--model", &model.slug]);
            if let Some(effort) = effort(&model) {
                program.args(["--effort", effort]);
            }
            // The user's own settings may allow more than a bot should do by itself.
            program.args(["--strict-mcp-config", "--permission-mode", "manual"]);
            if !is_task {
                program.args(["--setting-sources", "project"]);
                program.arg(format!("--allowedTools=mcp__{SERVER}__*,WebSearch,WebFetch"));
            } else {
                let ask = ["Read", "Glob", "Grep", "Bash", "Write", "Edit"];
                if tools.is_some() {
                    program.arg(format!("--allowedTools=mcp__{SERVER}__*,WebSearch,WebFetch,Agent"));
                    program.arg(format!("--tools={},WebSearch,WebFetch,Agent", ask.join(",")));
                } else {
                    program.arg(format!("--tools={}", ask.join(",")));
                }
                program.env("ENABLE_CLAUDEAI_MCP_SERVERS", "false");
                program.args(["--safe-mode", "--setting-sources", "", "--no-session-persistence", "--disable-slash-commands"]);
                // Manual mode alone lets some commands and file reads through without asking.
                program.arg("--settings").arg(json!({"permissions": {"ask": ask}}).to_string());
            }
            // A bot asks in its own words.
            program.arg("--disallowedTools=AskUserQuestion");
            let (commands, orders) = unbounded_channel();
            let (happened, happenings) = unbounded_channel();
            let (running, _) = Running::start(program, conversation.clone(), tools, happened).await?;
            tokio::spawn(running.run(orders));
            Ok(Session { conversation, commands, happenings })
        }
        .boxed()
    }

    fn judge(&self, question: String, schema: Value) -> BoxFuture<'_, Result<Value>> {
        async move {
            let mut program = self.program();
            program.args(["-p", "--model", "haiku", "--tools", "", "--strict-mcp-config", "--setting-sources", "project"]);
            program.args(["--no-session-persistence", "--output-format", "json", "--json-schema", &schema.to_string()]);
            program.current_dir(env::temp_dir());
            let output = run_once(program, question).await.ok_or_else(failed)?;
            let mut said: Value = serde_json::from_slice(&output.stdout).map_err(|_| {
                complaint(&output).map_or_else(unfamiliar, |said| Error::new(format!("Claude Code said: {said}")))
            })?;
            match said["structured_output"].take() {
                Value::Null => Err(Error::new(said["result"].as_str().unwrap_or("Claude Code gave no answer."))),
                answer => Ok(answer),
            }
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

impl From<Model> for BrainModel {
    fn from(model: Model) -> Self {
        Self {
            provider: PROVIDER.into(),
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
    calls: super::Calls,
    program: Program,
    happenings: UnboundedSender<Happening>,
    conversation: String,
    tools: Option<Arc<dyn Tools>>,
    /// What waits for the user, by request, with the input it came with.
    open: HashMap<String, Value>,
    is_in_turn: bool,
    message: String,
    streamed: String,
}

impl Running {
    /// Returns once the program has shown that it's there and understands.
    async fn start(
        program: Invocation, conversation: String, tools: Option<Arc<dyn Tools>>, happenings: UnboundedSender<Happening>,
    ) -> Result<(Self, Hello)> {
        let mut running = Self {
            program: Program::start(program).ok_or_else(failed)?,
            happenings,
            conversation,
            tools,
            calls: super::Calls::default(),
            open: HashMap::new(),
            is_in_turn: false,
            message: String::new(),
            streamed: String::new(),
        };
        let servers = if running.tools.is_some() { json!([SERVER]) } else { json!([]) };
        let hooks = if running.conversation.is_empty() {
            Value::Null
        } else {
            json!({"PreToolUse": [{"matcher": SHELLS, "hookCallbackIds": [ASK]}]})
        };
        running.request(HELLO, json!({"subtype": "initialize", "hooks": hooks, "sdkMcpServers": servers}));
        let hello = timeout(TIMEOUT, running.greet()).await.map_err(|_| too_slow())??;
        Ok((running, hello))
    }

    async fn greet(&mut self) -> Result<Hello> {
        while let Some(said) = self.program.next().await {
            let response = &said["response"];
            if said["type"] == "control_response" && response["request_id"] == HELLO {
                return Hello::deserialize(&response["response"]).map_err(|_| unfamiliar());
            }
            if said["startup_failure_reason"] == "resume_target_not_found" {
                return Err(Error::MissingThread("Claude Code no longer has this conversation.".into()));
            }
            self.hear(said);
        }
        Err(Error::new(self.program.reason(NAME).await))
    }

    async fn run(mut self, mut commands: UnboundedReceiver<Command>) {
        loop {
            tokio::select! {
                said = self.program.next() => match said {
                    Some(said) => self.hear(said),
                    None => break,
                },
                command = commands.recv(), if !self.program.is_ending() => match command {
                    Some(command) => self.obey(command),
                    None => {
                        // Nobody is left to answer.
                        for (id, input) in mem::take(&mut self.open) {
                            self.respond(&id, decision(input, Reply::Deny(DECLINED.into())));
                        }
                        self.program.end();
                    }
                },
                () = self.happenings.closed() => return,
            }
        }
        let was_asked = self.program.is_ending();
        let reason = self.program.reason(NAME).await;
        self.tell(Happening::Gone((!was_asked).then_some(reason)));
    }

    fn obey(&mut self, command: Command) {
        match command {
            Command::Say { text, images } => {
                let text = (!text.is_empty()).then(|| json!({"type": "text", "text": text}));
                let content: Vec<_> = text.into_iter().chain(images.iter().map(picture)).collect();
                self.program.send(json!({
                    "type": "user",
                    "message": {"role": "user", "content": content},
                    "parent_tool_use_id": null,
                    "session_id": self.conversation,
                }));
            }
            Command::Reply { request, reply } => {
                if let Some(input) = self.open.remove(&request) {
                    self.respond(&request, decision(input, reply));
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
            "user" => {
                for block in said["message"]["content"].as_array().into_iter().flatten() {
                    if block["type"] == "tool_result" {
                        use crate::activity::Status;
                        let status = if block["is_error"] == true { Status::Failed } else { Status::Succeeded };
                        if let Some(event) = self.calls.update(&block["tool_use_id"], None, status) {
                            self.tell(event);
                        }
                    }
                }
            }
            // The whole message, for what wasn't streamed, such as an error the program writes itself.
            "assistant" => {
                for block in said["message"]["content"].as_array().into_iter().flatten() {
                    self.tool_use(block);
                }
                let id = text(&said["message"]["id"]);
                let blocks = said["message"]["content"].as_array().into_iter().flatten().filter(|block| block["type"] == "text");
                if id == self.message && !self.streamed.is_empty() {
                    let whole: String = blocks.map(|block| text(&block["text"])).collect();
                    if let Some(rest) = whole.strip_prefix(&self.streamed).filter(|rest| !rest.is_empty()) {
                        self.streamed.push_str(rest);
                        self.say(&id, rest.into());
                    }
                    return;
                }
                for block in blocks {
                    self.say(&id, text(&block["text"]));
                }
            }
            "result" => {
                let outcome = ending(&said);
                if matches!(outcome, Ending::Completed) {
                    self.begin();
                }
                self.calls = super::Calls::default();
                self.is_in_turn = false;
                self.tell(Happening::Finished(outcome));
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
            self.message = text(&event["message"]["id"]);
            self.streamed.clear();
        } else if event["type"] == "content_block_start" {
            self.tool_use(&event["content_block"]);
        } else if event["delta"]["type"] == "text_delta" {
            let piece = text(&event["delta"]["text"]);
            self.streamed.push_str(&piece);
            self.say(&self.message.clone(), piece);
        }
    }

    fn tool_use(&mut self, block: &Value) {
        use crate::activity::{Status, Tool};
        if block["type"] != "tool_use" {
            return;
        }
        let tool = match block["name"].as_str() {
            Some("Bash" | "PowerShell") => Tool::Command,
            Some("Read") => Tool::Read,
            Some("Glob" | "Grep") => Tool::Search,
            Some("Write" | "Edit" | "MultiEdit" | "NotebookEdit") => Tool::Edit,
            Some("WebFetch" | "WebSearch") => Tool::Web,
            Some(name) if !name.is_empty() => Tool::Tool,
            _ => return,
        };
        if let Some(event) = self.calls.update(&block["id"], Some(tool), Status::Running) {
            self.begin();
            self.tell(event);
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
            "can_use_tool" => match (request["tool_name"].as_str(), &request["input"]) {
                (Some(tool), input @ Value::Object(_)) => {
                    self.open.insert(id.into(), input.clone());
                    let about = request["description"].as_str().map(String::from);
                    self.tell(Happening::Asks(Request { id: id.into(), tool: tool.into(), input: input.clone(), about }));
                }
                _ => self.respond(id, json!({"behavior": "deny", "message": "GucciBot couldn't read this request."})),
            },
            "hook_callback" if request["callback_id"] == ASK => {
                self.respond(id, json!({"hookSpecificOutput": {"hookEventName": "PreToolUse", "permissionDecision": "ask"}}))
            }
            "mcp_message" if request["server_name"] == SERVER && self.tools.is_some() => {
                let (tools, input) = (self.tools.clone(), self.program.input());
                let (id, message) = (id.to_string(), request["message"].clone());
                // On its own, since a tool may take long.
                tokio::spawn(async move {
                    if let (Some(tools), Some(input)) = (tools, input) {
                        let response = if message["id"].is_null() {
                            json!({"jsonrpc":"2.0","id":0,"result":{}})
                        } else {
                            super::serve(tools.as_ref(), message, described).await
                        };
                        _ = input.send(success(&id, json!({"mcp_response":response})));
                    }
                });
            }
            _ => self.program.send(json!({
                "type": "control_response",
                "response": {"subtype": "error", "request_id": id, "error": "GucciBot doesn't know this request."},
            })),
        }
    }

    fn order(&self, request: Value) {
        self.request(&Uuid::new_v4().to_string(), request);
    }

    fn request(&self, id: &str, request: Value) {
        self.program.send(json!({"type": "control_request", "request_id": id, "request": request}));
    }

    fn respond(&self, id: &str, response: Value) {
        self.program.send(success(id, response));
    }

    fn tell(&self, happening: Happening) {
        _ = self.happenings.send(happening);
    }
}

fn decision(input: Value, reply: Reply) -> Value {
    match reply {
        Reply::Allow => json!({"behavior": "allow", "updatedInput": input}),
        Reply::Deny(message) => json!({"behavior": "deny", "message": message}),
    }
}

fn described(Tool { mut spec, is_usual }: Tool) -> Value {
    if is_usual {
        spec["_meta"][ALWAYS] = true.into();
    }
    spec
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
    Error::new("This version of Claude Code answers in a way I don't understand. Try updating it, or GucciBot.")
}
