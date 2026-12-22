use std::net::SocketAddr;

use serde::{Deserialize, Serialize};

use crate::{
    Error, Relay, Result,
    keys::{HomeId, PublicKey},
};

const LONGEST_NAME: usize = 64;
const MOST_ADDRESSES: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Mac,
    Windows,
    Linux,
    Ios,
    Android,
    /// One that this version doesn't know.
    #[serde(other)]
    Other,
}

impl Platform {
    pub fn here() -> Self {
        match std::env::consts::OS {
            "macos" => Platform::Mac,
            "windows" => Platform::Windows,
            "linux" => Platform::Linux,
            "ios" => Platform::Ios,
            "android" => Platform::Android,
            _ => Platform::Other,
        }
    }
}

/// What a device says of itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Me {
    pub name: String,
    pub platform: Platform,
}

impl Me {
    pub(crate) fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("it's plain JSON")
    }

    pub(crate) fn from_json(json: &[u8]) -> Result<Self> {
        let me: Me = serde_json::from_slice(json).map_err(|_| Error::Ended)?;
        Ok(Me { name: tidy(&me.name), ..me })
    }
}

/// What a home says of itself, and where its devices find it. It tells them again whenever that changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    pub id: HomeId,
    pub name: String,
    pub platform: Platform,
    pub relay: Option<Relay>,
    pub addresses: Vec<SocketAddr>,
}

impl Card {
    pub(crate) fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("it's plain JSON")
    }

    pub(crate) fn from_json(json: &[u8]) -> Result<Self> {
        let mut card: Card = serde_json::from_slice(json).map_err(|_| Error::Ended)?;
        card.name = tidy(&card.name);
        card.addresses.truncate(MOST_ADDRESSES);
        Ok(card)
    }
}

/// A home this device joined. The holder saves it: it has no secrets, but without it the device has to join again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownHome {
    pub key: PublicKey,
    #[serde(flatten)]
    pub card: Card,
}

/// A name from another computer, fit to show in one line.
pub(crate) fn tidy(name: &str) -> String {
    let name: String = name.chars().filter(|letter| !letter.is_control()).take(LONGEST_NAME).collect();
    name.trim().into()
}
