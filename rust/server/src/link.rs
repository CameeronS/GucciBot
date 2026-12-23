//! Where joined devices come in: this home as `guccibot-homes` has it, and what the commands need of that.

use std::{path::Path, sync::Arc};

use futures_util::{
    FutureExt,
    future::{BoxFuture, ready},
};
use guccibot_home::kept::{self, Kept};
use guccibot_homes::{
    Host, HostSetup, Machine,
    link::{self, Listen},
};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::engine::Engine;

/// Lets devices in from now on, and gives each its seat in the engine.
pub async fn open(engine: &Engine, folder: &Path) -> Arc<dyn Devices> {
    let Kept { mut file, secrets, save_file, save_secrets } = kept::host(folder);
    // Nobody sits here to turn it on, and without devices this home is of no use.
    file.is_shared = true;
    let host = Host::start(HostSetup {
        engine: Arc::new(engine.home()),
        name: kept::name(),
        relay: kept::relay(),
        listen: Listen::Network,
        file,
        secrets,
        save_file,
        save_secrets,
    });
    let host = host.await;
    if let Some(problem) = &host.here().borrow().problem {
        log::warn!("{problem}");
    }
    Arc::new(host)
}

/// The devices this home let in. What goes wrong is in words for the user.
pub trait Devices: Send + Sync {
    /// Makes a new code, in place of the one before.
    fn invite(&self) -> BoxFuture<'_, Result<Invite, String>>;
    fn list(&self) -> BoxFuture<'_, Result<Vec<Device>, String>>;
    /// Ends its link, and never lets it in again without a new code.
    fn remove(&self, id: String) -> BoxFuture<'_, Result<(), String>>;
    /// Why devices can't get here from everywhere.
    fn problem(&self) -> Option<String>;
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

impl Devices for Host {
    fn invite(&self) -> BoxFuture<'_, Result<Invite, String>> {
        async {
            let link::Invite { code, link, until, .. } = Host::invite(self).await?;
            Ok(Invite { code, link, until })
        }
        .boxed()
    }

    fn list(&self) -> BoxFuture<'_, Result<Vec<Device>, String>> {
        let devices = self.here().borrow().devices.iter().map(Device::from).collect();
        ready(Ok(devices)).boxed()
    }

    fn remove(&self, id: String) -> BoxFuture<'_, Result<(), String>> {
        ready(Host::remove(self, &id)).boxed()
    }

    fn problem(&self) -> Option<String> {
        self.here().borrow().problem.clone()
    }
}

impl From<&Machine> for Device {
    fn from(machine: &Machine) -> Self {
        let platform = serde_json::to_value(machine.platform).ok();
        Self {
            id: machine.id.clone(),
            name: machine.name.clone(),
            platform: platform.as_ref().and_then(|it| it.as_str()).unwrap_or_default().into(),
            is_on: machine.is_on,
            last_seen: Some(machine.last_seen),
        }
    }
}
