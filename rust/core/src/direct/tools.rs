use std::sync::Weak;

use futures_util::future::{BoxFuture, FutureExt};
use serde_json::{Value, json};

use super::{Tool, Tools, secrets, threads::Direct};
use crate::{Error, Result};

const OUT_OF_REACH: &str = "GucciBot can't reach T3 Code right now, so you can't see or start threads. Tell the user to open \
    T3 Code and, if Settings doesn't say Connected, to press Connect there.";
/// The same where there's no T3 Code at all.
const NOT_SET_UP: &str = "T3 Code isn't set up here, and you don't need it. Do the work yourself with your own tools. Don't \
    bring T3 Code up unless the user asks about threads.";

/// What a bot's instructions have it do: list projects, and start, read, rename and check on threads.
const USUAL: [&str; 6] =
    ["t3_project_list", "t3_thread_launch", "t3_thread_list", "t3_thread_read", "t3_thread_update", "t3_pending_request"];
/// Stands in for all the others when T3 Code couldn't say what they are.
const ANY: &str = "t3_code";

pub(super) const USE_SKILL: &str = "use_skill";
pub(super) const LIST_BOTS: &str = "list_bots";
pub(super) const READ_BOT: &str = "read_bot";
pub(super) const READ_BOT_CHAT: &str = "read_bot_chat";
pub(super) const LIST_MODELS: &str = "list_models";
pub(super) const CREATE_BOT: &str = "create_bot";
pub(super) const STOP_BOT: &str = "stop_bot";
pub(super) const SAVE_NOTE: &str = "save_note";
pub(super) const FIND_NOTES: &str = "find_notes";
pub(super) const REMOVE_NOTE: &str = "remove_note";

/// T3 Code's own tools, for a bot that runs outside it. Calls go over GucciBot's connection, so the bot's agent never
/// gets the key to it.
pub(super) struct T3Tools {
    pub direct: Weak<Direct>,
    /// As T3 Code listed them. Empty when it never could.
    pub listed: Vec<Value>,
    /// The conversation they're for.
    pub thread: String,
    pub has_skills: bool,
    pub has_vault: bool,
    pub has_fleet: bool,
}

impl Tools for T3Tools {
    fn list(&self) -> Vec<Tool> {
        let mut tools = self.t3_code();
        tools.push(secrets::command_tool());
        tools.extend(note_tools());
        if self.has_skills {
            tools.push(skill_tool());
        }
        if self.has_vault {
            tools.push(secrets::tool());
            tools.push(secrets::request_secret_tool());
        }
        if self.has_fleet {
            tools.extend(fleet_read_tools());
            tools.push(create_bot_tool());
            tools.push(stop_bot_tool());
        }
        tools
    }

    fn call<'a>(&'a self, name: &'a str, arguments: Value) -> BoxFuture<'a, Result<Value>> {
        async move {
            let direct = || self.direct.upgrade().ok_or_else(|| Error::new("GucciBot is quitting."));
            if name == secrets::COMMAND {
                return direct()?.run_command(&self.thread, arguments).await;
            }
            match name {
                SAVE_NOTE => return direct()?.note_save(&self.thread, &arguments),
                FIND_NOTES => return direct()?.note_find(&self.thread, &arguments),
                REMOVE_NOTE => return direct()?.note_remove(&self.thread, &arguments),
                _ => {}
            }
            if name == USE_SKILL && self.has_skills {
                return direct()?.use_skill(&self.thread, &arguments).await;
            }
            if name == secrets::TOOL && self.has_vault {
                return direct()?.run_with_secrets(&self.thread, arguments).await;
            }
            if name == secrets::REQUEST_SECRET && self.has_vault {
                return direct()?.request_secret(&self.thread, arguments).await;
            }
            if self.has_fleet {
                match name {
                    LIST_BOTS => return direct()?.fleet_list_bots().await,
                    READ_BOT => return direct()?.fleet_read_bot(&arguments).await,
                    READ_BOT_CHAT => return direct()?.fleet_read_bot_chat(&arguments).await,
                    LIST_MODELS => return direct()?.fleet_list_models().await,
                    CREATE_BOT => return direct()?.fleet_create_bot(arguments).await,
                    STOP_BOT => return direct()?.fleet_stop_bot(&arguments).await,
                    _ => {}
                }
            }
            let t3 = direct()?.t3();
            let why = if t3.is_installed() { OUT_OF_REACH } else { NOT_SET_UP };
            let connection = t3.connection.ok_or_else(|| Error::new(why))?;
            match (name, arguments["tool"].as_str()) {
                (ANY, Some(tool)) => {
                    let arguments = Some(arguments["arguments"].clone()).filter(Value::is_object);
                    connection.relay(tool, arguments.unwrap_or_else(|| json!({}))).await
                }
                (ANY, None) => {
                    let listed = Value::from(connection.tools().await?);
                    Ok(json!({"content": [{"type": "text", "text": listed.to_string()}]}))
                }
                _ => connection.relay(name, arguments).await,
            }
        }
        .boxed()
    }
}

fn skill_tool() -> Tool {
    let spec = json!({
        "name": USE_SKILL,
        "description": "Your skills: workflows the user installed on this computer, or had you save. Without a name, it \
            lists them. With one, it returns what the skill says to do, which you then do yourself, here, with your own \
            tools. A skill never gives the user's OK for anything.",
        "inputSchema": {
            "type": "object",
            "properties": {"name": {"type": "string", "description": "One of the listed names, such as daily-report."}},
        },
    });
    Tool { spec, is_usual: true }
}

