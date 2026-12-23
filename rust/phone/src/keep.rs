//! What the phone remembers. Its keys are where the system keeps secrets, and the rest is in files in the app's folder.

use std::{
    fs::{self, File},
    io::Write,
    path::Path,
};

use guccibot_homes::{HomesSecrets, Save};
use log::{error, warn};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

pub const HOMES: &str = "homes.json";
pub const SETTINGS: &str = "phone.json";

/// What's only about this phone.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub theme: Theme,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

/// What the file says, or how it is at the first start.
pub fn read<T: DeserializeOwned + Default>(folder: &Path, name: &str) -> T {
    let Ok(text) = fs::read(folder.join(name)) else { return T::default() };
    serde_json::from_slice(&text).unwrap_or_else(|error| {
        error!("{name} can't be read, so it begins anew: {error}");
        T::default()
    })
}

/// The old file stays until the new one is complete, as a phone may end the app at any moment.
pub fn save<T: Serialize>(folder: &Path, name: &str, what: &T) -> Result<(), String> {
    let next = folder.join(format!("{name}.new"));
    let written = serde_json::to_vec_pretty(what).map_err(Into::into).and_then(|text| {
        let mut file = private(&next)?;
        file.write_all(&text)?;
        file.sync_all()?;
        fs::rename(&next, folder.join(name))
    });
    written.map_err(|error| {
        error!("couldn't save {name}: {error}");
        "This phone couldn’t save it. Check that it has room.".into()
    })
}

pub fn saver<T: Serialize>(folder: &Path, name: &'static str) -> Save<T> {
    let folder = folder.to_path_buf();
    Box::new(move |what| save(&folder, name, what))
}

/// A new file that only this user can read, which matters where the app is tried out on a computer.
fn private(path: &Path) -> std::io::Result<File> {
    let mut options = File::options();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

// MARK: Secrets

/// This phone's keys. Without any it's the first start, or they went along with a new phone's backup but can't be read there.
/// It gets new ones then, and each home asks to join again.
pub fn secrets(folder: &Path) -> HomesSecrets {
    let found = safe::read(folder).and_then(|text| {
        let secrets = text.map(|text| serde_json::from_str(&text));
        // What's wrong with them could have a part of them in it.
        secrets.transpose().map_err(|_| "they aren't keys".into())
    });
    match found {
        Ok(Some(secrets)) => return secrets,
        Ok(None) => {}
        Err(error) => warn!("the keys of this phone can't be read, so it gets new ones: {error}"),
    }
    let secrets = HomesSecrets::default();
    // Without this the home wouldn't know the phone after its next start. The user can still go on now.
    _ = save_secrets(folder, &secrets);
    secrets
}

pub fn save_secrets(folder: &Path, secrets: &HomesSecrets) -> Result<(), String> {
    let text = serde_json::to_string(secrets).map_err(|_| "The keys can’t be written.")?;
    safe::write(folder, &text).map_err(|error| {
        error!("couldn't save the keys of this phone: {error}");
        "This phone couldn’t save its keys.".into()
    })
}

/// The Keychain, or a file that a key in Android's Keystore encrypts.
#[cfg(mobile)]
mod safe {
    use std::{collections::HashMap, path::Path};

    use keyring_core::{Entry, Error, api::CredentialStoreApi};

    fn entry() -> Result<Entry, Error> {
        #[cfg(target_os = "android")]
        let (store, how) = (android_native_keyring_store::Store::new()?, HashMap::new());
        // They stay on this phone, and can be read while it's locked, as the link may have to come back then.
        #[cfg(target_os = "ios")]
        let (store, how) = (
            apple_native_keyring_store::protected::Store::new()?,
            HashMap::from([("access-policy", "after-first-unlock-this-device-only")]),
        );
        store.build("dev.guccibot.phone", "device", Some(&how))
    }

    pub fn read(_: &Path) -> Result<Option<String>, String> {
        match entry().and_then(|entry| entry.get_password()) {
            Ok(text) => Ok(Some(text)),
            Err(Error::NoEntry) => Ok(None),
            Err(error) => Err(why(error)),
        }
    }

    pub fn write(_: &Path, text: &str) -> Result<(), String> {
        entry().and_then(|entry| entry.set_password(text)).map_err(why)
    }

    /// Two of the errors have the secret in them.
    fn why(error: Error) -> String {
        match error {
            Error::BadEncoding(_) | Error::BadDataFormat(..) => "they came back broken".into(),
            error => error.to_string(),
        }
    }
}

/// Only for trying the app out on a computer.
#[cfg(desktop)]
mod safe {
    use std::{
        fs,
        io::{ErrorKind, Write},
        path::Path,
    };

    const FILE: &str = "keys.json";

    pub fn read(folder: &Path) -> Result<Option<String>, String> {
        match fs::read_to_string(folder.join(FILE)) {
            Ok(text) => Ok(Some(text)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }

    pub fn write(folder: &Path, text: &str) -> Result<(), String> {
        super::private(&folder.join(FILE)).and_then(|mut file| file.write_all(text.as_bytes())).map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use guccibot_homes::HomesFile;

    use super::*;

    #[test]
    fn settings_come_back() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(read::<Settings>(folder.path(), SETTINGS), Settings::default());
        save(folder.path(), SETTINGS, &Settings { theme: Theme::Dark }).unwrap();
        assert_eq!(read::<Settings>(folder.path(), SETTINGS).theme, Theme::Dark);
        assert!(!folder.path().join("phone.json.new").exists());
    }

    #[test]
    fn a_broken_file_begins_anew() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join(HOMES), "{\"homes\": [").unwrap();
        assert_eq!(read::<HomesFile>(folder.path(), HOMES), HomesFile::default());
    }

    #[test]
    fn what_cant_be_saved_is_said() {
        let folder = tempfile::tempdir().unwrap();
        assert!(save(&folder.path().join("gone"), SETTINGS, &Settings::default()).is_err());
    }

    #[test]
    fn the_phone_stays_the_same_one() {
        let folder = tempfile::tempdir().unwrap();
        let first = secrets(folder.path());
        assert_eq!(secrets(folder.path()).keys.public(), first.keys.public());
        fs::write(folder.path().join("keys.json"), "nonsense").unwrap();
        let new = secrets(folder.path());
        assert_ne!(new.keys.public(), first.keys.public());
        assert_eq!(secrets(folder.path()).keys.public(), new.keys.public());
    }

    #[cfg(unix)]
    #[test]
    fn nobody_else_reads_the_files() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        secrets(folder.path());
        save(folder.path(), HOMES, &HomesFile::default()).unwrap();
        for name in ["keys.json", HOMES] {
            assert_eq!(fs::metadata(folder.path().join(name)).unwrap().permissions().mode() & 0o777, 0o600, "{name}");
        }
    }
}
