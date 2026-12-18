use std::sync::Weak;

use futures_util::future::{BoxFuture, FutureExt};
use serde_json::{Value, json};

use super::{Tools, threads::Direct};
use crate::{Error, Result};

const OUT_OF_REACH: &str = "T3Bot can't reach T3 Code right now, so you can't see or start threads. Tell the user to open \
    T3 Code and, if Settings doesn't say Connected, to press Connect there.";

/// What a bot's instructions have it do: list projects, and start, read, rename and check on threads.
const USUAL: [&str; 6] =
    ["t3_project_list", "t3_thread_launch", "t3_thread_list", "t3_thread_read", "t3_thread_update", "t3_pending_request"];
/// With many tools, Claude Code shows only their names until it looks one up. It then may guess what one takes, and
/// start a thread without its task. A tool with this in its `_meta` is there in full from the start.
const ALWAYS: &str = "anthropic/alwaysLoad";

/// T3 Code's own tools, for a bot that runs outside it. Calls go over T3Bot's connection, so the bot's agent never
/// gets the key to it.
pub(super) struct T3Tools {
    pub direct: Weak<Direct>,
    /// As T3 Code listed them. Empty when it never could.
    pub listed: Vec<Value>,
}

impl Tools for T3Tools {
    fn list(&self) -> Vec<Value> {
        if !self.listed.is_empty() {
            let mut all = self.listed.clone();
            for tool in all.iter_mut().filter(|tool| USUAL.iter().any(|name| tool["name"] == *name)) {
                tool["_meta"][ALWAYS] = true.into();
            }
            return all;
        }
        vec![json!({
            "name": "t3_code_is_out_of_reach",
            "description": OUT_OF_REACH,
            "inputSchema": {"type": "object", "properties": {}},
            "_meta": {ALWAYS: true},
        })]
    }

    fn call<'a>(&'a self, name: &'a str, arguments: Value) -> BoxFuture<'a, Result<Value>> {
        async move {
            let connection = self.direct.upgrade().and_then(|direct| direct.t3().connection);
            match connection.filter(|_| !self.listed.is_empty()) {
                Some(connection) => connection.relay(name, arguments).await,
                None => Err(Error::new(OUT_OF_REACH)),
            }
        }
        .boxed()
    }
}
