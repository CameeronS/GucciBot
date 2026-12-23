//! What the page is told about homes and devices, as docs/homes.md says.

use std::{collections::HashMap, sync::Arc};

use guccibot_link::{Account, Answer, HomeId, KnownHome, Listed, Route, SentCode};
use jiff::Timestamp;
use serde::{Serialize, Serializer};
use serde_json::{Value, json};
use tokio::{
    sync::{mpsc, oneshot},
    task::AbortHandle,
};

use super::visit::Order;
use crate::{engine::Picture, here::Here, kept::Move, words::AtHome};

/// Where the bots are that the page shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Current {
    /// On this computer, so the app has them itself.
    This,
    Home(HomeId),
    /// Without a host, and no home joined yet.
    Nowhere,
}

impl Serialize for Current {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::This => to.serialize_str("this"),
            Self::Home(id) => id.serialize(to),
            Self::Nowhere => to.serialize_none(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "is", rename_all = "lowercase")]
pub enum Standing {
    Connecting,
    Connected {
        route: Route,
    },
    Offline {
        since: Timestamp,
    },
    Refused {
        why: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        fix: Option<Fix>,
    },
}

/// What helps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Fix {
    Join,
    UpdateHere,
    UpdateHome,
}

/// What a visit has to tell.
pub enum News {
    Standing(Standing),
    View(Arc<Value>),
    About(AtHome),
    Open(String),
    Copy(String),
    Front,
    Alert,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "is", rename_all = "lowercase")]
pub enum Joining {
    Asking,
    Joined { id: HomeId },
    Failed { why: String },
}

/// The user's last try to join a home.
pub struct Try {
    pub number: u64,
    pub joining: Joining,
    pub _task: Option<Task>,
}

/// The bots on their way from one home to another, or how that ended.
pub struct Moving {
    pub a_move: Move,
    pub progress: Progress,
    pub _task: Task,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "is", rename_all = "lowercase")]
pub enum Progress {
    Packing,
    Sending {
        /// From 0 to 1.
        part: f64,
    },
    Finishing,
    /// It can't go on yet.
    Waiting {
        why: String,
    },
    Done {
        /// The folders that the new home doesn't have.
        missing: Vec<String>,
    },
    Failed {
        why: String,
    },
}

impl Progress {
    pub fn is_over(&self) -> bool {
        matches!(self, Self::Done { .. } | Self::Failed { .. })
    }
}

/// Stops a task when it's dropped.
pub struct Task(pub AbortHandle);

impl Drop for Task {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// A home this device joined.
pub struct Entry {
    pub known: KnownHome,
    pub number: u64,
    pub standing: Standing,
    pub about: Option<AtHome>,
    pub view: Option<Arc<Value>>,
    /// The pictures that the view mentions, as far as they were shown.
    pub pictures: HashMap<Mention, Picture>,
    pub orders: mpsc::UnboundedSender<Order>,
    pub _task: Task,
}

/// A picture, and which one of an icon that changes.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Mention {
    pub what: String,
    pub id: String,
    pub revision: u64,
}

impl Mention {
    /// All that a view has.
    pub fn all(view: &Value) -> Vec<Self> {
        let mut found = vec![];
        find_images(view, &mut found);
        let bots = view["bots"].as_array().into_iter().flatten();
        found.extend(bots.filter_map(|bot| {
            Some(Self { what: "icon".into(), id: bot["id"].as_str()?.into(), revision: bot["icon"].as_u64()? })
        }));
        found
    }
}

/// Messages, drafts and what waits to be sent all have theirs as `images`.
fn find_images(within: &Value, found: &mut Vec<Mention>) {
    match within {
        Value::Array(all) => all.iter().for_each(|one| find_images(one, found)),
        Value::Object(all) => {
            for (name, one) in all {
                if name == "images" {
                    let ids = one.as_array().into_iter().flatten().filter_map(|image| image["id"].as_str());
                    found.extend(ids.map(|id| Mention { what: "image".into(), id: id.into(), revision: 0 }));
                } else {
                    find_images(one, found);
                }
            }
        }
        _ => {}
    }
}

pub enum SignIn {
    /// There's none, or nobody could tell yet.
    Unknown,
    Out,
    Code(SentCode),
    In(Box<SignedIn>),
}

pub struct SignedIn {
    pub account: Account,
    /// Nothing until the account was reached. The page isn't told of it before that.
    pub listed: Option<Listed>,
    pub asked: Option<Asked>,
}

/// The question to a home. Dropping this takes it back.
pub struct Asked {
    pub home: HomeId,
    pub answer: Answer,
    pub number: u64,
    pub _withdraw: oneshot::Sender<()>,
}

