//! What each side has to remember. The holder saves it and gives it back at the next start. Keys and tokens are apart, as
//! they belong where the system keeps secrets, and the rest can go in a file.

use std::sync::Mutex;

use guccibot_link::{Account, HomeId, HomeRecord, Keys, KnownHome, Membership};
use serde::{Deserialize, Serialize};

use crate::engine::Outcome;

/// Keeps it somewhere lasting, or says why it couldn't.
pub type Save<T> = Box<dyn Fn(&T) -> Outcome<()> + Send + Sync>;

/// For a file: this computer as a home.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct HostFile {
    /// Nothing until the user gives it another one than the computer's.
    pub name: Option<String>,
    pub is_shared: bool,
    pub record: HomeRecord,
}

/// For the vault: this computer as a home.
#[derive(Clone, Serialize, Deserialize)]
pub struct HostSecrets {
    #[serde(with = "secret_keys")]
    pub keys: Keys,
    #[serde(default)]
    pub membership: Option<Membership>,
}

/// For a file: the homes this device knows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HomesFile {
    pub homes: Vec<KnownHome>,
    /// The one in use. Nothing for this computer.
    pub current: Option<HomeId>,
    /// The bots are leaving one home for another, and nobody has heard yet that they arrived.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub moving: Option<Move>,
}

/// Bots on their way from one home to another. Nothing stands for this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Move {
    pub id: String,
    pub from: Option<HomeId>,
    pub to: Option<HomeId>,
}

/// For the vault: this device.
#[derive(Clone, Serialize, Deserialize)]
pub struct HomesSecrets {
    #[serde(with = "secret_keys")]
    pub keys: Keys,
    #[serde(default)]
    pub account: Option<Account>,
}

/// New keys, for the first start.
impl Default for HostSecrets {
    fn default() -> Self {
        Self { keys: Keys::new(), membership: None }
    }
}

/// New keys, for the first start.
impl Default for HomesSecrets {
    fn default() -> Self {
        Self { keys: Keys::new(), account: None }
    }
}

mod secret_keys {
    use guccibot_link::Keys;
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(keys: &Keys, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&keys.to_secret())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Keys, D::Error> {
        Keys::from_secret(&String::deserialize(from)?).ok_or_else(|| D::Error::custom("not keys"))
    }
}

/// A value that's saved with each change.
pub(crate) struct Kept<T> {
    now: Mutex<T>,
    save: Save<T>,
}

impl<T: Clone> Kept<T> {
    pub fn new(now: T, save: Save<T>) -> Self {
        Self { now: Mutex::new(now), save }
    }

    /// A copy, so that nobody holds on to it.
    pub fn get(&self) -> T {
        self.now.lock().unwrap().clone()
    }

    /// Changes it, unless that can't be saved.
    pub fn change(&self, change: impl FnOnce(&mut T)) -> Outcome<()> {
        let mut now = self.now.lock().unwrap();
        let mut next = now.clone();
        change(&mut next);
        (self.save)(&next)?;
        *now = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_come_back_as_they_were() {
        let secrets = HostSecrets::default();
        let text = serde_json::to_string(&secrets).unwrap();
        let again: HostSecrets = serde_json::from_str(&text).unwrap();
        assert_eq!(again.keys.home_id(), secrets.keys.home_id());
        let other: HomesSecrets = serde_json::from_str(&text).unwrap();
        assert_eq!(other.keys.public(), secrets.keys.public());
        assert!(serde_json::from_str::<HostSecrets>(r#"{"keys": "nonsense"}"#).is_err());
    }

    #[test]
    fn what_cant_be_saved_doesnt_change() {
        let kept = Kept::new(1, Box::new(|now| if *now > 2 { Err("full".into()) } else { Ok(()) }));
        kept.change(|now| *now = 2).unwrap();
        assert_eq!(kept.change(|now| *now = 3), Err("full".into()));
        assert_eq!(kept.get(), 2);
    }
}
