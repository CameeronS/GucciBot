//! What goes over the link, as docs/homes.md says.

use guccibot_link::{Packed, Platform};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    engine::Outcome,
    here::{Knock, Machine, ShownInvite},
    say,
    voice::Voice,
};

/// Goes up when a device and a home of different ages can't understand each other any more.
pub const VERSION: u32 = 1;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FromDevice {
    Hello(Hello),
    Act {
        id: u64,
        with: Value,
    },
    Ask {
        id: u64,
        what: String,
        #[serde(default)]
        with: Value,
    },
    /// The last view it has, so the home knows when to send the next.
    Saw(u64),
    /// A patch didn't fit, so it needs the whole view.
    Again,
    Voice(Voice),
    /// The talk with this number is over.
    Over(u64),
}

/// Said first on every link, and again when the user goes to this home or leaves it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Hello {
    pub version: u32,
    pub app: String,
    pub name: String,
    pub platform: Platform,
    /// Picked at random when the device starts. Its acts and asks are counted from there.
    #[serde(default)]
    pub run: u64,
    /// Whether the user has this home open. Without it the device only hears about the home itself.
    #[serde(default = "yes")]
    pub sits: bool,
}

fn yes() -> bool {
    true
}

/// One that's never the same as another.
pub fn random_number() -> u64 {
    getrandom::u64().expect("the system has random numbers")
}

/// The name in front of a file's bytes.
#[derive(Debug, Serialize, Deserialize)]
pub struct Given {
    pub what: String,
    pub name: String,
    #[serde(default)]
    pub with: Value,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FromHome {
    Welcome(Welcome),
    View(Shown),
    Answer(Answer),
    Home(AtHome),
    Open(String),
    Copy(String),
    Front,
    Alert,
    Voice(Voice),
    Over(u64),
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Welcome {
    pub version: u32,
    pub home: String,
    /// Where it writes down what this run of the device sends. In another one than before, nothing of that is known. A home
    /// that doesn't say which gets the same doubt.
    #[serde(default = "random_number")]
    pub ledger: u64,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Shown {
    All { rev: u64, all: Value },
    Patch { rev: u64, from: u64, patch: json_patch::Patch },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Answer {
    pub id: u64,
    #[serde(default)]
    pub ok: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

impl Answer {
    pub fn new(id: u64, outcome: Outcome) -> Self {
        match outcome {
            Ok(ok) => Self { id, ok, problem: None },
            Err(problem) => Self { id, ok: Value::Null, problem: Some(problem) },
        }
    }

    pub fn outcome(self) -> Outcome {
        self.problem.map_or(Ok(self.ok), Err)
    }

    /// As it goes over the link. One that's too big says that instead.
    pub fn pack(self) -> Packed {
        let id = self.id;
        let pack = |answer| Packed::json(&FromHome::Answer(answer));
        pack(self).or_else(|_| pack(Self::new(id, Err(say::TOO_BIG.into())))).expect("a sentence fits")
    }
}

/// How the home itself is, for its devices.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AtHome {
    pub invite: Option<ShownInvite>,
    pub devices: Vec<Machine>,
    pub asks: Vec<Knock>,
}
