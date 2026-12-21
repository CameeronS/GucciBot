//! Persistent identity, peer cache, and ledger storage for `guccibot-node`.

use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use guccibot_core::{environments::PeerInfo, sync::Ledger};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const DEFAULT_PORT: u16 = 3789;
pub const NODE_CONFIG_FILE: &str = "node.json";
pub const LEDGER_FILE: &str = "ledger.json";

/// Persistent identity and configuration for one headless GucciBot node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeIdentity {
    pub id: String,
    pub name: String,
    pub secret: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connect_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tunnel_url: Option<String>,
    #[serde(default)]
    pub peers: Vec<PeerInfo>,
}

fn default_port() -> u16 {
    DEFAULT_PORT
}

impl NodeIdentity {
    /// Creates a brand-new node identity with a random environment ID and 256-bit hex secret.
    pub fn generate(name: Option<String>) -> Self {
        let id = Uuid::new_v4().to_string();
        let secret = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let name = name.filter(|n| !n.trim().is_empty()).unwrap_or_else(default_node_name);
        Self { id, name, secret, port: DEFAULT_PORT, connect_url: None, tunnel_url: None, peers: Vec::new() }
    }

    /// Loads `node.json` from `data_dir` if present, otherwise creates and persists a new identity.
    pub fn load_or_create(data_dir: &Path, name_override: Option<String>) -> io::Result<Self> {
        let path = data_dir.join(NODE_CONFIG_FILE);
        if path.exists() {
            let mut identity = Self::load(data_dir)?;
            if let Some(name) = name_override.filter(|n| !n.trim().is_empty())
                && identity.name != name
            {
                identity.name = name;
                identity.save(data_dir)?;
            }
            return Ok(identity);
        }
        let identity = Self::generate(name_override);
        identity.save(data_dir)?;
        Ok(identity)
    }

    /// Loads `node.json` from `data_dir`.
    pub fn load(data_dir: &Path) -> io::Result<Self> {
        let bytes = fs::read(data_dir.join(NODE_CONFIG_FILE))?;
        serde_json::from_slice(&bytes).map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
    }

    /// Atomically persists `node.json` inside `data_dir`.
    pub fn save(&self, data_dir: &Path) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(self).map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        write_atomic(&data_dir.join(NODE_CONFIG_FILE), &bytes)
    }
}

/// Loads `ledger.json` from `data_dir`, or creates a new [`Ledger`] whose `machine` matches `machine_id`.
pub fn load_or_create_ledger(data_dir: &Path, machine_id: &str) -> io::Result<Ledger> {
    let path = data_dir.join(LEDGER_FILE);
    if path.exists() {
        let bytes = fs::read(&path)?;
        let ledger: Ledger = serde_json::from_slice(&bytes).map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        return Ok(ledger);
    }
    let ledger = Ledger { machine: machine_id.to_string(), ..Ledger::new() };
    save_ledger(data_dir, &ledger)?;
    Ok(ledger)
}

/// Atomically persists `ledger.json` inside `data_dir`.
pub fn save_ledger(data_dir: &Path, ledger: &Ledger) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(ledger).map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    write_atomic(&data_dir.join(LEDGER_FILE), &bytes)
}

/// Returns the default data directory for `guccibot-node`.
pub fn default_data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("GUCCIBOT_NODE_DATA_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(dir);
    }
    if cfg!(target_os = "macos") {
        return guccibot_core::place::home().join("Library/Application Support/GucciBotNode");
    }
    if cfg!(windows) {
        return std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| guccibot_core::place::home().join("AppData").join("Roaming"))
            .join("GucciBotNode");
    }
    std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| guccibot_core::place::home().join(".local/share"))
        .join("guccibot-node")
}

fn default_node_name() -> String {
    for var in ["HOSTNAME", "COMPUTERNAME"] {
        if let Ok(val) = std::env::var(var) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    if let Ok(host) = fs::read_to_string("/etc/hostname") {
        let trimmed = host.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    "guccibot-node".to_string()
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("tmp-{}", Uuid::new_v4().simple()));
    let mut file = fs::File::create(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(&tmp, path)?;
    Ok(())
}
