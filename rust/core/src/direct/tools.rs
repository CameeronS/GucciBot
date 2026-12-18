use std::sync::Weak;

use futures_util::future::BoxFuture;
use serde_json::Value;

use super::{Tools, threads::Direct};
use crate::Result;

/// What a bot can do with direct threads. They have the names of T3 Code's tools, so a bot needs the same
/// instructions on both routes. None of them approves anything: only the user can.
pub struct BotTools {
    direct: Weak<Direct>,
}

impl BotTools {
    pub fn new(direct: Weak<Direct>) -> Self {
        Self { direct }
    }
}

impl Tools for BotTools {
    fn list(&self) -> Vec<Value> {
        todo!()
    }

    fn call<'a>(&'a self, _name: &'a str, _arguments: Value) -> BoxFuture<'a, Result<String>> {
        todo!("{}", self.direct.strong_count())
    }
}
