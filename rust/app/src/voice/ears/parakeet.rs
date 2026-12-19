//! Moves Windows from the Parakeet it had to the one in `models::parakeet`, without anyone waiting for it: hears
//! with the old one while the new one downloads, and changes over once the new one has heard something. Only then
//! is the old one deleted.

use std::{
    fs,
    path::Path,
    sync::{Arc, PoisonError, RwLock, Weak},
    thread,
    time::Duration,
};

use crate::voice::{
    Ears, Progress, Sense,
    models::{self, Archive, OLD_PARAKEET},
};

/// Opens a Parakeet folder as ears that have heard something once already.
pub type Open = Arc<dyn Fn(&Path) -> Result<Arc<dyn Ears>, String> + Send + Sync>;

/// Ears with the newest Parakeet there is. When only the old one is there, hears with that at once, and changes
/// over when the new one has downloaded. When that fails, as without internet or room on the disk, tries again
/// after `retry`, and says nothing.
pub fn hear(
    models: &Path, archive: Archive, open: Open, progress: &dyn Fn(Progress), retry: Duration,
) -> Result<Arc<dyn Ears>, String> {
    let (new, old) = (models.join(archive.folder), models.join(OLD_PARAKEET));
    if models::is_ready(models, &archive) {
        return match open(&new) {
            Ok(ears) => {
                forget(models);
                Ok(ears)
            }
            Err(_) if old.exists() => open(&old),
            Err(problem) => Err(problem),
        };
    }
    if old.exists()
        && let Ok(ears) = open(&old)
    {
        let swap = Arc::new(Swap(RwLock::new(ears)));
        let (models, later) = (models.to_owned(), Arc::downgrade(&swap));
        thread::spawn(move || upgrade(&models, &archive, &open, &later, retry));
        return Ok(swap);
    }
    let ears = open(&models::unpacked(models, &archive, progress)?)?;
    forget(models);
    Ok(ears)
}

/// Gets the new Parakeet, and hears with it from then on. Stays with the old one when the new one doesn't open.
fn upgrade(models: &Path, archive: &Archive, open: &Open, swap: &Weak<Swap>, retry: Duration) {
    let new = loop {
        if swap.strong_count() == 0 {
            return;
        }
        match models::unpacked(models, archive, &|_| ()) {
            Ok(new) => break new,
            Err(_) => thread::sleep(retry),
        }
    };
    if let Ok(ears) = open(&new)
        && let Some(swap) = swap.upgrade()
    {
        *swap.0.write().unwrap_or_else(PoisonError::into_inner) = ears;
        forget(models);
    }
}

/// Deletes the old Parakeet. When that doesn't work now, the next start tries again.
fn forget(models: &Path) {
    _ = fs::remove_dir_all(models.join(OLD_PARAKEET));
}

/// The ears to hear with, which can change while they're in use.
struct Swap(RwLock<Arc<dyn Ears>>);

