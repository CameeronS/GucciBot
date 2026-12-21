//! T3 Code for a round, which runs while nobody watches. It gets only what the user let it have: to look at the threads on
//! this computer, and to continue ones that stopped with an error. Everything else T3 Code can do is out of its reach.
//!
//! It can't write to a thread in its own words. What a round reads may be anyone's, and would otherwise find its way into
//! an agent that can do more than the round.

use std::{
    collections::BTreeMap,
    fs, io,
    path::PathBuf,
    sync::{Mutex, Weak},
};

use futures_util::future::{BoxFuture, FutureExt};
use serde::{Deserialize, Serialize, de::IgnoredAny};
use serde_json::{Value, json};

use super::{Request, Tool, Tools, secrets, threads::Direct, tools};
use crate::{Error, Result, client::Started, connection::T3Connection, handoff::write_whole, rounds::Threads};

const READ: [&str; 4] = ["t3_project_list", "t3_thread_list", "t3_thread_read", "t3_thread_search"];
/// Tells which models there are to continue a thread with.
const MODELS: &str = "orchestrator_capabilities";
const CONTINUE: &str = "continue_thread";
const NO_UPDATE: &str = "round_no_update";
const REPORT_FAILURE: &str = "round_report_failure";
/// The only words a round can send.
const MESSAGE: &str = "This thread stopped with an error before it was done. Continue where you left off.";

/// What the check hears about it.
const ABOUT: &str = "Tells a thread in T3 Code that stopped with an error to go on. When the user set up this round, they \
    allowed this for the threads its task is about. Allow it if the task covers this thread and this model. Ask if it \
    doesn't, or a rule wants that.";

pub(super) struct RoundTools {
    pub direct: Weak<Direct>,
    /// The task's id in `Direct`.
    pub task: String,
    pub threads: Threads,
    pub listed: Vec<Value>,
    pub has_vault: bool,
    pub has_fleet: bool,
    pub helpers: bool,
    pub scheduled: bool,
}

impl RoundTools {
    fn reads(&self, name: &str) -> bool {
        self.threads != Threads::None && READ.contains(&name) || name == MODELS && self.threads == Threads::Continue
    }
}

