//! Where things are on this computer. The only file that knows which system it runs on.

use std::path::{Path, PathBuf};

/// What to call this kind of computer when talking to the user.
pub const COMPUTER: &str = if cfg!(target_os = "macos") {
    "Mac"
} else if cfg!(windows) {
    "PC"
} else {
    "computer"
};

pub fn home() -> PathBuf {
    std::env::home_dir().unwrap_or_default()
}

/// T3 Code's own folder.
pub fn t3_home() -> PathBuf {
    std::env::var_os("T3CODE_HOME").map_or_else(|| home().join(".t3"), PathBuf::from)
}

const NAME: &str = "GucciBot";
/// The app's name before it was GucciBot. A computer that ran it keeps its folder: a bot's folder in it is where the
/// bot's T3 Code project and its direct sessions are, and they know it only by its path.
const OLD_NAME: &str = "T3Bot";

/// Where GucciBot keeps its bots and its sign-in. On a Mac it's the Swift app's folder, so this app takes over from it.
pub fn support() -> PathBuf {
    let base = if cfg!(target_os = "macos") {
        home().join("Library/Application Support")
    } else if cfg!(not(windows)) {
        home().join(".local/share")
    } else {
        std::env::var_os("APPDATA").map_or_else(|| home().join("AppData").join("Roaming"), PathBuf::from)
    };
    support_in(&base)
}

/// The folder of the old name while it's the one with the bots, so updating changes nothing on disk.
fn support_in(base: &Path) -> PathBuf {
    let (new, old) = (base.join(NAME), base.join(OLD_NAME));
    if !new.join("settings.json").exists() && old.is_dir() { old } else { new }
}

/// Whether a project's folder is one of the bots' own, on any machine that runs GucciBot, or ran it before the rename.
pub fn is_own(workspace_root: &str) -> bool {
    [NAME, OLD_NAME].iter().any(|name| {
        workspace_root.contains(&format!("/Application Support/{name}/"))
            || workspace_root.contains(&format!("/.local/share/{name}/"))
            || workspace_root.contains(&format!("\\AppData\\Roaming\\{name}\\"))
    })
}

/// Times the way Swift saves them: seconds since the start of 2001. The files the Swift app saved stay readable.
pub mod apple_time {
    use jiff::{SignedDuration, Timestamp};
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    const START: i64 = 978_307_200;

    pub fn serialize<S: Serializer>(time: &Timestamp, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_f64(time.duration_since(Timestamp::constant(START, 0)).as_secs_f64())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Timestamp, D::Error> {
        let seconds = SignedDuration::try_from_secs_f64(f64::deserialize(from)?).map_err(D::Error::custom)?;
        Timestamp::constant(START, 0).checked_add(seconds).map_err(D::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_computer_that_ran_t3bot_keeps_its_folder() {
        let base = tempfile::tempdir().unwrap();
        fs::create_dir_all(base.path().join("T3Bot/brain")).unwrap();
        assert_eq!(support_in(base.path()), base.path().join("T3Bot"));
        // Its logs alone don't make the new folder the one with the bots.
        fs::create_dir_all(base.path().join("GucciBot/logs")).unwrap();
        assert_eq!(support_in(base.path()), base.path().join("T3Bot"));
    }

    #[test]
    fn a_new_computer_or_one_with_bots_in_the_new_folder_uses_it() {
        let base = tempfile::tempdir().unwrap();
        assert_eq!(support_in(base.path()), base.path().join("GucciBot"));
        fs::create_dir_all(base.path().join("T3Bot")).unwrap();
        fs::create_dir_all(base.path().join("GucciBot")).unwrap();
        fs::write(base.path().join("GucciBot/settings.json"), "{}").unwrap();
        assert_eq!(support_in(base.path()), base.path().join("GucciBot"));
    }

    #[test]
    fn the_bots_folders_count_as_own_under_either_name() {
        assert!(is_own("/Users/max/Library/Application Support/GucciBot/brain"));
        assert!(is_own("/Users/max/Library/Application Support/T3Bot/bots/w"));
        assert!(is_own(r"C:\Users\max\AppData\Roaming\T3Bot\brain"));
        assert!(is_own(r"C:\Users\max\AppData\Roaming\GucciBot\bots\w"));
        assert!(is_own("/home/max/.local/share/GucciBot/bots/w"));
        assert!(!is_own("/Users/max/code/GucciBot/src"));
    }
}