pub struct State {
    pub current: Current,
    pub homes: Vec<Entry>,
    pub joining: Option<Try>,
    /// A link from outside, for the field where the user enters a code.
    pub offered: Option<String>,
    pub moving: Option<Moving>,
    pub sign_in: SignIn,
    /// Acts of which only the last counts, for whichever home is used next.
    pub latest: Vec<Value>,
    /// Counts visits, tries and questions, so that nobody hears of one that's over.
    pub count: u64,
    pub told: Value,
}

impl State {
    pub fn find(&self, id: &HomeId) -> Option<&Entry> {
        self.homes.iter().find(|entry| entry.known.card.id == *id)
    }

    pub fn find_mut(&mut self, id: &HomeId) -> Option<&mut Entry> {
        self.homes.iter_mut().find(|entry| entry.known.card.id == *id)
    }

    pub fn entry(&self) -> Option<&Entry> {
        if let Current::Home(id) = &self.current { self.find(id) } else { None }
    }

    pub fn next(&mut self) -> u64 {
        self.count += 1;
        self.count
    }

    pub fn signed_in(&mut self) -> Option<&mut SignedIn> {
        if let SignIn::In(signed_in) = &mut self.sign_in { Some(signed_in) } else { None }
    }

    pub fn to_json(&self, here: Option<&Here>) -> Value {
        json!({
            "current": self.current,
            "list": self.homes.iter().map(|entry| self.entry_json(entry)).collect::<Vec<_>>(),
            "here": here,
            "joining": self.joining.as_ref().map(|last| &last.joining),
            "offered": self.offered,
            "moving": self.moving,
            "account": self.account_json(),
            "asks": self.asks_json(here),
        })
    }

    fn entry_json(&self, entry: &Entry) -> Value {
        let card = &entry.known.card;
        let about = entry.about.as_ref().filter(|_| matches!(entry.standing, Standing::Connected { .. }));
        json!({
            "id": card.id,
            "name": card.name,
            "kind": card.platform,
            "standing": entry.standing,
            "invite": about.and_then(|about| about.invite.as_ref()),
            "devices": about.map(|about| &about.devices),
        })
    }

    fn asks_json(&self, here: Option<&Here>) -> Vec<Value> {
        let there = self.entry().filter(|entry| matches!(entry.standing, Standing::Connected { .. }));
        let there = there.and_then(|entry| Some((json!(entry.known.card.id), &entry.about.as_ref()?.asks)));
        let here = here.map(|here| (json!("this"), &here.asks));
        let all = here.into_iter().chain(there).flat_map(|(home, asks)| {
            asks.iter().map(move |ask| {
                let mut ask = json!(ask);
                ask["home"] = home.clone();
                ask
            })
        });
        all.collect()
    }

    fn account_json(&self) -> Value {
        match &self.sign_in {
            SignIn::Unknown => Value::Null,
            SignIn::Out => json!({"is": "out"}),
            SignIn::Code(sent) => json!({"is": "code", "email": sent.email, "until": sent.until}),
            SignIn::In(signed_in) => signed_in.to_json(),
        }
    }
}

impl SignedIn {
    fn to_json(&self) -> Value {
        let Some(listed) = &self.listed else { return Value::Null };
        let homes =
            listed.homes.iter().map(|home| json!({"id": home.id, "name": home.name, "kind": home.kind, "isOn": home.is_on}));
        json!({
            "is": "in",
            "email": self.account.email,
            "homes": homes.collect::<Vec<_>>(),
            "devices": listed.devices,
            "asked": self.asked.as_ref().map(Asked::to_json),
        })
    }
}

impl Asked {
    fn to_json(&self) -> Value {
        let mut asked = json!(self.answer);
        asked["home"] = json!(self.home);
        asked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_every_picture_that_a_view_shows() {
        let view = json!({
            "lines": [{"id": 1, "images": [{"id": "a", "name": "a.png"}]}, {"id": 2, "images": []}],
            "glance": {"lines": [{"images": [{"id": "b"}]}]},
            "draft": {"images": [{"id": "c"}], "queued": [{"images": [{"id": "d"}]}]},
            "bots": [{"id": "max", "icon": 3}, {"id": "ada", "icon": null}],
        });
        let mut found: Vec<_> = Mention::all(&view).into_iter().map(|it| (it.what, it.id, it.revision)).collect();
        found.sort();
        let image = |id: &str| ("image".to_string(), id.to_string(), 0);
        assert_eq!(found, [("icon".into(), "max".into(), 3), image("a"), image("b"), image("c"), image("d")]);
    }
}