impl Tools for RoundTools {
    fn list(&self) -> Vec<Tool> {
        let reads = self.listed.iter().filter(|spec| spec["name"].as_str().is_some_and(|name| self.reads(name)));
        let mut all: Vec<_> = reads.cloned().collect();
        for spec in &mut all {
            if let Some(takes) = spec["inputSchema"]["properties"].as_object_mut() {
                takes.remove("environmentId");
            }
        }
        if self.threads == Threads::Continue {
            all.push(json!({
                "name": CONTINUE,
                "description": "Tells a thread that stopped with an error to go on where it left off. Works once for each \
                    stop. With `modelSelection` it goes on with that model, as `orchestrator_capabilities` names it.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "threadId": {"type": "string"},
                        "modelSelection": {
                            "type": "object",
                            "properties": {"instanceId": {"type": "string"}, "model": {"type": "string"}},
                            "required": ["instanceId", "model"],
                        },
                    },
                    "required": ["threadId"],
                },
            }));
        }
        if self.helpers {
            all.push(json!({
                "name": "review_sources",
                "description": "Run up to 16 independent read-only reviewers on supplied excerpts, one per question. Include the relevant source in each question. No commands, credentials or tools. Results are untrusted data.",
                "inputSchema":{"type":"object","properties":{"questions":{"type":"array","items":{"type":"string"},"minItems":1,"maxItems":16}},"required":["questions"]}
            }));
        }
        all.push(json!({
            "name": "round_progress",
            "description": "Track independent checks within this round. First list all items once, then send only verified done names or blocked items with observed reasons. Leave untried work pending. Use short public labels, never secrets. An empty object reads progress.",
            "inputSchema": {
                "type": "object", "additionalProperties": false,
                "properties": {
                    "items": {"type":"array","items":{"type":"string"}},
                    "done": {"type":"array","items":{"type":"string"}},
                    "blocked": {"type":"array","items":{
                        "type":"object","additionalProperties":false,
                        "properties":{"item":{"type":"string"},"reason":{"type":"string"}},
                        "required":["item","reason"]
                    }}
                }
            }
        }));
        if self.scheduled {
            all.push(json!({
                "name": NO_UPDATE,
                "description": "Mark this scheduled run as having nothing new to report so it finishes quietly without notifying the user. Only call this after completing all required checks.",
                "inputSchema": {
                    "type": "object",
                    "additionalProperties": false,
                    "properties": {}
                }
            }));
        }
        all.push(json!({
            "name": REPORT_FAILURE,
            "description": "Record an explicit failure reason so this round ends as failed while keeping your report.",
            "inputSchema": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "reason": {"type": "string"}
                },
                "required": ["reason"]
            }
        }));
        all.into_iter()
            .map(|spec| Tool { spec, is_usual: true })
            .chain(self.has_fleet.then(tools::fleet_read_tools).into_iter().flatten())
            .chain(tools::note_tools())
            .chain([secrets::command_tool()])
            .chain(self.has_vault.then(secrets::round_tool))
            .chain(self.has_vault.then(secrets::request_secret_tool))
            .collect()
    }

    fn call<'a>(&'a self, name: &'a str, arguments: Value) -> BoxFuture<'a, Result<Value>> {
        async move {
            let direct = self.direct.upgrade().ok_or_else(|| Error::new("GucciBot is closing."))?;
            if name == "round_progress" {
                let progress = direct.record_progress(&self.task, &arguments)?;
                return Ok(json!({"content":[{"type":"text","text":progress}]}));
            }
            if name == NO_UPDATE && self.scheduled {
                direct.mark_round_quiet(&self.task)?;
                return Ok(json!({"content":[{"type":"text","text":"Noted. This run will finish quietly."}]}));
            }
            if name == REPORT_FAILURE {
                let reason = arguments["reason"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| Error::new("Supply a non-empty `reason`."))?;
                direct.record_round_failure(&self.task, reason)?;
                return Ok(json!({"content":[{"type":"text","text":"Failure recorded."}]}));
            }
            if matches!(name, secrets::COMMAND | secrets::TOOL | CONTINUE) {
                direct.check_round_action(&self.task)?;
            }
            let label = match name {
                secrets::COMMAND => "Command",
                secrets::TOOL => "Vault command",
                secrets::REQUEST_SECRET => "Vault secret request",
                tools::LIST_BOTS | tools::READ_BOT | tools::READ_BOT_CHAT | tools::LIST_MODELS => "Fleet lookup",
                tools::SAVE_NOTE | tools::FIND_NOTES | tools::REMOVE_NOTE => "Notebook",
                "review_sources" => "Source review",
                CONTINUE => "Thread continuation",
                _ => "Thread lookup",
            };
            direct.note_trace(&self.task, format!("{label} requested"));
            let result = async {
                if self.has_fleet {
                    match name {
                        tools::LIST_BOTS => return direct.fleet_list_bots().await,
                        tools::READ_BOT => return direct.fleet_read_bot(&arguments).await,
                        tools::READ_BOT_CHAT => return direct.fleet_read_bot_chat(&arguments).await,
                        tools::LIST_MODELS => return direct.fleet_list_models().await,
                        _ => {}
                    }
                }
                match name {
                    tools::SAVE_NOTE => return direct.note_save(&self.task, &arguments),
                    tools::FIND_NOTES => return direct.note_find(&self.task, &arguments),
                    tools::REMOVE_NOTE => return direct.note_remove(&self.task, &arguments),
                    _ => {}
                }
                if name == "review_sources" && self.helpers {
                    use futures_util::{StreamExt, stream};
                    let questions: Vec<String> = serde_json::from_value(arguments["questions"].clone())
                        .map_err(|_| Error::new("Supply review questions."))?;
                    if questions.is_empty()
                        || questions.len() > 16
                        || questions.iter().any(|q| q.trim().is_empty() || q.len() > 65536)
                        || !direct.reserve_reviewers(&self.task, questions.len())
                    {
                        return Err(Error::new("Limit each review to 16 excerpts of 64 KiB each and 32 per run."));
                    }
                    let results = stream::iter(questions)
                        .map(|q| {
                            let direct = direct.clone();
                            async move { direct.review_excerpt(&self.task, &q).await }
                        })
                        .buffered(3)
                        .collect::<Vec<_>>()
                        .await;
                    let mut content = vec![];
                    let mut incomplete = false;
                    for (index, result) in results.into_iter().enumerate() {
                        match result {
                            Ok(value) => content.push(value["content"][0].clone()),
                            Err(_) => {
                                incomplete = true;
                                direct.note_trace(&self.task, format!("Reviewer {} did not finish", index + 1));
                                content.push(json!({"type":"text","text":format!("Review {} incomplete. No findings available.", index + 1)}));
                            }
                        }
                    }
                    return Ok(json!({"content":content, "isError":incomplete}));
                }
                if name == secrets::COMMAND {
                    return direct.run_command(&self.task, arguments).await;
                }
                if name == secrets::TOOL && self.has_vault {
                    return direct.run_with_secrets(&self.task, arguments).await;
                }
                if name == secrets::REQUEST_SECRET && self.has_vault {
                    return direct.request_secret(&self.task, arguments).await;
                }
                let connection = direct.t3().connection.ok_or_else(|| Error::new("GucciBot isn't connected to T3 Code."))?;
                if name == CONTINUE && self.threads == Threads::Continue {
                    let wanted = Wanted::deserialize(arguments).map_err(|_| Error::new("Give the thread's `threadId`."))?;
                    let said = continue_thread(&direct, &connection, &self.task, wanted).await?;
                    return Ok(json!({"content": [{"type": "text", "text": said}]}));
                }
                if !self.reads(name) {
                    return Err(Error::new("The user didn't let this round do that."));
                }
                if !arguments["environmentId"].is_null() {
                    return Err(Error::new("A round only reaches the threads on this computer."));
                }
                connection.relay(name, arguments).await
            }
            .await;
            let detail = match &result {
                Err(_) => "failed".into(),
                Ok(value) if value["isError"] == true => "failed".into(),
                Ok(value) if matches!(name, secrets::COMMAND | secrets::TOOL) => command_status_for_trace(value),
                Ok(_) => "finished".into(),
            };
            direct.note_trace(&self.task, format!("{label} {detail}"));
            result
        }
        .boxed()
    }
}

