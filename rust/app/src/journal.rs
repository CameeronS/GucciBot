//! What happened in the app, in `logs/guccibot.log` in its folder, for finding out later why it closed or went wrong.
//!
//! A line is written with `log::info!` and the like. Never log what the user or a bot says, a bot's job or a key: people
//! send these files along with a bug report.
//!
//! While the app runs there's also `running.json`. It's removed when the app closes the usual way, so finding one at the
//! start means the last run crashed or was killed.

use std::{
    backtrace::Backtrace,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    panic,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    thread,
    time::{Duration, SystemTime},
};

use guccibot_core::place;
use jiff::{Timestamp, ZonedDateTime, tz::TimeZone};
use log::{Level, LevelFilter, Log, Metadata, Record, error, info, warn};
use serde::{Deserialize, Serialize};
use tauri::AppHandle;

/// When a file is this big, the next one begins. All of them together stay under 10 MB.
const FULL: u64 = 2_000_000;
const OLD_FILES: usize = 4;

/// How often the app notes that it's still alive.
const PULSE: Duration = Duration::from_secs(60);

pub fn folder() -> PathBuf {
    place::support().join("logs")
}

struct Journal {
    folder: PathBuf,
    /// With its size. None until the first line, and after a line couldn't be written.
    file: Mutex<Option<(File, u64)>>,
}

impl Journal {
    fn new(folder: PathBuf) -> Self {
        Self { folder, file: Mutex::default() }
    }

    /// The current file, or an older one, counting back from 1.
    fn path(&self, age: usize) -> PathBuf {
        self.folder.join(if age == 0 { "guccibot.log".into() } else { format!("guccibot.{age}.log") })
    }

    fn write(&self, line: &str) -> io::Result<()> {
        // A panic while writing doesn't make the file any worse.
        let mut open = self.file.lock().unwrap_or_else(|it| it.into_inner());
        let (mut file, size) = match open.take() {
            Some((file, size)) if size < FULL => (file, size),
            full => {
                drop(full);
                self.open()?
            }
        };
        file.write_all(line.as_bytes())?;
        *open = Some((file, size + line.len() as u64));
        Ok(())
    }

    fn open(&self) -> io::Result<(File, u64)> {
        fs::create_dir_all(&self.folder)?;
        if fs::metadata(self.path(0)).is_ok_and(|it| it.len() >= FULL) {
            for age in (0..OLD_FILES).rev() {
                _ = fs::rename(self.path(age), self.path(age + 1));
            }
        }
        let file = OpenOptions::new().create(true).append(true).open(self.path(0))?;
        let size = file.metadata()?.len();
        Ok((file, size))
    }
}

impl Log for Journal {
    /// From the libraries only what went wrong.
    fn enabled(&self, about: &Metadata) -> bool {
        about.level() <= if about.target().starts_with("guccibot") { Level::Info } else { Level::Warn }
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = written(&ZonedDateTime::now(), record.level(), thread::current().name(), &record.args().to_string());
        if cfg!(debug_assertions) {
            eprint!("{line}");
        }
        // There's nowhere left to say that this failed.
        _ = self.write(&line);
    }

    fn flush(&self) {}
}

/// One line, with any further ones set in, so every line that isn't begins with its time.
fn written(at: &ZonedDateTime, level: Level, thread: Option<&str>, what: &str) -> String {
    let what = what.trim_end().replace('\n', "\n    ");
    format!("{} {level:5} [{}] {what}\n", at.strftime("%Y-%m-%d %H:%M:%S%.3f %:z"), thread.unwrap_or("-"))
}

/// Writes down everything from here on, also what panics.
pub fn start() {
    if log::set_logger(Box::leak(Box::new(Journal::new(folder())))).is_err() {
        return;
    }
    log::set_max_level(LevelFilter::Info);
    let usual = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        error!("{info}\n{}", Backtrace::force_capture());
        usual(info);
    }));
}

// MARK: Runs

/// A run of the app that hasn't ended, as far as anyone knows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Run {
    version: String,
    pid: u32,
    started: Timestamp,
}

#[derive(Debug, PartialEq)]
enum Last {
    /// Closed the usual way, or there was none.
    Fine,
    /// The whole computer went down, so it says nothing about GucciBot.
    ComputerStopped(Run),
    Died {
        run: Run,
        last_seen: Timestamp,
    },
}

/// Why the app is about to close, if anyone said.
static CAUSE: Mutex<Option<String>> = Mutex::new(None);

fn marker(folder: &Path) -> PathBuf {
    folder.join("running.json")
}

