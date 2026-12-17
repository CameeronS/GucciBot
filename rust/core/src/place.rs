//! Where things are on this computer. The only file that knows which system it runs on.

use std::path::PathBuf;

/// What to call this kind of computer when talking to the user.
pub const COMPUTER: &str = if cfg!(target_os = "macos") { "Mac" } else { "PC" };

pub fn home() -> PathBuf {
    std::env::home_dir().unwrap_or_default()
}

/// T3 Code's own folder.
pub fn t3_home() -> PathBuf {
    std::env::var_os("T3CODE_HOME").map_or_else(|| home().join(".t3"), PathBuf::from)
}

/// Where T3Bot keeps its bots and its sign-in. On a Mac the Swift app uses the folder around this one. Until this
/// app replaces it, the two must never share bots or a sign-in.
pub fn support() -> PathBuf {
    if cfg!(target_os = "macos") {
        return home().join("Library/Application Support/T3Bot/preview");
    }
    let base = std::env::var_os("APPDATA").map_or_else(|| home().join("AppData").join("Roaming"), PathBuf::from);
    base.join("T3Bot")
}

/// Whether a project's folder is one of the bots' own, on any machine that runs T3Bot.
pub fn is_own(workspace_root: &str) -> bool {
    workspace_root.contains("/Application Support/T3Bot/") || workspace_root.contains("\\AppData\\Roaming\\T3Bot\\")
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
