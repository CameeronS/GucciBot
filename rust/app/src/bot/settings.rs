use std::{fs, io, path::Path};

use jiff::Timestamp;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use t3bot_core::roster::Roster;
use uuid::Uuid;

use crate::view::Pause;

/// What the app remembers between starts, all in one file. The sign-in has its own.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub bots: Option<Roster>,
    pub pause: Option<Pause>,
    pub speaks_up: Option<bool>,
    pub shows_in_tray: Option<bool>,
    /// The hold-to-talk keys, such as "Control+Alt+Space".
    pub shortcut: Option<String>,
    /// The threads the user is waiting for, the way `Watcher` saves them.
    pub watches: Option<Value>,
    /// The id of the group in T3 Code that the bots' chats are in, made once for this computer.
    pub group: Option<String>,
}

impl Settings {
    /// What can't be read is left out. The file is then kept under another name, so the next save doesn't lose it.
    pub fn load(file: &Path) -> Self {
        let data = match fs::read(file) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Self::default(),
            data => data.unwrap_or_default(),
        };
        let saved: Option<Map<String, Value>> = serde_json::from_slice(&data).ok();
        let mut is_whole = saved.is_some();
        let mut saved = saved.unwrap_or_default();
        let settings = Self {
            bots: take(&mut saved, "bots", &mut is_whole),
            pause: take(&mut saved, "pause", &mut is_whole),
            speaks_up: take(&mut saved, "speaksUp", &mut is_whole),
            shows_in_tray: take(&mut saved, "showsInTray", &mut is_whole),
            shortcut: take(&mut saved, "shortcut", &mut is_whole),
            watches: take(&mut saved, "watches", &mut is_whole),
            group: take(&mut saved, "group", &mut is_whole),
        };
        if !is_whole {
            _ = fs::rename(file, file.with_extension(format!("broken-{}.json", Timestamp::now().as_millisecond())));
        }
        settings
    }

    pub fn save(&self, file: &Path) -> io::Result<()> {
        write_whole(file, &serde_json::to_vec_pretty(self)?)
    }
}

fn take<T: DeserializeOwned>(saved: &mut Map<String, Value>, name: &str, is_whole: &mut bool) -> Option<T> {
    let value = saved.remove(name).filter(|value| !value.is_null())?;
    serde_json::from_value(value).inspect_err(|_| *is_whole = false).ok()
}

/// Moved into place at once, so nobody ever finds half a file.
pub fn write_whole(file: &Path, data: &[u8]) -> io::Result<()> {
    fs::create_dir_all(file.parent().unwrap_or(file))?;
    let new = file.with_extension(format!("{}.tmp", Uuid::new_v4()));
    fs::write(&new, data).and_then(|()| fs::rename(&new, file)).inspect_err(|_| _ = fs::remove_file(&new))
}