/// How the last run ended. `booted` is when the computer started.
fn last(folder: &Path, booted: Option<Timestamp>) -> Last {
    let marker = marker(folder);
    let Some(run) = fs::read(&marker).ok().and_then(|it| serde_json::from_slice::<Run>(&it).ok()) else { return Last::Fine };
    if booted.is_some_and(|booted| booted > run.started) {
        return Last::ComputerStopped(run);
    }
    let seen = fs::metadata(&marker).and_then(|it| it.modified()).ok().and_then(|it| Timestamp::try_from(it).ok());
    Last::Died { last_seen: seen.unwrap_or(run.started), run }
}

/// Notes that the app runs now. Returns what to tell the user about the last time, if anything.
pub fn begin(app: &AppHandle) -> Option<&'static str> {
    let (folder, run) = (folder(), Run { version: version(app), pid: std::process::id(), started: Timestamp::now() });
    let kind = if cfg!(debug_assertions) { " (development)" } else { "" };
    info!("GucciBot {}{kind} starts on {} {}, process {}", run.version, system(), std::env::consts::ARCH, run.pid);
    let last = last(&folder, booted());
    let noted = fs::create_dir_all(&folder).and_then(|()| fs::write(marker(&folder), serde_json::to_vec(&run)?));
    if let Err(error) = noted {
        warn!("GucciBot couldn't note that it's running: {error}");
    }
    let app = app.clone();
    let beat = move || {
        loop {
            thread::sleep(PULSE);
            // From the main thread, so it also stops when the windows hang.
            _ = app.run_on_main_thread(|| still_alive(&self::folder()));
        }
    };
    _ = thread::Builder::new().name("pulse".into()).spawn(beat);
    match last {
        Last::Fine => None,
        Last::ComputerStopped(run) => {
            warn!("The computer stopped while GucciBot {} was open, started {}", run.version, local(run.started));
            None
        }
        Last::Died { run, last_seen } => {
            error!(
                "GucciBot {} closed unexpectedly the last time. It was process {}, started {} and last seen {}. {}",
                run.version,
                run.pid,
                local(run.started),
                local(last_seen),
                crash_report(run.started)
            );
            Some("GucciBot closed unexpectedly last time. To see what happened, open the logs in Settings.")
        }
    }
}

fn still_alive(folder: &Path) {
    // Never makes the file, which may be gone because the app is closing.
    if let Ok(file) = OpenOptions::new().write(true).open(marker(folder)) {
        _ = file.set_modified(SystemTime::now());
    }
}

/// Says why the app is about to close. The first one counts, as the rest follows from it.
pub fn closing(why: impl Into<String>) {
    CAUSE.lock().unwrap().get_or_insert(why.into());
}

/// The app closes now, the usual way.
pub fn end() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        let why = CAUSE.lock().unwrap().take();
        info!("GucciBot closes: {}", why.as_deref().unwrap_or("the system told it to, without saying why"));
        if let Err(error) = fs::remove_file(marker(&folder())) {
            warn!("GucciBot couldn't note that it closed: {error}");
        }
    });
}

/// Closes the app properly when another program tells it to with a signal, as `pkill` does.
#[cfg(unix)]
pub fn heed_signals(app: &AppHandle) {
    use tokio::signal::unix::{SignalKind, signal};
    for (name, kind) in
        [("SIGTERM", SignalKind::terminate()), ("SIGINT", SignalKind::interrupt()), ("SIGHUP", SignalKind::hangup())]
    {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let Ok(mut signals) = signal(kind) else { return };
            if signals.recv().await.is_some() {
                closing(format!("another program sent {name}, as pkill does"));
                crate::menus::choose(&app, "quit");
            }
        });
    }
}

fn version(app: &AppHandle) -> String {
    app.package_info().version.to_string()
}

fn local(time: Timestamp) -> String {
    time.to_zoned_datetime(TimeZone::system()).strftime("%Y-%m-%d %H:%M:%S").to_string()
}

#[cfg(not(target_os = "macos"))]
fn crash_report(_: Timestamp) -> String {
    "Anything it wrote before that is above".into()
}

/// What macOS wrote about it, which it only does for a crash.
#[cfg(target_os = "macos")]
fn crash_report(since: Timestamp) -> String {
    let folder = place::home().join("Library/Logs/DiagnosticReports");
    match SystemTime::try_from(since).ok().and_then(|since| newest_report(&folder, since)) {
        Some(report) => format!("It crashed, and macOS's report is {}", report.display()),
        None => format!("There's no crash report in {}, so it was probably killed", folder.display()),
    }
}

#[cfg(any(target_os = "macos", test))]
fn newest_report(folder: &Path, since: SystemTime) -> Option<PathBuf> {
    let reports = fs::read_dir(folder).ok()?.flatten().filter(|it| {
        let name = it.file_name().to_string_lossy().to_lowercase();
        name.starts_with("guccibot-") && name.ends_with(".ips")
    });
    let dated = reports.filter_map(|it| Some((it.metadata().ok()?.modified().ok()?, it.path())));
    dated.filter(|(at, _)| *at >= since).max().map(|(_, path)| path)
}

