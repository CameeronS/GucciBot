//! What `guccibot-homes` has this computer remember: its keys and tokens where the system keeps secrets, and the rest in
//! files next to settings.json. The app and the server both keep it here.

use std::{
    fs, io,
    path::Path,
    sync::{Arc, Mutex},
};

use guccibot_core::place::COMPUTER;
use guccibot_homes::{HomesFile, HomesSecrets, HostFile, HostSecrets, Outcome, Save, link::Relay};
use jiff::Timestamp;
use serde::{Serialize, de::DeserializeOwned};

use crate::{
    bot::write_whole,
    stand_in,
    vault::{System, Vault},
};

const PROBLEM: &str = "Couldn’t reach the keys for your other devices. Restart GucciBot and try again.";

pub struct Kept<F, S> {
    pub file: F,
    pub secrets: S,
    pub save_file: Save<F>,
    pub save_secrets: Save<S>,
}

/// This computer as a home.
pub fn host(folder: &Path) -> Kept<HostFile, HostSecrets> {
    host_in(folder, system("host"))
}

fn host_in(folder: &Path, store: Arc<dyn Vault>) -> Kept<HostFile, HostSecrets> {
    let mut kept: Kept<HostFile, HostSecrets> = open(folder, "host", store);
    if kept.file == HostFile::default() {
        // The keys can be out of reach, and nobody connects without them. The devices stay known, or their seats would be
        // forgotten.
        kept.file = HostFile { is_shared: false, ..read(&folder.join("host.json")) };
    }
    kept
}

/// The homes that this computer knows.
pub fn homes(folder: &Path) -> Kept<HomesFile, HomesSecrets> {
    open(folder, "homes", system("homes"))
}

/// Where a typed code is looked for: the relay of the user's own in `GUCCIBOT_RELAY`, or else the usual one.
pub fn relay() -> Option<Relay> {
    let own = std::env::var("GUCCIBOT_RELAY").ok().filter(|address| !address.trim().is_empty());
    let Some(own) = own else { return Relay::standard() };
    own.trim().parse().inspect_err(|error| log::warn!("GUCCIBOT_RELAY can't be used: {error}")).ok()
}

/// What this computer is called on the user's other devices, until they give it another name there.
pub fn name() -> String {
    if let Some(name) = stand_in::computer() {
        return name;
    }
    #[cfg(target_os = "macos")]
    let name = {
        use core_foundation::{
            base::TCFType,
            string::{CFString, CFStringRef},
        };
        #[link(name = "SystemConfiguration", kind = "framework")]
        unsafe extern "C" {
            fn SCDynamicStoreCopyComputerName(store: *const std::ffi::c_void, encoding: *mut u32) -> CFStringRef;
        }
        // The one in Settings, such as "Ada's MacBook Air".
        let name = unsafe { SCDynamicStoreCopyComputerName(std::ptr::null(), std::ptr::null_mut()) };
        (!name.is_null()).then(|| unsafe { CFString::wrap_under_create_rule(name) }.to_string())
    };
    #[cfg(windows)]
    let name = std::env::var("COMPUTERNAME").ok();
    #[cfg(not(any(windows, target_os = "macos")))]
    let name = fs::read_to_string("/proc/sys/kernel/hostname").ok();
    let name = name.map(|name| name.trim().to_string()).filter(|name| !name.is_empty());
    name.unwrap_or_else(|| format!("My {COMPUTER}"))
}

fn system(name: &str) -> Arc<dyn Vault> {
    Arc::new(System { service: stand_in::secret(name), account: "keys", problem: PROBLEM })
}

/// New keys are only saved along with the first thing in the file, so whoever never joins anything has none in the store.
fn open<F, S>(folder: &Path, name: &str, store: Arc<dyn Vault>) -> Kept<F, S>
where
    F: Default + Serialize + DeserializeOwned + 'static,
    S: Default + Serialize + DeserializeOwned + 'static,
{
    let secrets: S = match store.read().map(|saved| Some(saved).filter(|saved| !saved.is_empty())) {
        Ok(Some(saved)) => match serde_json::from_slice(&saved) {
            Ok(secrets) => secrets,
            Err(_) => return out_of_order(name, "what's saved can't be read"),
        },
        Ok(None) => {
            let secrets = S::default();
            let first = serde_json::to_vec(&secrets).ok();
            return whole(folder, name, store, secrets, first);
        }
        Err(why) => return out_of_order(name, why),
    };
    whole(folder, name, store, secrets, None)
}

/// `first` is what still has to be saved.
fn whole<F, S>(folder: &Path, name: &str, store: Arc<dyn Vault>, secrets: S, first: Option<Vec<u8>>) -> Kept<F, S>
where
    F: Default + Serialize + DeserializeOwned + 'static,
    S: Serialize + 'static,
{
    let path = folder.join(format!("{name}.json"));
    let file = read(&path);
    let first = Arc::new(Mutex::new(first));
    let (also_first, also_store) = (first.clone(), store.clone());
    Kept {
        file,
        secrets,
        save_file: Box::new(move |file| {
            let mut first = also_first.lock().unwrap();
            if let Some(secrets) = &*first {
                also_store.write(secrets)?;
                *first = None;
            }
            let data = serde_json::to_vec_pretty(file).map_err(|error| error.to_string())?;
            write_whole(&path, &data).map_err(|error| format!("Couldn’t save that: {error}"))
        }),
        save_secrets: Box::new(move |secrets| {
            let mut first = first.lock().unwrap();
            store.write(&serde_json::to_vec(secrets).map_err(|error| error.to_string())?)?;
            *first = None;
            Ok(())
        }),
    }
}

