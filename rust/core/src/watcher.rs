use std::{future::Future, pin::Pin, sync::Arc};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::{Result, client::Snapshot, orders::ThreadRef};

/// Something a watched thread did that the user should hear about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct News {
    pub thread: ThreadRef,
    pub name: String,
    pub needs_answer: bool,
    pub status: String,
    pub text: String,
}

/// One thread the user is waiting for. Saved the way the Swift app saves it, so a wait survives the switch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Watch {
    pub thread: ThreadRef,
    #[serde(with = "crate::place::apple_time")]
    pub since: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub told: Option<String>,
    #[serde(default)]
    pub has_asked: bool,
}

type Later<T> = Pin<Box<dyn Future<Output = T> + Send>>;
pub type Look = Arc<dyn Fn(ThreadRef) -> Later<Result<Snapshot>> + Send + Sync>;
pub type Save = Arc<dyn Fn(Vec<u8>) + Send + Sync>;
pub type Tell = Arc<dyn Fn(News) -> Later<()> + Send + Sync>;

/// Keeps an eye on threads the user is waiting for, and says when one finishes or needs an answer.
#[derive(Clone)]
pub struct Watcher {}

impl Watcher {
    /// `saved` is what `save` was last given, so a wait survives restarting the app.
    pub fn new(_saved: Option<&[u8]>, _look: Look, _save: Save, _tell: Tell) -> Self {
        todo!()
    }

    pub fn add(&self, _thread: ThreadRef) {
        todo!()
    }

    pub fn start(&self) {
        todo!()
    }
}

/// What one look means: the watch to carry on with, if any, and anything worth saying.
pub fn step(_watch: &Watch, _snapshot: Option<&Snapshot>, _now: Timestamp) -> (Option<Watch>, Option<News>) {
    todo!()
}