impl Swap {
    fn now(&self) -> Arc<dyn Ears> {
        self.0.read().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl Ears for Swap {
    fn transcribe(&self, sound: &[f32]) -> Result<String, String> {
        // One that's under way finishes with the ears it started with.
        self.now().transcribe(sound)
    }

    fn sense(&self) -> Box<dyn Sense> {
        self.now().sense()
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{
            Mutex,
            atomic::{AtomicUsize, Ordering::Relaxed},
        },
        time::Instant,
    };

    use axum::{http::StatusCode, response::IntoResponse};
    use sha2::{Digest, Sha256};
    use tokio::sync::watch;

    use super::*;
    use crate::voice::models::tests::{broken_off, names, serve, tar_bz2};

    const NEW: &str = "parakeet-new";
    const RETRY: Duration = Duration::from_millis(50);

    #[derive(Clone, Copy)]
    enum Answer {
        Right,
        Wrong,
        BrokenOff,
    }

    /// Serves the new Parakeet.
    struct Server {
        address: String,
        answer: Arc<Mutex<Answer>>,
        asked: Arc<AtomicUsize>,
        /// How many requests it answers. The rest wait until it's more.
        passes: watch::Sender<usize>,
    }

    fn server(answer: Answer, passes: usize) -> Server {
        let (answer, asked, passes) = (Arc::new(Mutex::new(answer)), Arc::new(AtomicUsize::new(0)), watch::Sender::new(passes));
        let (shared, count, gate) = (answer.clone(), asked.clone(), passes.subscribe());
        let address = serve(move |path| {
            let (shared, count, mut gate) = (shared.clone(), count.clone(), gate.clone());
            async move {
                let number = count.fetch_add(1, Relaxed) + 1;
                _ = gate.wait_for(|passes| *passes >= number).await;
                if path != format!("/{NEW}.tar.bz2") {
                    return StatusCode::NOT_FOUND.into_response();
                }
                let answer = *shared.lock().unwrap();
                match answer {
                    Answer::Right => packed().into_response(),
                    Answer::Wrong => b"something else".to_vec().into_response(),
                    Answer::BrokenOff => broken_off(packed()[..10].to_vec(), packed().len()),
                }
            }
        });
        Server { address, answer, asked, passes }
    }

    fn packed() -> Vec<u8> {
        tar_bz2(&[(&format!("./{NEW}/tokens.txt"), "a b c"), (&format!("./{NEW}/test_wavs/0.wav"), "sound")])
    }

    fn archive(server: &Server, unpacked: u64) -> Archive {
        let sha256 = Sha256::digest(packed()).iter().map(|byte| format!("{byte:02x}")).collect::<String>();
        let url = format!("{}/{NEW}.tar.bz2", server.address);
        Archive { folder: NEW, url, size: packed().len() as u64, unpacked, sha256: sha256.leak() }
    }

    /// What all the made-up ears share.
    #[derive(Default)]
    struct Fakes {
        /// While it's locked, they don't finish hearing.
        hold: Mutex<()>,
        hearing: AtomicUsize,
        /// The folders they were opened with.
        opened: Mutex<Vec<String>>,
    }

    /// Ears that hear the name of their folder.
    struct Named(String, Arc<Fakes>);

    impl Ears for Named {
        fn transcribe(&self, _: &[f32]) -> Result<String, String> {
            self.1.hearing.fetch_add(1, Relaxed);
            let _held = self.1.hold.lock().unwrap();
            Ok(self.0.clone())
        }

        fn sense(&self) -> Box<dyn Sense> {
            unimplemented!()
        }
    }

    /// Opens folders with a `tokens.txt` in them, except for `broken` ones.
    fn opener(broken: &'static [&'static str], fakes: &Arc<Fakes>) -> Open {
        let fakes = fakes.clone();
        Arc::new(move |folder| {
            let name = folder.file_name().unwrap().to_string_lossy().into_owned();
            fakes.opened.lock().unwrap().push(name.clone());
            if broken.contains(&name.as_str()) || !folder.join("tokens.txt").exists() {
                return Err(format!("{name} doesn't open."));
            }
            Ok(Arc::new(Named(name, fakes.clone())))
        })
    }

    /// The old Parakeet, and what else is in the folder.
    fn with_old(models: &Path) -> Vec<String> {
        for folder in [OLD_PARAKEET, &format!("{OLD_PARAKEET}-copy"), "phonon-31m-en"] {
            fs::create_dir_all(models.join(folder)).unwrap();
            fs::write(models.join(folder).join("tokens.txt"), "a b c").unwrap();
        }
        fs::write(models.join("silero-6.2.1.onnx"), "weights").unwrap();
        names(models)
    }

    fn heard(ears: &Arc<dyn Ears>) -> String {
        ears.transcribe(&[]).unwrap()
    }

    fn until(what: &str, is_true: impl Fn() -> bool) {
        let start = Instant::now();
        while !is_true() {
            assert!(start.elapsed() < Duration::from_secs(10), "{what}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn without(names: &[String], gone: &str) -> Vec<String> {
        names.iter().filter(|it| *it != gone).cloned().collect()
    }

    fn with(names: &[String], new: &str) -> Vec<String> {
        let mut names = [names, &[new.to_string()]].concat();
        names.sort();
        names
    }

    #[test]
    fn a_new_install_gets_the_new_parakeet_and_says_how_far_it_is() {
        let (models, server, fakes) = (tempfile::tempdir().unwrap(), server(Answer::Right, usize::MAX), Arc::default());
        let archive = archive(&server, 0);
        let (size, seen) = (archive.size, Mutex::new(vec![]));
        let ears = hear(models.path(), archive, opener(&[], &fakes), &|it| seen.lock().unwrap().push(it), RETRY).unwrap();
        assert_eq!(heard(&ears), NEW);
        assert_eq!(seen.lock().unwrap().last(), Some(&Progress { part: 1.0, bytes: Some(size) }));
        assert_eq!(names(models.path()), [NEW]);
        assert_eq!(names(&models.path().join(NEW)), ["tokens.txt"]);
    }

    #[test]
    fn hears_with_the_old_parakeet_until_the_new_one_is_there_and_then_deletes_only_the_old_one() {
        let (models, server, fakes) = (tempfile::tempdir().unwrap(), server(Answer::Right, 0), Arc::default());
        let before = with_old(models.path());
        let ears = hear(models.path(), archive(&server, 0), opener(&[], &fakes), &|_| panic!("nobody waits"), RETRY).unwrap();
        assert_eq!(heard(&ears), OLD_PARAKEET);
        server.passes.send_replace(1);
        until("the new one", || heard(&ears) == NEW);
        until("the old one is gone", || !models.path().join(OLD_PARAKEET).exists());
        assert_eq!(names(models.path()), with(&without(&before, OLD_PARAKEET), NEW));
    }

    #[test]
    fn hearing_that_is_under_way_finishes_with_the_ears_it_started_with() {
        let (models, server, fakes) = (tempfile::tempdir().unwrap(), server(Answer::Right, 0), Arc::new(Fakes::default()));
        with_old(models.path());
        let ears = hear(models.path(), archive(&server, 0), opener(&[], &fakes), &|_| (), RETRY).unwrap();
        let held = fakes.hold.lock().unwrap();
        let under_way = thread::spawn({
            let ears = ears.clone();
            move || heard(&ears)
        });
        until("it's hearing", || fakes.hearing.load(Relaxed) == 1);
        server.passes.send_replace(1);
        until("the old one is gone", || !models.path().join(OLD_PARAKEET).exists());
        drop(held);
        assert_eq!(under_way.join().unwrap(), OLD_PARAKEET);
        assert_eq!(heard(&ears), NEW);
    }

    #[test]
    fn a_wrong_or_broken_off_download_leaves_nothing_behind_and_is_tried_again_later() {
        for answer in [Answer::Wrong, Answer::BrokenOff] {
            let (models, server, fakes) = (tempfile::tempdir().unwrap(), server(answer, 1), Arc::default());
            let before = with_old(models.path());
            let ears = hear(models.path(), archive(&server, 0), opener(&[], &fakes), &|_| (), RETRY).unwrap();
            until("it tries again", || server.asked.load(Relaxed) == 2);
            assert_eq!(heard(&ears), OLD_PARAKEET);
            assert_eq!(names(models.path()), before);
            *server.answer.lock().unwrap() = Answer::Right;
            server.passes.send_replace(2);
            until("the new one", || heard(&ears) == NEW);
            until("the old one is gone", || !models.path().join(OLD_PARAKEET).exists());
        }
    }

    #[test]
    fn a_new_parakeet_that_does_not_open_leaves_the_old_one_in_place() {
        let (models, server, fakes) =
            (tempfile::tempdir().unwrap(), server(Answer::Right, usize::MAX), Arc::new(Fakes::default()));
        let before = with_old(models.path());
        let ears = hear(models.path(), archive(&server, 0), opener(&[NEW], &fakes), &|_| (), RETRY).unwrap();
        until("it tried the new one", || fakes.opened.lock().unwrap().contains(&NEW.to_string()));
        thread::sleep(RETRY * 4);
        assert_eq!((heard(&ears), server.asked.load(Relaxed)), (OLD_PARAKEET.to_string(), 1));
        assert_eq!(names(models.path()), with(&before, NEW));
        // The next start, with the new one there already.
        let ears = hear(models.path(), archive(&server, 0), opener(&[NEW], &fakes), &|_| (), RETRY).unwrap();
        assert_eq!((heard(&ears), server.asked.load(Relaxed)), (OLD_PARAKEET.to_string(), 1));
        assert_eq!(names(models.path()), with(&before, NEW));
    }

    #[test]
    fn a_new_parakeet_that_is_there_already_is_used_and_the_old_one_deleted() {
        let (models, server, fakes) = (tempfile::tempdir().unwrap(), server(Answer::Right, usize::MAX), Arc::default());
        let before = with_old(models.path());
        let _upgrading = hear(models.path(), archive(&server, 0), opener(&[], &fakes), &|_| (), RETRY).unwrap();
        until("the old one is gone", || !models.path().join(OLD_PARAKEET).exists());
        let ears = hear(models.path(), archive(&server, 0), opener(&[], &fakes), &|_| panic!("nothing to get"), RETRY).unwrap();
        assert_eq!((heard(&ears), server.asked.load(Relaxed)), (NEW.to_string(), 1));
        fs::create_dir(models.path().join(OLD_PARAKEET)).unwrap();
        hear(models.path(), archive(&server, 0), opener(&[], &fakes), &|_| (), RETRY).unwrap();
        assert_eq!(names(models.path()), with(&without(&before, OLD_PARAKEET), NEW));
    }

    #[test]
    fn an_old_parakeet_that_does_not_open_is_replaced_at_once() {
        let (models, server, fakes) = (tempfile::tempdir().unwrap(), server(Answer::Right, usize::MAX), Arc::default());
        let before = with_old(models.path());
        let seen = Mutex::new(vec![]);
        let ears =
            hear(models.path(), archive(&server, 0), opener(&[OLD_PARAKEET], &fakes), &|it| seen.lock().unwrap().push(it), RETRY);
        assert_eq!(heard(&ears.unwrap()), NEW);
        assert_eq!(seen.lock().unwrap().last().map(|it| it.part), Some(1.0));
        assert_eq!(names(models.path()), with(&without(&before, OLD_PARAKEET), NEW));
    }

    #[cfg(windows)]
    #[test]
    fn without_room_on_the_disk_nothing_is_downloaded() {
        let (models, server, fakes) = (tempfile::tempdir().unwrap(), server(Answer::Right, usize::MAX), Arc::default());
        let new_install =
            hear(models.path(), archive(&server, 1 << 60), opener(&[], &fakes), &|_| panic!("nothing to get"), RETRY);
        assert!(new_install.map(|_| ()).unwrap_err().starts_with("I need about"));
        assert!(names(models.path()).is_empty());
        let before = with_old(models.path());
        let ears = hear(models.path(), archive(&server, 1 << 60), opener(&[], &fakes), &|_| (), RETRY).unwrap();
        thread::sleep(RETRY * 4);
        assert_eq!((heard(&ears), server.asked.load(Relaxed)), (OLD_PARAKEET.to_string(), 0));
        assert_eq!(names(models.path()), before);
    }
}