// MARK: The system

#[cfg(target_os = "macos")]
fn system() -> String {
    format!("macOS {}", objc2_foundation::NSProcessInfo::processInfo().operatingSystemVersionString())
}

#[cfg(not(target_os = "macos"))]
fn system() -> &'static str {
    std::env::consts::OS
}

/// When the computer started.
#[cfg(target_os = "macos")]
fn booted() -> Option<Timestamp> {
    let mut time = libc::timeval { tv_sec: 0, tv_usec: 0 };
    let mut size = size_of_val(&time);
    let into = (&raw mut time).cast();
    let failed = unsafe { libc::sysctlbyname(c"kern.boottime".as_ptr(), into, &mut size, std::ptr::null_mut(), 0) };
    (failed == 0).then(|| Timestamp::from_second(time.tv_sec).ok())?
}

#[cfg(windows)]
fn booted() -> Option<Timestamp> {
    let up = unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() };
    Timestamp::now().checked_sub(Duration::from_millis(up)).ok()
}

#[cfg(not(any(target_os = "macos", windows)))]
fn booted() -> Option<Timestamp> {
    None
}

/// Has macOS say who tells the app to quit. It only knows while it asks whether the app agrees, which tao doesn't
/// listen for: by the time tao hears that the app closes, that's forgotten.
///
/// Quit in the Dock or the app switcher, which is the Dock's too, leaves the bots running. Anything else ends the app,
/// such as logging out, which would stop if the app refused.
#[cfg(target_os = "macos")]
pub fn heed_quitting(app: &AppHandle) {
    use objc2::{class, ffi, msg_send, rc::Retained, runtime::*, sel};
    static APP: OnceLock<AppHandle> = OnceLock::new();
    _ = APP.set(app.clone());
    extern "C-unwind" fn should_terminate(_: &AnyObject, _: Sel, _: &AnyObject) -> usize {
        let sender = sender();
        if let Some(app) = APP.get()
            && !crate::windows::is_in_background()
            && sender.and_then(program).is_some_and(|(name, _)| name == "Dock")
        {
            // Once macOS has its answer.
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let to = app.clone();
                app.run_on_main_thread(move || crate::windows::go_to_background(&to))
            });
            return 0; // NSTerminateCancel
        }
        if let Some(pid) = sender {
            closing(asked_by(pid));
        }
        1 // NSTerminateNow
    }
    type Method = extern "C-unwind" fn(&AnyObject, Sel, &AnyObject) -> usize;
    // SAFETY: The method has the type that its name and encoding promise, and is only added if there's none yet.
    let added = unsafe {
        let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
        let delegate: Option<Retained<AnyObject>> = msg_send![&app, delegate];
        delegate.is_some_and(|it| {
            let class = std::ptr::from_ref(it.class()).cast_mut();
            let method = std::mem::transmute::<Method, Imp>(should_terminate);
            ffi::class_addMethod(class, sel!(applicationShouldTerminate:), method, c"Q@:@".as_ptr()).as_bool()
        })
    };
    if !added {
        warn!("GucciBot won't know which program tells it to quit");
    }
}

/// The process that tells the app to quit. Only while macOS asks whether the app agrees.
#[cfg(target_os = "macos")]
fn sender() -> Option<i32> {
    use objc2::{msg_send, rc::Retained};
    use objc2_foundation::{NSAppleEventDescriptor, NSAppleEventManager};
    /// `keySenderPIDAttr`
    const SENDER: u32 = u32::from_be_bytes(*b"spid");
    let event = NSAppleEventManager::sharedAppleEventManager().currentAppleEvent()?;
    let sender: Option<Retained<NSAppleEventDescriptor>> = unsafe { msg_send![&event, attributeDescriptorForKeyword: SENDER] };
    Some(sender?.int32Value())
}

/// The program that tells the app to quit, and what started that one.
#[cfg(target_os = "macos")]
fn asked_by(mut pid: i32) -> String {
    let mut programs = vec![];
    // Up to the one the system itself started.
    while pid > 1 && programs.len() < 8 {
        let Some((name, parent)) = program(pid) else { break };
        programs.push(format!("{name} ({pid})"));
        pid = parent;
    }
    match programs.is_empty() {
        true => format!("process {pid} asked it to quit"),
        false => format!("asked to quit by {}", programs.join(", started by ")),
    }
}

/// Its name and what started it.
#[cfg(target_os = "macos")]
fn program(pid: i32) -> Option<(String, i32)> {
    let mut about: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = size_of_val(&about) as i32;
    let got = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut about).cast(), size) };
    if got != size {
        return None;
    }
    let name = |text: &[libc::c_char]| {
        let text: Vec<u8> = text.iter().map(|it| *it as u8).take_while(|it| *it != 0).collect();
        String::from_utf8_lossy(&text).into_owned()
    };
    let long = name(&about.pbi_name);
    Some((if long.is_empty() { name(&about.pbi_comm) } else { long }, about.pbi_ppid as i32))
}