/// Goes on without them. Nothing is saved, or it would take the place of what may be there again after a restart.
fn out_of_order<F: Default + 'static, S: Default + 'static>(name: &str, why: &str) -> Kept<F, S> {
    log::warn!("The keys in {name} are out of reach: {why}");
    fn fail<T>(_: &T) -> Outcome<()> {
        Err(PROBLEM.into())
    }
    Kept { file: F::default(), secrets: S::default(), save_file: Box::new(fail), save_secrets: Box::new(fail) }
}

/// What can't be read is kept under another name, as with settings.json.
fn read<F: Default + DeserializeOwned>(path: &Path) -> F {
    let data = match fs::read(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return F::default(),
        data => data.unwrap_or_default(),
    };
    serde_json::from_slice(&data).unwrap_or_else(|error| {
        log::warn!("{} can't be read: {error}", path.display());
        _ = fs::rename(path, path.with_extension(format!("broken-{}.json", Timestamp::now().as_millisecond())));
        F::default()
    })
}

#[cfg(test)]
mod tests {
    use guccibot_homes::link::{Guest, HomeRecord, Keys, Platform};

    use super::*;

    #[derive(Default)]
    struct Safe {
        kept: Mutex<Vec<u8>>,
        is_locked: Mutex<bool>,
    }

    impl Safe {
        fn check(&self) -> Result<(), &'static str> {
            if *self.is_locked.lock().unwrap() { Err("locked") } else { Ok(()) }
        }
    }

    impl Vault for Safe {
        fn read(&self) -> Result<Vec<u8>, &'static str> {
            self.check().map(|()| self.kept.lock().unwrap().clone())
        }

        fn write(&self, key: &[u8]) -> Result<(), &'static str> {
            self.check()?;
            *self.kept.lock().unwrap() = key.into();
            Ok(())
        }

        fn delete(&self) -> Result<(), &'static str> {
            unreachable!()
        }
    }

    fn at(folder: &Path, safe: &Arc<Safe>) -> Kept<HostFile, HostSecrets> {
        host_in(folder, safe.clone())
    }

    #[test]
    fn the_keys_come_back_and_are_only_saved_once_theyre_used() {
        let (folder, safe) = (tempfile::tempdir().unwrap(), Arc::<Safe>::default());
        let first = at(folder.path(), &safe);
        assert!(safe.kept.lock().unwrap().is_empty() && !first.file.is_shared);
        (first.save_file)(&HostFile { is_shared: true, ..Default::default() }).unwrap();
        let again = at(folder.path(), &safe);
        assert!(again.file.is_shared);
        assert_eq!(again.secrets.keys.home_id(), first.secrets.keys.home_id());
        // The file has no key in it.
        let text = fs::read_to_string(folder.path().join("host.json")).unwrap();
        assert!(!text.contains(first.secrets.keys.to_secret().as_str()) && text.contains("isShared"), "{text}");
    }

    #[test]
    fn keys_out_of_reach_are_never_replaced() {
        let (folder, safe) = (tempfile::tempdir().unwrap(), Arc::<Safe>::default());
        let first = at(folder.path(), &safe);
        let device =
            Guest { id: Keys::new().public(), name: "Laptop".into(), platform: Platform::Mac, last_seen: Timestamp::UNIX_EPOCH };
        let record = HomeRecord { devices: vec![device], ..Default::default() };
        (first.save_file)(&HostFile { is_shared: true, record: record.clone(), ..Default::default() }).unwrap();
        let (kept, text) = (safe.kept.lock().unwrap().clone(), fs::read(folder.path().join("host.json")).unwrap());
        *safe.is_locked.lock().unwrap() = true;
        let without = at(folder.path(), &safe);
        *safe.is_locked.lock().unwrap() = false;
        assert!(!without.file.is_shared);
        assert_eq!(without.file.record, record, "or the seats of its devices would be forgotten");
        assert_eq!((without.save_file)(&HostFile::default()), Err(PROBLEM.into()));
        assert_eq!((without.save_secrets)(&HostSecrets::default()), Err(PROBLEM.into()));
        assert_eq!((safe.kept.lock().unwrap().clone(), fs::read(folder.path().join("host.json")).unwrap()), (kept, text));
        assert_eq!(at(folder.path(), &safe).secrets.keys.home_id(), first.secrets.keys.home_id());
    }

    #[test]
    fn this_computer_has_a_name() {
        let name = name();
        assert!(!name.is_empty() && name.trim() == name, "{name:?}");
    }

    #[test]
    fn a_broken_file_is_put_aside() {
        let (folder, safe) = (tempfile::tempdir().unwrap(), Arc::<Safe>::default());
        fs::write(folder.path().join("host.json"), "{ half").unwrap();
        assert_eq!(at(folder.path(), &safe).file, HostFile::default());
        let left: Vec<_> = fs::read_dir(folder.path()).unwrap().flatten().map(|it| it.file_name()).collect();
        assert!(left.len() == 1 && left[0].to_string_lossy().starts_with("host.broken-"), "{left:?}");
    }
}