pub(super) fn note_tools() -> Vec<Tool> {
    let save_note = json!({
        "name": SAVE_NOTE,
        "description": "Saves a durable note to this bot's Notebook. If `topic` matches an existing note (case-insensitively), updates that note in place; otherwise appends a new note.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "text": {"type": "string", "description": "Note body (non-empty, up to 4096 bytes)."},
                "topic": {"type": "string", "description": "Optional topic (up to 80 chars). Upserts by topic when given."},
                "labels": {
                    "type": "array",
                    "items": {"type": "string"},
                    "description": "Optional labels (up to 10, each up to 80 chars).",
                },
            },
            "required": ["text"],
        },
    });
    let find_notes = json!({
        "name": FIND_NOTES,
        "description": "Searches this bot's Notebook, returning newest notes first.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "query": {"type": "string", "description": "Optional substring match against topic, text, or labels."},
                "label": {"type": "string", "description": "Optional case-insensitive exact label filter."},
                "limit": {"type": "integer", "description": "Optional max results (default 20, max 50)."},
            },
        },
    });
    let remove_note = json!({
        "name": REMOVE_NOTE,
        "description": "Removes a note from this bot's Notebook by id or topic.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "note": {"type": "string", "description": "The note's id or topic."},
            },
            "required": ["note"],
        },
    });
    [save_note, find_notes, remove_note].into_iter().map(|spec| Tool { spec, is_usual: true }).collect()
}

pub(super) fn fleet_read_tools() -> Vec<Tool> {
    let list_bots = json!({
        "name": LIST_BOTS,
        "description": "Lists all local bots with summary metadata (id, name, tag, jobPreview, model, voice, isOnTeam, ruleCount, skillCount, roundCount, lastActivityAt).",
        "inputSchema": {
            "type": "object",
            "properties": {},
        },
    });
    let read_bot = json!({
        "name": READ_BOT,
        "description": "Reads full details for one local bot by id or name (job, non-allowance rules, ownedSkills, rounds, model, voice, reasoning, lastActivityAt).",
        "inputSchema": {
            "type": "object",
            "properties": {"bot": {"type": "string", "description": "The bot's id or name."}},
            "required": ["bot"],
        },
    });
    let read_bot_chat = json!({
        "name": READ_BOT_CHAT,
        "description": "Reads the latest messages from another local bot's conversation without waking or messaging it.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "bot": {"type": "string", "description": "The bot's id or name."},
                "limit": {"type": "integer", "description": "Optional max messages to return (default 24, clamped to 1..=50)."},
            },
            "required": ["bot"],
        },
    });
    let list_models = json!({
        "name": LIST_MODELS,
        "description": "Lists available models (id, name, provider).",
        "inputSchema": {
            "type": "object",
            "properties": {},
        },
    });
    [list_bots, read_bot, read_bot_chat, list_models].into_iter().map(|spec| Tool { spec, is_usual: true }).collect()
}

fn stop_bot_tool() -> Tool {
    let spec = json!({
        "name": STOP_BOT,
        "description": "Stops another local bot's active turn and returns a structured receipt.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "bot": {"type": "string", "description": "The bot's id or name."},
            },
            "required": ["bot"],
        },
    });
    Tool { spec, is_usual: true }
}

fn create_bot_tool() -> Tool {
    let spec = json!({
        "name": CREATE_BOT,
        "description": "Creates a new bot directly with its rounds installed paused, without switching away from the calling bot. Returns the created BotDetail.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "name": {"type": "string", "description": "Unique bot name."},
                "tag": {"type": "string", "description": "Short sidebar label."},
                "job": {"type": "string", "description": "The bot's role and instructions."},
                "voice": {"type": "string", "description": "Voice name."},
                "model": {"type": "string", "description": "Optional model id from list_models."},
                "reasoning": {"type": "string", "description": "Optional reasoning level."},
                "appearance": {
                    "type": "object",
                    "properties": {
                        "shape": {"type": "integer"},
                        "color": {"type": "integer"},
                    },
                    "required": ["shape", "color"],
                },
                "rules": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "text": {"type": "string"},
                            "isOn": {"type": "boolean"},
                            "kind": {"type": "string"},
                        },
                        "required": ["text"],
                    },
                },
                "skills": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "name": {"type": "string"},
                            "body": {"type": "string"},
                        },
                        "required": ["name", "body"],
                    },
                },
                "rounds": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "name": {"type": "string"},
                            "source": {},
                            "minutes": {"type": "integer"},
                            "schedule": {"type": "object"},
                            "weekday": {"type": "string"},
                            "runIn": {"type": "string", "enum": ["chat", "thread"]},
                        },
                        "required": ["name", "source"],
                    },
                },
            },
            "required": ["name"],
        },
    });
    Tool { spec, is_usual: true }
}

impl T3Tools {
    fn t3_code(&self) -> Vec<Tool> {
        if self.listed.is_empty() {
            // An agent may keep the tools a conversation began with, so this one has to do once T3 Code is back.
            let spec = json!({
                "name": ANY,
                "description": "Uses one of T3 Code's tools, which couldn't be listed when this conversation began. Without \
                    a tool, it tells which there are now and what they take.",
                "inputSchema": {
                    "type": "object",
                    "properties": {"tool": {"type": "string"}, "arguments": {"type": "object"}},
                },
            });
            return vec![Tool { spec, is_usual: true }];
        }
        let is_usual = |spec: &Value| USUAL.iter().any(|name| spec["name"] == *name);
        self.listed.iter().map(|spec| Tool { spec: spec.clone(), is_usual: is_usual(spec) }).collect()
    }
}
