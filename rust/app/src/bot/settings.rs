use std::{fs, io, path::Path};

use jiff::Timestamp;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use t3bot_core::{roster::Roster, speed::Speed, sync::Ledger};
use uuid::Uuid;

#[cfg(target_os = "macos")]
use crate::swift::Saved;
use crate::view::{Pause, Theme};

/// What the app remembers between starts, all in one file. The sign-in has its own.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub bots: Option<Roster>,
    pub pause: Option<Pause>,
    /// How fast bots talk that have no speed of their own.
    pub speed: Option<Speed>,
    pub speaks_up: Option<bool>,
    pub shows_in_tray: Option<bool>,
    pub theme: Option<Theme>,
    /// The hold-to-talk keys, such as "Control+Alt+Space".
    pub shortcut: Option<String>,
    /// The threads the user is waiting for, the way `Watcher` saves them.
    pub watches: Option<Value>,
    /// The id of the group in T3 Code that the bots' chats are in, made once for this computer.
    pub group: Option<String>,
    /// What this computer knows of the bots on all the user's computers.
    pub sync: Option<Ledger>,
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
            speed: take(&mut saved, "speed", &mut is_whole),
            speaks_up: take(&mut saved, "speaksUp", &mut is_whole),
            shows_in_tray: take(&mut saved, "showsInTray", &mut is_whole),
            theme: take(&mut saved, "theme", &mut is_whole),
            shortcut: take(&mut saved, "shortcut", &mut is_whole),
            watches: take(&mut saved, "watches", &mut is_whole),
            group: take(&mut saved, "group", &mut is_whole),
            sync: take(&mut saved, "sync", &mut is_whole),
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

#[cfg(target_os = "macos")]
impl Settings {
    /// Starts from the Swift app's settings while this app has none of its own.
    pub fn take_over(file: &Path, swift: impl FnOnce() -> Option<Saved>) {
        if file.exists() {
            return;
        }
        let Some(saved) = swift() else { return };
        if let Err(error) = Self::from_swift(&saved).save(file) {
            eprintln!("T3Bot couldn't take over the Swift app's settings: {error}");
        }
    }

    /// What doesn't fit is left to the defaults, as the Swift app would have done.
    fn from_swift(saved: &Saved) -> Self {
        use t3bot_core::roster::Profile;

        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Hotkey {
            key_code: u32,
            modifiers: u32,
        }
        fn json<T: DeserializeOwned>(saved: &Saved, key: &str) -> Option<T> {
            serde_json::from_slice(&saved.data(key)?).ok()
        }
        // Before there could be several bots, the only one was saved under keys of its own.
        let first = || {
            let name = saved.text("name").unwrap_or(super::ORIGINAL_NAME.into());
            let voice = saved.text("voice").unwrap_or(super::DEFAULT_VOICE.into());
            let (model, thread) = (saved.text("model"), saved.text("thread"));
            Roster::new(Profile { id: super::FIRST_ID.into(), model, thread, ..Profile::new(&name, &voice) })
        };
        let pauses = [(0.75, Pause::Short), (1., Pause::Normal), (2., Pause::Long)];
        let seconds = saved.number("replyPause");
        Self {
            bots: Some(json(saved, "bots").unwrap_or_else(first)),
            pause: pauses.into_iter().find(|(known, _)| Some(*known) == seconds).map(|(_, pause)| pause),
            speed: None,
            speaks_up: saved.number("speaksUp").map(|yes| yes != 0.),
            shows_in_tray: saved.number("showInMenuBar").map(|yes| yes != 0.),
            theme: None,
            shortcut: json(saved, "hotkey").and_then(|keys: Hotkey| super::shortcut::from_carbon(keys.key_code, keys.modifiers)),
            watches: json(saved, "watches"),
            group: saved.text("group"),
            sync: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_theme_survives_a_restart_and_an_unknown_one_is_left_out() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.json");
        assert_eq!(Settings::load(&file).theme, None);
        Settings { theme: Some(Theme::Dark), ..Settings::default() }.save(&file).unwrap();
        assert_eq!(Settings::load(&file).theme, Some(Theme::Dark));
        fs::write(&file, r#"{"theme": "sepia", "speaksUp": false}"#).unwrap();
        let saved = Settings::load(&file);
        assert_eq!((saved.theme, saved.speaks_up), (None, Some(false)));
    }

    #[test]
    fn everyones_speed_survives_a_restart_and_a_wrong_one_is_left_out() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.json");
        assert_eq!(Settings::load(&file).speed, None);
        let fast = Speed::try_from(1.3).ok();
        Settings { speed: fast, ..Settings::default() }.save(&file).unwrap();
        assert!(fs::read_to_string(&file).unwrap().contains(r#""speed": 1.3"#));
        assert_eq!(Settings::load(&file).speed, fast);
        fs::write(&file, r#"{"speed": 9, "pause": "long"}"#).unwrap();
        let saved = Settings::load(&file);
        assert_eq!((saved.speed, saved.pause), (None, Some(Pause::Long)));
    }
}