#[cfg(test)]
mod tests {
    use jiff::{SignedDuration, civil::date};
    use tempfile::tempdir;

    use super::*;

    fn run(started: Timestamp) -> Run {
        Run { version: "1.2.3".into(), pid: 42, started }
    }

    #[test]
    fn every_line_says_when_and_where() {
        let at = TimeZone::UTC.to_zoned_datetime(date(2026, 12, 19).at(18, 31, 6, 577_000_000)).unwrap();
        let line = written(&at, Level::Warn, Some("bots"), "It broke\nhere\n");
        assert_eq!(line, "2026-12-19 18:31:06.577 +00:00 WARN  [bots] It broke\n    here\n");
    }

    #[test]
    fn it_never_fills_the_disk() {
        let folder = tempdir().unwrap();
        let journal = Journal::new(folder.path().join("logs"));
        let line = format!("{}\n", "x".repeat(499_999));
        for _ in 0..40 {
            journal.write(&line).unwrap();
        }
        let mut files: Vec<_> = fs::read_dir(&journal.folder).unwrap().map(|it| it.unwrap()).collect();
        files.sort_by_key(|it| it.file_name());
        let names: Vec<_> = files.iter().map(|it| it.file_name().into_string().unwrap()).collect();
        assert_eq!(names, ["guccibot.1.log", "guccibot.2.log", "guccibot.3.log", "guccibot.4.log", "guccibot.log"]);
        assert!(files.iter().all(|it| it.metadata().unwrap().len() <= FULL));
    }

    #[test]
    fn it_goes_on_in_the_same_file_after_a_restart() {
        let folder = tempdir().unwrap();
        for line in ["one\n", "two\n"] {
            Journal::new(folder.path().into()).write(line).unwrap();
        }
        assert_eq!(fs::read_to_string(folder.path().join("guccibot.log")).unwrap(), "one\ntwo\n");
    }

    #[test]
    fn only_a_run_that_never_closed_is_unexpected() {
        let folder = tempdir().unwrap();
        let now = Timestamp::now();
        let ago = |hours| now - SignedDuration::from_hours(hours);
        assert_eq!(last(folder.path(), None), Last::Fine);

        fs::write(marker(folder.path()), serde_json::to_vec(&run(ago(2))).unwrap()).unwrap();
        for booted in [None, Some(ago(3))] {
            let Last::Died { run: died, last_seen } = last(folder.path(), booted) else { panic!("it never closed") };
            assert_eq!(died, run(ago(2)));
            assert!(last_seen.duration_since(now).abs() < SignedDuration::from_secs(10));
        }
        // The power went out.
        assert_eq!(last(folder.path(), Some(ago(1))), Last::ComputerStopped(run(ago(2))));

        fs::remove_file(marker(folder.path())).unwrap();
        assert_eq!(last(folder.path(), Some(ago(3))), Last::Fine);
    }

    #[test]
    fn a_sign_of_life_never_marks_a_closed_app_as_running() {
        let folder = tempdir().unwrap();
        still_alive(folder.path());
        assert!(!marker(folder.path()).exists());

        fs::write(marker(folder.path()), serde_json::to_vec(&run(Timestamp::now())).unwrap()).unwrap();
        let old = SystemTime::now() - Duration::from_secs(3_600);
        OpenOptions::new().write(true).open(marker(folder.path())).unwrap().set_modified(old).unwrap();
        still_alive(folder.path());
        assert!(fs::metadata(marker(folder.path())).unwrap().modified().unwrap() > old + Duration::from_secs(3_000));
    }

    #[test]
    fn it_finds_the_report_of_this_crash() {
        let folder = tempdir().unwrap();
        let now = SystemTime::now();
        let report = |name: &str, hours_ago: u64| {
            let file = File::create(folder.path().join(name)).unwrap();
            file.set_modified(now - Duration::from_secs(hours_ago * 3_600)).unwrap();
        };
        let found = || newest_report(folder.path(), now - Duration::from_secs(3 * 3_600));
        report("GucciBot-old.ips", 5);
        report("Safari-new.ips", 1);
        assert_eq!(found(), None);
        report("GucciBot-first.ips", 2);
        report("GucciBot-second.ips", 1);
        assert_eq!(found(), Some(folder.path().join("GucciBot-second.ips")));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn it_knows_who_started_a_program() {
        let (name, parent) = program(std::process::id() as i32).unwrap();
        assert!(name.starts_with("guccibot"), "{name}");
        assert_eq!(parent, unsafe { libc::getppid() });
        assert!(booted().unwrap() < Timestamp::now());
        assert_eq!(sender(), None);
    }
}
