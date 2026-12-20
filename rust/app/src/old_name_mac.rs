//! Before it was GucciBot, the app was T3Bot.app. The update from it swaps the new app into that bundle, which keeps the
//! old name in Finder, Spotlight and Login Items. So the app gives its bundle the new name, once, and opens again from
//! there. Microphone access and the Keychain go by the app's identifier and signature, which stay the same.

use std::{
    env, fs,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use objc2_foundation::NSBundle;

const OLD: &str = "T3Bot.app";
const NEW: &str = "GucciBot.app";
/// Tells the app opened from the new place that the old one opened at login. Not an argument, which an update's
/// restart would pass on again.
const AT_LOGIN: &str = "GUCCIBOT_OPENED_AT_LOGIN_AS_T3BOT";

/// Whether this app moved and another one is opening from the new place, so this one should quit now.
pub fn rename() -> bool {
    let bundle = PathBuf::from(NSBundle::mainBundle().bundlePath().to_string());
    let Some(new) = new_place(&bundle) else { return false };
    // Login Items knows the app by where it is, so it's taken off here and put back from the new place.
    let opens_at_login = crate::login::enabled();
    if opens_at_login {
        _ = crate::login::set(false);
    }
    if fs::rename(&bundle, &new).is_ok() {
        let mut program = Command::new(new.join("Contents/MacOS/GucciBot"));
        // On its own, so it doesn't end with a terminal it was started from.
        program.args(env::args_os().skip(1)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
        if opens_at_login {
            program.env(AT_LOGIN, "1");
        }
        if program.spawn().is_ok() {
            return true;
        }
        _ = fs::rename(&new, &bundle);
    }
    if opens_at_login {
        _ = crate::login::set(true);
    }
    false
}

/// In the app that opened from the new place: opens at login if the old one did. Only before other threads start.
pub fn finish() {
    if env::var_os(AT_LOGIN).is_some() {
        // SAFETY: No other thread runs yet to read the environment.
        unsafe { env::remove_var(AT_LOGIN) };
        _ = crate::login::set(true);
    }
}

/// Where the bundle goes: next to it, under the new name, unless something has that name already. Not from a hidden
/// copy that macOS runs a downloaded app from, as that's gone by the next launch.
fn new_place(bundle: &Path) -> Option<PathBuf> {
    let is_hidden_copy = bundle.components().any(|it| it.as_os_str() == "AppTranslocation");
    if bundle.file_name()? != OLD || is_hidden_copy {
        return None;
    }
    let new = bundle.with_file_name(NEW);
    fs::symlink_metadata(&new).is_err().then_some(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_bundle_with_the_old_name_moves_and_never_onto_another() {
        let folder = tempfile::tempdir().unwrap();
        let old = folder.path().join(OLD);
        assert_eq!(new_place(&old), Some(folder.path().join(NEW)));
        assert_eq!(new_place(&folder.path().join(NEW)), None);
        assert_eq!(new_place(&folder.path().join("Other.app")), None);
        assert_eq!(new_place(Path::new("/private/var/folders/ab/T/AppTranslocation/12/d/T3Bot.app")), None);
        fs::create_dir(folder.path().join(NEW)).unwrap();
        assert_eq!(new_place(&old), None);
    }
}
