use std::sync::Weak;

use futures_util::future::{BoxFuture, FutureExt};
use serde_json::{Value, json};

use super::{Tool, Tools, secrets, threads::Direct};
use crate::{Error, Result};

const OUT_OF_REACH: &str = "GucciBot can't reach T3 Code right now, so you can't see or start threads. Tell the user to open \
    T3 Code and, if Settings doesn't say Connected, to press Connect there.";

/// What a bot's instructions have it do: list projects, and start, read, rename and check on threads.
const USUAL: [&str; 6] =
    ["t3_project_list", "t3_thread_launch", "t3_thread_list", "t3_thread_read", "t3_thread_update", "t3_pending_request"];
/// Stands in for all the others when T3 Code couldn't say what they are.
const ANY: &str = "t3_code";

pub(super) const USE_SKILL: &str = "use_skill";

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
}

impl Tools for T3Tools {
    fn list(&self) -> Vec<Tool> {
        let mut tools = self.t3_code();
        tools.push(secrets::command_tool());
        if self.has_skills {
            tools.push(skill_tool());
        }
        if self.has_vault {
            tools.push(secrets::tool());
            tools.push(secrets::request_secret_tool());
        }
        tools
    }

    fn call<'a>(&'a self, name: &'a str, arguments: Value) -> BoxFuture<'a, Result<Value>> {
        async move {
            let direct = || self.direct.upgrade().ok_or_else(|| Error::new("GucciBot is quitting."));
            if name == secrets::COMMAND {
                return direct()?.run_command(&self.thread, arguments).await;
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
            let connection = self.direct.upgrade().and_then(|direct| direct.t3().connection);
            let connection = connection.ok_or_else(|| Error::new(OUT_OF_REACH))?;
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
