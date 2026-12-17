use serde::{Deserialize, Serialize};

/// One of the user's bots: who it is, and the T3 Code thread it thinks in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    /// What it's for, in the user's words. Empty means anything.
    #[serde(default)]
    pub job: String,
    pub voice: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    /// What its thread was last told about how to behave. See `brain::lesson`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taught: Option<String>,
    /// The thread that was put in T3 Code's Bots group. After that, where it goes is up to the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placed: Option<String>,
    /// The name and icon T3 Code last got for this bot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown: Option<String>,
    /// Which color its own face has, so bots without an icon don't look alike.
    #[serde(default)]
    pub color: usize,
}

impl Profile {
    pub fn new(_name: &str, _voice: &str) -> Self {
        todo!()
    }
}

pub const COLORS: usize = 6;

/// All the user's bots, and the one they're talking to. There is always at least one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Roster {
    bots: Vec<Profile>,
    current_id: String,
}

impl Roster {
    pub fn new(_first: Profile) -> Self {
        todo!()
    }

    pub fn bots(&self) -> &[Profile] {
        &self.bots
    }

    pub fn current(&self) -> &Profile {
        todo!()
    }

    pub fn current_mut(&mut self) -> &mut Profile {
        todo!()
    }

    pub fn get(&self, _id: &str) -> Option<&Profile> {
        todo!()
    }

    pub fn get_mut(&mut self, _id: &str) -> Option<&mut Profile> {
        todo!()
    }

    pub fn others(&self) -> Vec<&Profile> {
        todo!()
    }

    /// The bot with this name, whatever its case or accents.
    pub fn named(&self, _name: &str) -> Option<&Profile> {
        todo!()
    }

    pub fn choose(&mut self, _id: &str) {
        todo!()
    }

    /// Adds a bot that thinks with the same model as the current one, and looks and sounds like none of the others.
    pub fn add(&mut self, _name: &str, _job: &str, _voice: Option<&str>, _voices: &[&str]) -> &Profile {
        todo!()
    }

    /// The last bot always stays.
    pub fn remove(&mut self, _id: &str) {
        todo!()
    }
}