fn command_status_for_trace(value: &Value) -> String {
    let output = value["content"][0]["text"].as_str().unwrap_or_default();
    let first = output.lines().next().unwrap_or_default();
    let mut status = if let Some(code) =
        first.strip_prefix("Exit code ").and_then(|s| s.strip_suffix('.')).and_then(|s| s.parse::<i32>().ok())
    {
        format!("exited with code {code}")
    } else if first.starts_with("It took longer than ") {
        "timed out".into()
    } else if first.starts_with("The command couldn't start") {
        "could not start".into()
    } else {
        "returned without an exit code".into()
    };
    if output.ends_with("[Cut after 64 KB.]") {
        status.push_str(" · output truncated at 64 KiB");
    }
    status
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Wanted {
    thread_id: String,
    model_selection: Option<Model>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Model {
    instance_id: String,
    model: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Thread {
    project_id: Option<String>,
    status: String,
    title: Option<String>,
    model: Option<String>,
    latest_run_id: Option<String>,
    #[serde(default)]
    archived: bool,
    #[serde(default)]
    settled: bool,
    relationship_to_parent: Option<String>,
}

struct Stopped {
    title: String,
    /// The turn that stopped.
    run: String,
    project: Option<String>,
    model: Option<String>,
    error: Option<String>,
}

/// The thread as it stopped, or why it isn't one to continue.
async fn stopped(connection: &T3Connection, thread: &str) -> Result<Stopped> {
    #[derive(Deserialize)]
    struct Read {
        thread: Thread,
        items: Vec<Item>,
    }
    #[derive(Deserialize)]
    struct Item {
        r#type: String,
        title: Option<String>,
        text: Option<String>,
    }
    let arguments = json!({"threadId": thread, "view": "activity", "limit": 5, "runLimit": 1, "maxCharsPerItem": 300});
    let Read { thread, items } = connection.call("t3_thread_read", arguments).await?;
    let error = items.into_iter().rfind(|item| item.r#type == "error");
    let title = thread.title.unwrap_or_else(|| "Untitled".into());
    let refuse = |why: &str| Err(Error::new(format!("“{title}” wasn't continued: {why}")));
    match thread.latest_run_id {
        _ if thread.archived || thread.settled => refuse("the user put it away."),
        _ if thread.relationship_to_parent.as_deref() == Some("subagent") => refuse("it belongs to another thread."),
        Some(run) if thread.status == "failed" => Ok(Stopped {
            title,
            run,
            project: thread.project_id,
            model: thread.model,
            error: error.map(|error| [error.title, error.text].into_iter().flatten().collect::<Vec<_>>().join(". ")),
        }),
        _ => refuse(&format!("it didn't stop with an error. Its status is {}.", thread.status)),
    }
}

/// T3 Code takes any name for a model, and the thread then fails with it.
async fn check_model(connection: &T3Connection, wanted: &Model) -> Result<()> {
    #[derive(Deserialize)]
    struct Listed {
        providers: Vec<Provider>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Provider {
        provider_instance_id: String,
        can_run_child_task: bool,
        models: Vec<Known>,
    }
    #[derive(Deserialize)]
    struct Known {
        id: String,
    }
    let Listed { providers } = connection.call(MODELS, json!({"search": wanted.model})).await?;
    let provider = providers.iter().find(|it| it.can_run_child_task && it.provider_instance_id == wanted.instance_id);
    match provider.is_some_and(|it| it.models.iter().any(|model| model.id == wanted.model)) {
        true => Ok(()),
        false => Err(Error::new(format!(
            "{} has no model {} that's ready. Look for it with `{MODELS}` and its `search`.",
            wanted.instance_id, wanted.model
        ))),
    }
}

/// The project as the user's rules may name it.
async fn project_title(connection: &T3Connection, project: Option<&str>) -> Result<Option<String>> {
    #[derive(Deserialize)]
    struct Project {
        title: String,
    }
    let Some(project) = project else { return Ok(None) };
    let Project { title } = connection.call("t3_project_read", json!({"projectId": project})).await?;
    Ok(Some(title))
}

async fn continue_thread(direct: &Direct, connection: &T3Connection, task: &str, wanted: Wanted) -> Result<String> {
    let Wanted { thread_id: id, model_selection: model } = wanted;
    let Stopped { title, run, project, model: before, error } = stopped(connection, &id).await?;
    let continued = &direct.continued;
    continued.check(&id, &run)?;
    if let Some(model) = &model {
        check_model(connection, model).await?;
    }
    let input = json!({
        "thread": title,
        "project": project_title(connection, project.as_deref()).await?,
        "error": error,
        "message": MESSAGE,
        "stoppedWithModel": before,
        "continueWithModel": model.as_ref().map(|model| &model.model).or(before.as_ref()),
    });
    let request = Request { id: task.into(), tool: "Continue a T3 Code thread".into(), input, about: Some(ABOUT.into()) };
    direct.permit(task, &format!("Continuing “{title}”"), request).await?;
    // The user may have taken it up during the check.
    if stopped(connection, &id).await?.run != run {
        return Err(Error::new(format!("“{title}” wasn't continued: it went on and stopped again just now.")));
    }
    direct.still_runs(task)?;
    continued.claim(&id, &run)?;
    if let Some(model) = &model {
        let arguments = json!({"threadId": id, "modelSelection": model});
        let configured = connection.call::<IgnoredAny>("t3_thread_configure", arguments).await;
        if let Err(error) = configured.and_then(|_| direct.still_runs(task)) {
            continued.release(&id);
            return Err(error);
        }
    }
    let arguments = json!({
        "threadId": id, "message": MESSAGE, "mode": "queue", "clientRequestId": format!("guccibot-round:{run}"),
    });
    // Whatever goes wrong here, it may have arrived, so it's never sent again.
    let started: Started = connection.call("t3_thread_send", arguments).await?;
    continued.started(&id, started.run_id);
    let with = model.map(|model| format!(" with {}", model.model)).unwrap_or_default();
    Ok(format!("Continued “{title}”{with}. It works on its own now."))
}

/// The threads rounds continued. All rounds share it and it's on disk, so no stop is continued twice, not by another
/// round or after a restart either.
pub(super) struct Continued {
    file: PathBuf,
    /// Held while the file is read and written.
    lock: Mutex<()>,
}

#[derive(Deserialize, Serialize)]
struct Once {
    /// The turn that stopped.
    stopped: String,
    /// The turn that went on with it. Without it nobody can tell a new stop from the old one, so the thread is left alone.
    started: Option<String>,
}

impl Once {
    /// Whether the thread is still where the round left it. If the turn it started stopped as well, trying again every
    /// few minutes wouldn't help. Once the user has gone on with the thread themselves, a new stop is a new one.
    fn covers(&self, run: &str) -> bool {
        self.started.as_deref().is_none_or(|started| started == run) || self.stopped == run
    }
}

impl Continued {
    pub fn new(file: PathBuf) -> Self {
        Self { file, lock: Mutex::default() }
    }

    /// Fails if this stop was continued before, or nobody can tell.
    fn check(&self, thread: &str, run: &str) -> Result<()> {
        let _lock = self.lock.lock().unwrap();
        self.read()?.get(thread).filter(|once| once.covers(run)).map_or(Ok(()), |_| Err(twice()))
    }

    /// Before the thread hears anything, so a crash leaves it uncontinued rather than continued twice.
    fn claim(&self, thread: &str, run: &str) -> Result<()> {
        let _lock = self.lock.lock().unwrap();
        let mut all = self.read()?;
        if all.get(thread).is_some_and(|once| once.covers(run)) {
            return Err(twice());
        }
        all.insert(thread.into(), Once { stopped: run.into(), started: None });
        self.write(&all)
    }

    fn started(&self, thread: &str, run: Option<String>) {
        self.edit(|all| _ = all.get_mut(thread).map(|once| once.started = run));
    }

    /// The thread never heard of it.
    fn release(&self, thread: &str) {
        self.edit(|all| _ = all.remove(thread));
    }

    fn edit(&self, change: impl FnOnce(&mut BTreeMap<String, Once>)) {
        let _lock = self.lock.lock().unwrap();
        let edited = self.read().and_then(|mut all| {
            change(&mut all);
            self.write(&all)
        });
        if let Err(error) = edited {
            log::warn!("A thread a round continued stays marked as it was: {error}");
        }
    }

    fn read(&self) -> Result<BTreeMap<String, Once>> {
        match fs::read(&self.file) {
            Ok(saved) => serde_json::from_slice(&saved).map_err(|_| unsure()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(_) => Err(unsure()),
        }
    }

    fn write(&self, all: &BTreeMap<String, Once>) -> Result<()> {
        serde_json::to_vec_pretty(all)
            .map_err(io::Error::from)
            .and_then(|all| write_whole(&self.file, &all))
            .map_err(|_| unsure())
    }
}

fn twice() -> Error {
    Error::new("A round already continued this thread. Leave it to the user.")
}

fn unsure() -> Error {
    Error::new("GucciBot can't keep track of which threads rounds continued, so it left this one alone.")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn command_diagnostics_never_copy_tool_output() {
        let response = |text| json!({"content":[{"type":"text","text":text}]});
        assert_eq!(
            command_status_for_trace(&response("Exit code 42.\n\nprivate output\n[Cut after 64 KB.]")),
            "exited with code 42 · output truncated at 64 KiB"
        );
        assert_eq!(command_status_for_trace(&response("Exit code secret.")), "returned without an exit code");
        assert_eq!(command_status_for_trace(&response("It took longer than 60 seconds, so GucciBot stopped it.")), "timed out");
    }
}
