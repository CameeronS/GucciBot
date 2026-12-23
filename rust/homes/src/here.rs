//! A computer that devices join, as the page shows it.

use guccibot_link::{Ask, HomeId, Invite, Platform, Seen};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// This computer as a home. It's `here` in what the page is told, and [`asks`](Self::asks) go with those of other homes.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Here {
    pub id: HomeId,
    pub name: String,
    pub is_shared: bool,
    pub problem: Option<String>,
    pub invite: Option<ShownInvite>,
    pub devices: Vec<Machine>,
    #[serde(skip)]
    pub asks: Vec<Knock>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShownInvite {
    /// Such as 7KQ4-M2XP.
    pub code: String,
    /// `guccibot://join/…`, to paste on the other computer. It has the code too.
    pub link: String,
    pub until: Timestamp,
}

/// Leaves out the code and the link, which let anyone in.
impl std::fmt::Debug for ShownInvite {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("ShownInvite").field("until", &self.until).finish_non_exhaustive()
    }
}

impl From<&Invite> for ShownInvite {
    fn from(invite: &Invite) -> Self {
        Self { code: invite.code.clone(), link: invite.link.clone(), until: invite.until }
    }
}

/// A device that joined.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Machine {
    pub id: String,
    pub name: String,
    pub platform: Platform,
    pub is_on: bool,
    pub last_seen: Timestamp,
    /// Whether it's the device that shows the list. Only that one can tell.
    #[serde(default, skip_deserializing)]
    pub is_this: bool,
}

impl From<&Seen> for Machine {
    fn from(Seen { device, is_on }: &Seen) -> Self {
        let id = device.id.to_string();
        Self {
            id,
            name: device.name.clone(),
            platform: device.platform,
            is_on: *is_on,
            last_seen: device.last_seen,
            is_this: false,
        }
    }
}

/// A device of the user's account that wants to join.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Knock {
    pub id: String,
    pub name: String,
    pub platform: Platform,
    pub at: Timestamp,
    /// What to type there. Nothing while it's being made.
    pub code: Option<String>,
    pub until: Option<Timestamp>,
}

impl std::fmt::Debug for Knock {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("Knock").field("id", &self.id).field("name", &self.name).finish_non_exhaustive()
    }
}

impl Knock {
    pub(crate) fn new(ask: &Ask) -> Self {
        Self { id: ask.id.clone(), name: ask.name.clone(), platform: ask.platform, at: ask.at, code: None, until: None }
    }

    pub(crate) fn show(&mut self, invite: Option<&Invite>) {
        self.code = invite.map(|invite| invite.code.clone());
        self.until = invite.map(|invite| invite.until);
    }
}
