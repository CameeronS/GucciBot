//! Where the secrets are on Linux. A computer without a screen has no keyring, so they're in a file that only the user can
//! read, the way Claude Code keeps its own sign-in there. Until `keep_in` says where, they're in memory only, so a test never
//! finds a real one.

use std::{
    collections::BTreeMap,
    fs::{self, DirBuilder, File, OpenOptions},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};

use base64::{Engine, engine::general_purpose::STANDARD};

use super::{FAILED, Item};

/// The values in Base64, by service and account.
type Items = BTreeMap<String, BTreeMap<String, String>>;

static KEPT: OnceLock<Kept> = OnceLock::new();
static MEMORY: Mutex<Items> = Mutex::new(BTreeMap::new());

/// Keeps the secrets in this folder from now on. Says why not when others could read them there.
pub fn keep_in(folder: &Path) -> Result<(), String> {
    let kept = Kept::open(folder)?;
    KEPT.set(kept).map_err(|_| "The secrets have a place already.".into())
}

pub fn read(item: &Item) -> Result<Option<Vec<u8>>, &'static str> {
    let found = look(|items| items.get(&item.service)?.get(&item.account).cloned())?;
    found.map(|value| STANDARD.decode(value).map_err(|_| FAILED)).transpose()
}

pub fn exists(item: &Item) -> Result<bool, &'static str> {
    look(|items| items.get(&item.service).is_some_and(|accounts| accounts.contains_key(&item.account)))
}

pub fn write(item: &Item, value: &[u8]) -> Result<(), &'static str> {
    change(|items| _ = items.entry(item.service.clone()).or_default().insert(item.account.clone(), STANDARD.encode(value)))
}

pub fn delete(item: &Item) -> Result<(), &'static str> {
    change(|items| {
        if let Some(accounts) = items.get_mut(&item.service) {
            accounts.remove(&item.account);
        }
        items.retain(|_, accounts| !accounts.is_empty());
    })
}

pub fn accounts(service: &str) -> Result<Vec<String>, &'static str> {
    look(|items| items.get(service).into_iter().flat_map(BTreeMap::keys).cloned().collect())
}

fn look<T>(at: impl FnOnce(&Items) -> T) -> Result<T, &'static str> {
    match KEPT.get() {
        Some(kept) => kept.read().map(|items| at(&items)).map_err(|error| failure("read", &error)),
        None => Ok(at(&MEMORY.lock().unwrap())),
    }
}

fn change(with: impl FnOnce(&mut Items)) -> Result<(), &'static str> {
    match KEPT.get() {
        Some(kept) => kept.change(with).map_err(|error| failure("change", &error)),
        None => {
            with(&mut MEMORY.lock().unwrap());
            Ok(())
        }
    }
}

fn failure(operation: &str, error: &io::Error) -> &'static str {
    log::warn!("Couldn't {operation} the file with the secrets: {error}");
    FAILED
}

struct Kept {
    folder: PathBuf,
}

impl Kept {
    fn open(folder: &Path) -> Result<Self, String> {
        close_off(folder)?;
        let kept = Self { folder: folder.into() };
        let file = kept.file();
        if file.exists() {
            only_for_the_user(&file, 0o600)?;
        }
        kept.read().map_err(|error| format!("The file with your secrets, {}, can't be read: {error}", file.display()))?;
        Ok(kept)
    }

    fn file(&self) -> PathBuf {
        self.folder.join("secrets.json")
    }

    /// Never half a file, as a new one is moved into its place at once.
    fn read(&self) -> io::Result<Items> {
        match fs::read(self.file()) {
            Ok(data) => Ok(serde_json::from_slice(&data)?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Items::new()),
            Err(error) => Err(error),
        }
    }

    fn change(&self, with: impl FnOnce(&mut Items)) -> io::Result<()> {
        // One writer at a time, also from another program. The system lets go of it when a program ends, however it does.
        let turn = private(&self.folder.join("secrets.lock"))?;
        turn.lock()?;
        let before = self.read()?;
        let mut items = before.clone();
        with(&mut items);
        if items == before {
            return Ok(());
        }
        // Always the same name, so what a crash leaves behind is gone with the next change.
        let new = self.folder.join("secrets.new");
        let mut file = private(&new)?;
        file.set_len(0)?;
        file.write_all(&serde_json::to_vec(&items)?)?;
        file.sync_all()?;
        fs::rename(&new, self.file())?;
        File::open(&self.folder)?.sync_all()
    }
}

/// Opens a file that nobody else could ever read, not even while it's new.
fn private(file: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).create(true).truncate(false).mode(0o600).open(file)
}

/// Makes this folder if there's none, and lets only the user in. Says why when that can't be done.
pub fn close_off(folder: &Path) -> Result<(), String> {
    let made = DirBuilder::new().recursive(true).mode(0o700).create(folder);
    made.map_err(|error| format!("The folder {} can't be made: {error}", folder.display()))?;
    only_for_the_user(folder, 0o700)
}

