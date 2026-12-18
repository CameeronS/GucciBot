use std::{collections::BTreeMap, path::Path, sync::Weak};

use futures_util::future::{BoxFuture, FutureExt};
use serde_json::{Value, json};

use super::{Ask, Reply, Tools, threads::Direct};
use crate::{
    Error, Result,
    brain_model::BrainModel,
    orders::ThreadRef,
    provider::{NewThread, Provider},
};

const APPROVAL: &str = "Only the user can approve this, in T3Bot's window. Tell them it's waiting there.";

/// What a bot can do with direct threads. They have the names of T3 Code's tools, so a bot needs the same
/// instructions on both routes. None of them approves anything: only the user can.
pub struct BotTools {
    direct: Weak<Direct>,
    /// The bot's own conversation, whose model new threads get unless the bot names one.
    bot: String,
}

impl BotTools {
    pub fn new(direct: Weak<Direct>, bot: String) -> Self {
        Self { direct, bot }
    }

    async fn run(&self, name: &str, arguments: &Value) -> Result<Value> {
        let direct = self.direct.upgrade().ok_or_else(|| Error::new("T3Bot is closing."))?;
        let thread = || work(&direct, &text(arguments, "threadId")?);
        Ok(match name {
            "t3_project_list" => json!({"projects": direct.projects().iter().map(|project| json!({
                "id": project.id, "title": project.title, "workspaceRoot": project.workspace_root,
            })).collect::<Vec<_>>()}),
            "t3_thread_list" => {
                let mut threads = direct.threads();
                if let Some(project) = arguments["projectId"].as_str() {
                    threads.retain(|thread| thread.project_id == project);
                }
                json!({"threads": threads.iter().map(|thread| json!({
                    "threadId": thread.thread_id, "projectId": thread.project_id, "title": thread.title,
                    "status": thread.status, "waitingForInput": thread.waiting_for_input, "updatedAt": thread.updated_at,
                })).collect::<Vec<_>>()})
            }
            "t3_thread_launch" => {
                let wanted = text(arguments, "projectId")?;
                let projects = direct.projects();
                let project = projects.iter().find(|project| project.id == wanted || project.title.eq_ignore_ascii_case(&wanted));
                let Some(project) = project else {
                    if projects.is_empty() {
                        return Err(Error::new("The user hasn't added any projects yet. They can in T3Bot's settings."));
                    }
                    let known: Vec<_> = projects.iter().map(|project| format!("{} [{}]", project.title, project.id)).collect();
                    return Err(Error::new(format!(
                        "There's no project {wanted}. These are the projects: {}.",
                        known.join(", ")
                    )));
                };
                let model = match arguments["model"].as_str() {
                    Some(name) => model(&direct, name).await?,
                    None => {
                        let model = direct.model(&self.bot).ok_or_else(|| Error::new("Your own conversation is gone."))?;
                        // Bots think fast, but work wants the agent's usual effort.
                        BrainModel { fast_option: None, ..model }
                    }
                };
                let (title, message) = (text(arguments, "title")?, text(arguments, "message")?);
                let new = NewThread { folder: Path::new(&project.id), title: &title, model: &model, message: &message };
                let started = direct.launch(new).await?;
                json!({"threadId": started.thread_id, "runId": started.run_id})
            }
            "t3_thread_read" => {
                let thread = thread()?;
                let limit = arguments["limit"].as_u64().unwrap_or(20) as usize;
                let snapshot = direct.show(&thread, limit).await?;
                let now = snapshot.thread;
                json!({
                    "threadId": thread.id, "title": now.title, "status": now.status, "latestRunId": now.latest_run_id,
                    "pendingRequests": now.pending_request_count,
                    "backgroundTasks": now.pending_background_tasks.map_or(0, |tasks| tasks.len()),
                    "messages": snapshot.messages.iter().map(|message| json!({
                        "role": message.role, "runId": message.run_id, "text": message.text,
                    })).collect::<Vec<_>>(),
                })
            }
            "t3_thread_update" => {
                let (thread, title) = (thread()?, text(arguments, "title")?);
                direct.rename(&thread.id, &title)?;
                json!({"threadId": thread.id, "title": title})
            }
            "t3_thread_interrupt" => {
                let thread = thread()?;
                direct.interrupt(&thread.id).await?;
                json!({"threadId": thread.id, "status": "interrupted"})
            }
            "t3_pending_request" => {
                let waiting = direct.waiting().into_iter().filter(|waiting| direct.is_work(&waiting.thread));
                match arguments["action"].as_str() {
                    Some("list") => {
                        let only = arguments["threadId"].as_str();
                        let waiting = waiting.filter(|waiting| only.is_none_or(|only| waiting.thread == only));
                        json!({"requests": waiting.map(|waiting| {
                            let mut listed = json!({"threadId": waiting.thread, "title": waiting.title, "requestId": waiting.request.id});
                            match waiting.request.ask {
                                Ask::Questions(_) => listed["kind"] = "questions".into(),
                                Ask::Approval { .. } => (listed["kind"], listed["note"]) = ("approval".into(), APPROVAL.into()),
                            }
                            listed
                        }).collect::<Vec<_>>()})
                    }
                    Some(action @ ("read" | "respond")) => {
                        let (thread, request) = (thread()?, text(arguments, "requestId")?);
                        let mut waiting = waiting.filter(|waiting| waiting.thread == thread.id);
                        let found = waiting.find(|waiting| waiting.request.id == request);
                        let found = found.ok_or_else(|| Error::new("That request is no longer open."))?;
                        match (action, found.request.ask) {
                            ("read", Ask::Questions(asked)) => json!({"requestId": request, "kind": "questions",
                                "questions": asked.iter().map(|asked| json!({
                                    "id": asked.id, "question": asked.question, "multiSelect": asked.multi_select,
                                    "options": asked.options.iter().map(|choice| &choice.label).collect::<Vec<_>>(),
                                })).collect::<Vec<_>>()}),
                            ("read", Ask::Approval { tool, input, about }) => json!({"requestId": request, "kind": "approval",
                                "tool": tool, "input": input, "about": about, "note": APPROVAL}),
                            (_, Ask::Questions(_)) => {
                                direct.respond(&thread.id, &request, Reply::Answers(answers(&arguments["answers"])?))?;
                                json!({"requestId": request, "answered": true})
                            }
                            (_, Ask::Approval { .. }) => return Err(Error::new(APPROVAL)),
                        }
                    }
                    _ => return Err(Error::new("Give action list, read or respond.")),
                }
            }
            _ => return Err(Error::new(format!("There's no tool called {name}."))),
        })
    }
}

