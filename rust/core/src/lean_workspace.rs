use std::{collections::BTreeMap, fs, io, path::Path};

use serde::{Deserialize, de::IgnoredAny};
use serde_json::{Value, json};
use uuid::Uuid;

/// Only the names are read. Both files may hold secrets.
type Names = Option<BTreeMap<String, IgnoredAny>>;

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Installed {
    enabled_plugins: Names,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Connected {
    mcp_servers: Names,
}

/// Sets up the folder the brain lives in so it wakes quickly. Claude loads every plugin and connector
/// each time it wakes, which more than doubled the wait, and a voice bot only needs T3 Code's own tools.
pub fn prepare(folder: &Path, home: &Path) -> io::Result<()> {
    let plugins = read::<Installed>(&home.join(".claude/settings.json")).enabled_plugins.unwrap_or_default();
    let servers = read::<Connected>(&home.join(".claude.json")).mcp_servers.unwrap_or_default();
    let settings = json!({
        "disableClaudeAiConnectors": true,
        "env": {"ENABLE_CLAUDEAI_MCP_SERVERS": "false"},
        "enabledPlugins": plugins.into_keys().map(|name| (name, false.into())).collect::<serde_json::Map<_, _>>(),
        "deniedMcpServers": servers.into_keys().map(|name| json!({"serverName": name})).collect::<Vec<_>>(),
    });
    let place = folder.join(".claude");
    let file = place.join("settings.json");
    if read::<Value>(&file) == settings {
        return Ok(());
    }
    fs::create_dir_all(&place)?;
    // Moved into place whole, so Claude never reads half a file.
    let new = place.join(format!("settings-{}.tmp", Uuid::new_v4()));
    fs::write(&new, format!("{settings:#}")).and_then(|()| fs::rename(&new, &file)).inspect_err(|_| {
        let _ = fs::remove_file(&new);
    })
}

/// What a JSON file holds, or nothing if it's missing or unexpected.
fn read<T: for<'de> Deserialize<'de> + Default>(file: &Path) -> T {
    fs::read(file).ok().and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default()
}