fn only_for_the_user(path: &Path, mode: u32) -> Result<(), String> {
    let look = || fs::metadata(path).map_err(|error| format!("{} can't be looked at: {error}", path.display()));
    let now = look()?;
    if now.uid() != rustix::process::geteuid().as_raw() {
        return Err(format!("{} belongs to another user of this computer. Run GucciBot as that user.", path.display()));
    }
    if now.mode() & 0o077 == 0 {
        return Ok(());
    }
    // Some drives take this without doing it, such as one of a Windows computer, so it's looked at again.
    _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
    if look()?.mode() & 0o077 == 0 {
        return Ok(());
    }
    Err(format!(
        "Others on this computer can read {}, and that can't be changed. GucciBot keeps secrets there, so it won't start. \
         Its drive has to be one that knows who may read a file.",
        path.display()
    ))
}

#[cfg(test)]
mod tests {
    use std::{process::Command, thread};

    use super::*;

    fn add(kept: &Kept, account: &str, value: &str) {
        kept.change(|items| _ = items.entry("test".into()).or_default().insert(account.into(), value.into())).unwrap();
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().mode() & 0o777
    }

    #[test]
    fn a_secret_is_still_there_for_the_next_start_and_only_the_user_can_read_it() {
        let place = tempfile::tempdir().unwrap();
        let folder = place.path().join("made/secrets");
        let kept = Kept::open(&folder).unwrap();
        add(&kept, "TOKEN", "fake");
        let next = Kept::open(&folder).unwrap();
        assert_eq!(next.read().unwrap()["test"]["TOKEN"], "fake");
        assert_eq!((mode(&folder), mode(&kept.file())), (0o700, 0o600));
        assert_eq!(mode(&folder.join("secrets.lock")), 0o600);
    }

    #[test]
    fn what_others_could_read_is_closed_off_at_the_start() {
        let place = tempfile::tempdir().unwrap();
        let kept = Kept::open(place.path()).unwrap();
        add(&kept, "TOKEN", "fake");
        fs::set_permissions(place.path(), fs::Permissions::from_mode(0o755)).unwrap();
        fs::set_permissions(kept.file(), fs::Permissions::from_mode(0o644)).unwrap();
        Kept::open(place.path()).unwrap();
        assert_eq!((mode(place.path()), mode(&kept.file())), (0o700, 0o600));
    }

    #[test]
    fn a_place_of_another_user_is_refused() {
        // The tests may run as root in a container, whose own that is.
        if rustix::process::geteuid().is_root() {
            return;
        }
        let refused = Kept::open(Path::new("/usr")).err().unwrap();
        assert!(refused.contains("/usr belongs to another user"), "{refused}");
    }

    #[test]
    fn many_writers_at_once_lose_nothing() {
        let place = tempfile::tempdir().unwrap();
        thread::scope(|all| {
            for writer in 0..8 {
                let kept = Kept::open(place.path()).unwrap();
                all.spawn(move || (0..20).for_each(|it| add(&kept, &format!("{writer}-{it}"), "fake")));
            }
        });
        assert_eq!(Kept::open(place.path()).unwrap().read().unwrap()["test"].len(), 160);
    }

    #[test]
    fn what_a_crash_left_behind_does_no_harm() {
        let place = tempfile::tempdir().unwrap();
        let kept = Kept::open(place.path()).unwrap();
        add(&kept, "OLD", "fake");
        // It ended while it wrote, with more than the next one has to say.
        fs::write(place.path().join("secrets.new"), "{\"test\": {\"HALF".repeat(50)).unwrap();
        assert_eq!(kept.read().unwrap()["test"].len(), 1);
        add(&kept, "NEW", "fake");
        assert_eq!(kept.read().unwrap()["test"].keys().collect::<Vec<_>>(), ["NEW", "OLD"]);
        assert!(!place.path().join("secrets.new").exists());
    }

    #[test]
    fn a_writer_waits_for_another_program() {
        let place = tempfile::tempdir().unwrap();
        let kept = Kept::open(place.path()).unwrap();
        add(&kept, "OLD", "fake");
        let (lock, done) = (place.path().join("secrets.lock"), place.path().join("done"));
        let script = "flock \"$1\" sh -c 'echo held; sleep 0.5; touch \"$1\"' sh \"$2\"";
        let mut other = Command::new("sh");
        other.args(["-c", script, "sh"]).args([&lock, &done]).stdout(std::process::Stdio::piped());
        let mut other = other.spawn().unwrap();
        io::Read::read_exact(other.stdout.as_mut().unwrap(), &mut [0; 5]).unwrap();
        add(&kept, "NEW", "fake");
        assert!(done.exists(), "it didn't wait");
        other.wait().unwrap();
    }

    /// Otherwise the next secret would take the place of all the others.
    #[test]
    fn a_file_that_makes_no_sense_is_never_written_over() {
        let place = tempfile::tempdir().unwrap();
        let kept = Kept::open(place.path()).unwrap();
        fs::write(kept.file(), "not this").unwrap();
        assert!(kept.change(|items| _ = items.insert("test".into(), BTreeMap::new())).is_err());
        assert_eq!(fs::read(kept.file()).unwrap(), b"not this");
        assert!(Kept::open(place.path()).err().unwrap().contains("can't be read"));
    }
}
