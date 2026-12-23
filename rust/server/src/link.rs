//! Where joined devices come in. `rust/link` isn't there yet, so nothing can join: `open` is the one place it goes, and the
//! commands already work with whatever `open` returns.

use std::sync::Arc;

use futures_util::{
    FutureExt,
    future::{BoxFuture, ready},
};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::engine::Engine;

const NOT_YET: &str = "This version can't let devices in yet.";

/// Lets devices in from now on, and gives each its seat in the engine.
pub fn open(_engine: &Arc<Engine>) -> Arc<dyn Devices> {
    Arc::new(NotYet)
}

/// The devices this home let in. What goes wrong is in words for the user.
pub trait Devices: Send + Sync {
    /// Makes a new code, in place of the one before.
    fn invite(&self) -> BoxFuture<'_, Result<Invite, String>>;
    fn list(&self) -> BoxFuture<'_, Result<Vec<Device>, String>>;
    /// Ends its link, and never lets it in again without a new code.
    fn remove(&self, id: String) -> BoxFuture<'_, Result<(), String>>;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Invite {
    /// Such as 7KQ4-M2XP.
    pub code: String,
    /// `guccibot://join/…`, to paste on the device. It also works without the internet, on the same network.
    pub link: String,
    pub until: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    /// mac, windows or linux.
    pub platform: String,
    pub is_on: bool,
    pub last_seen: Option<Timestamp>,
}

struct NotYet;

impl Devices for NotYet {
    fn invite(&self) -> BoxFuture<'_, Result<Invite, String>> {
        ready(Err(NOT_YET.into())).boxed()
    }

    fn list(&self) -> BoxFuture<'_, Result<Vec<Device>, String>> {
        ready(Err(NOT_YET.into())).boxed()
    }

    fn remove(&self, _: String) -> BoxFuture<'_, Result<(), String>> {
        ready(Err(NOT_YET.into())).boxed()
    }
}
