//! The server itself: `guccibot-server run`.

use std::{
    fs::{self, File, TryLockError},
    path::Path,
    process::ExitCode,
    sync::Arc,
};

use guccibot_core::place;
use guccibot_home::vault;
use jiff::Timestamp;
use log::{Level, LevelFilter, Log, Metadata, Record};
use tokio::signal::unix::{SignalKind, signal};

use crate::{
    engine::Engine,
    link,
    socket::{self, Desk},
};

/// Tells systemd not to try again, because only the user can do something about it. See `service`.
pub const NEEDS_THE_USER: u8 = 78;

pub fn run() -> ExitCode {
    start_log();
    let folder = place::support();
    // Everything else in there comes after this, such as the chats and the socket.
    let safe = vault::close_off(&folder).and_then(|()| vault::keep_in(&folder.join("secrets")));
    if let Err(problem) = safe {
        log::error!("{problem}");
        return ExitCode::from(NEEDS_THE_USER);
    }
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    match runtime.block_on(serve(&folder)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            log::error!("{problem}");
            ExitCode::FAILURE
        }
    }
}

async fn serve(folder: &Path) -> Result<(), String> {
    let _turn = only_one(folder)?;
    let listener = socket::listen().map_err(|error| format!("The commands can't get through to this home: {error}"))?;
    let mut stop = signal(SignalKind::terminate()).map_err(|error| error.to_string())?;
    log::info!("GucciBot's home {} starts, process {}", env!("GUCCIBOT_VERSION"), std::process::id());
    let engine = Arc::new(Engine::start());
    let desk = Desk { engine: engine.clone(), devices: link::open(&engine, folder).await, since: Timestamp::now() };
    tokio::select! {
        () = socket::serve(listener, desk) => {}
        _ = stop.recv() => {}
        _ = tokio::signal::ctrl_c() => {}
    }
    log::info!("GucciBot's home stops");
    socket::close();
    engine.end().await;
    Ok(())
}

/// Two homes in one folder would write over each other's chats. The system lets go of this when the program ends,
/// however it does.
pub fn only_one(folder: &Path) -> Result<File, String> {
    let file =
        File::create(folder.join("server.lock")).map_err(|error| format!("{} can't be used: {error}", folder.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err("GucciBot's home runs already. See it with: guccibot-server status".into()),
        Err(TryLockError::Error(error)) => Err(format!("{} can't be locked: {error}", folder.display())),
    }
}

/// Whether a home runs in this folder, by the service or by hand.
pub fn is_running(folder: &Path) -> bool {
    fs::exists(folder.join("server.lock")).unwrap_or(true) && only_one(folder).is_err()
}

/// What the desktop app puts in its journal goes to stderr, where systemd picks it up. The same holds for it: nothing
/// that anyone said, and no key.
struct ToStderr;

impl Log for ToStderr {
    /// From the libraries only what went wrong.
    fn enabled(&self, about: &Metadata) -> bool {
        about.level() <= if about.target().starts_with("guccibot") { Level::Info } else { Level::Warn }
    }

    fn log(&self, record: &Record) {
        if self.enabled(record.metadata()) {
            // systemd reads the level from this, and writes down the time itself.
            let level = match record.level() {
                Level::Error => 3,
                Level::Warn => 4,
                _ => 6,
            };
            match std::env::var_os("JOURNAL_STREAM") {
                Some(_) => eprintln!("<{level}>{}", record.args().to_string().trim_end().replace('\n', "\n    ")),
                None => eprintln!("{:.0} {:5} {}", Timestamp::now(), record.level(), record.args()),
            }
        }
    }

    fn flush(&self) {}
}

fn start_log() {
    if log::set_logger(&ToStderr).is_ok() {
        log::set_max_level(LevelFilter::Info);
    }
}