impl Tools for BotTools {
    fn list(&self) -> Vec<Value> {
        let thread = json!({"type": "string", "description": "The thread's id."});
        vec![
            tool("t3_project_list", "Lists the projects threads can work in.", json!({}), &[]),
            tool(
                "t3_thread_list",
                "Lists the threads in the user's projects, the latest first.",
                json!({"projectId": {"type": "string", "description": "Only the threads in this project."}}),
                &[],
            ),
            tool(
                "t3_thread_launch",
                "Starts a thread that works in a project, with its first message.",
                json!({
                    "projectId": {"type": "string", "description": "The project's id, from t3_project_list."},
                    "title": {"type": "string"},
                    "message": {"type": "string", "description": "What the thread should do."},
                    "model": {"type": "string", "description": "A model's name. Leave out for your own."},
                }),
                &["projectId", "title", "message"],
            ),
            tool(
                "t3_thread_read",
                "Reads how a thread is doing and its latest messages, oldest first.",
                json!({"threadId": thread, "limit": {"type": "integer", "description": "How many messages. 20 if left out."}}),
                &["threadId"],
            ),
            tool(
                "t3_thread_update",
                "Renames a thread.",
                json!({"threadId": thread, "title": {"type": "string"}}),
                &["threadId", "title"],
            ),
            tool("t3_thread_interrupt", "Stops what a thread is doing.", json!({"threadId": thread}), &["threadId"]),
            tool(
                "t3_pending_request",
                "Lists and reads what threads ask the user, and passes on the user's answers to questions. \
                 Only the user can approve things.",
                json!({
                    "action": {"type": "string", "enum": ["list", "read", "respond"]},
                    "threadId": thread,
                    "requestId": {"type": "string"},
                    "answers": {
                        "type": "object",
                        "description": "For respond: each question's id with the chosen option or the user's own words.",
                        "additionalProperties": {"anyOf": [{"type": "string"}, {"type": "array", "items": {"type": "string"}}]},
                    },
                }),
                &["action"],
            ),
        ]
    }

    fn call<'a>(&'a self, name: &'a str, arguments: Value) -> BoxFuture<'a, Result<String>> {
        async move { self.run(name, &arguments).await.map(|answer| answer.to_string()) }.boxed()
    }
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": {"type": "object", "properties": properties, "required": required},
    })
}

fn text(arguments: &Value, key: &str) -> Result<String> {
    let found = arguments[key].as_str().filter(|text| !text.trim().is_empty());
    found.map(String::from).ok_or_else(|| Error::new(format!("Give {key}.")))
}

/// One of the user's threads. A bot's own conversation isn't one.
fn work(direct: &Direct, thread: &str) -> Result<ThreadRef> {
    if !direct.is_work(thread) {
        return Err(Error::MissingThread(format!("There's no thread {thread}. t3_thread_list lists them.")));
    }
    Ok(ThreadRef { id: thread.into(), environment: None })
}

async fn model(direct: &Direct, name: &str) -> Result<BrainModel> {
    let models = direct.agent().check().await?.models;
    let fits = |model: &&BrainModel| [&model.slug, &model.name, &model.id()].iter().any(|it| it.eq_ignore_ascii_case(name));
    if let Some(found) = models.iter().find(fits) {
        return Ok(found.clone());
    }
    let known: Vec<_> = models.iter().map(|model| model.name.as_str()).collect();
    Err(Error::new(format!("There's no model {name}. These are the models: {}.", known.join(", "))))
}

fn answers(given: &Value) -> Result<BTreeMap<String, Vec<String>>> {
    let wrong = || Error::new("Give answers as an object that maps each question id to the answer.");
    let given = given.as_object().ok_or_else(wrong)?;
    let one = |answer: &Value| answer.as_str().map(String::from).ok_or_else(wrong);
    given
        .iter()
        .map(|(id, answer)| match answer {
            Value::Array(all) => Ok((id.clone(), all.iter().map(one).collect::<Result<_>>()?)),
            answer => Ok((id.clone(), vec![one(answer)?])),
        })
        .collect()
}
