//! Has systemd keep the home running, for this user alone. Every step looks at how things are first, so doing it all again
//! only changes what has to change.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

use guccibot_core::place;

use crate::{
    run::{self, NEEDS_THE_USER},
    socket::{self, Status},
};

const NAME: &str = "guccibot-server.service";
/// How long the server has to start and answer.
const STARTING: Duration = Duration::from_secs(20);

/// How the home is kept running after `set_up`.
pub enum Kept {
    /// By systemd, also when nobody is logged in and after a restart of the computer.
    Always,
    /// Only while this user is logged in, until an administrator allows more.
    WhileLoggedIn,
    /// There's no systemd for this user, so they start it themselves.
    ByHand,
}

pub fn program() -> PathBuf {
    place::home().join(".local/bin/guccibot-server")
}

fn unit_file() -> PathBuf {
    place::home().join(".config/systemd/user").join(NAME)
}

/// With so few folders on its PATH the bots ask the user's shell for the rest, as they do on a Mac, and find what's
/// installed later too.
fn unit() -> String {
    format!(
        "# Written by GucciBot's installer, which writes it again with every update.
[Unit]
Description=GucciBot's home, which runs your bots

[Service]
ExecStart=%h/.local/bin/guccibot-server run
Environment=PATH=/usr/bin:/bin HOSTNAME=%H
Restart=always
RestartSec=3
RestartPreventExitStatus={NEEDS_THE_USER}
KillMode=mixed
TimeoutStopSec=20

[Install]
WantedBy=default.target
"
    )
}

/// Starts the home and keeps it running. Also right when it's there already, or a crash ended this half way.
pub fn set_up() -> Result<(Kept, Option<Status>), String> {
    // This also starts systemd for a user who isn't logged in the usual way.
    let lingers = linger();
    if !is_there() {
        return Ok((Kept::ByHand, socket::status().and_then(Result::ok)));
    }
    let is_new = write_unit()?;
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", NAME])?;
    if is_new || !process().is_some_and(|process| socket::runs(process, &program())) {
        // After several crashes in a row systemd wants to hear that it's all right again.
        _ = systemctl(&["reset-failed", NAME]);
        systemctl(&["restart", NAME])?;
    }
    let status = wait_for_it()?;
    Ok((if lingers { Kept::Always } else { Kept::WhileLoggedIn }, Some(status)))
}

/// Ends the home and has systemd forget it.
pub fn take_down() -> Result<(), String> {
    if unit_file().exists() && is_there() {
        systemctl(&["disable", "--now", NAME])?;
    }
    if run::is_running(&place::support()) {
        return Err("GucciBot's home still runs, started by hand. Stop it first, then try this again.".into());
    }
    match fs::remove_file(unit_file()) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(format!("The service can't be removed: {error}")),
        _ if is_there() => systemctl(&["daemon-reload"]).map(drop),
        _ => Ok(()),
    }
}

/// Whether systemd has a service for the home.
pub fn is_set_up() -> bool {
    unit_file().exists()
}

/// Returns whether it changed.
fn write_unit() -> Result<bool, String> {
    let (file, unit) = (unit_file(), unit());
    if fs::read_to_string(&file).is_ok_and(|now| now == unit) {
        return Ok(false);
    }
    let written = fs::create_dir_all(file.parent().unwrap_or(&file)).and_then(|()| fs::write(&file, unit));
    written.map_err(|error| format!("The service can't be written to {}: {error}", file.display()))?;
    Ok(true)
}

fn wait_for_it() -> Result<Status, String> {
    let until = Instant::now() + STARTING;
    while Instant::now() < until {
        match socket::status() {
            Some(Ok(status)) if process() == Some(status.process) => return Ok(status),
            Some(Ok(status)) if process().is_none() => {
                return Err(format!(
                    "GucciBot's home runs already, started by hand as process {}. Stop that one, then install it again.",
                    status.process
                ));
            }
            _ if has_given_up() => break,
            _ => sleep(Duration::from_millis(200)),
        }
    }
    let why = last_words().map(|it| format!("{it}\n")).unwrap_or_default();
    Err(format!("GucciBot's home doesn't start. {why}See more with: journalctl --user -u {NAME} -n 20"))
}

/// It said itself that only the user can help, so systemd doesn't try again.
fn has_given_up() -> bool {
    systemctl(&["show", "--property=ActiveState", "--value", NAME]).is_ok_and(|it| it.trim() == "failed")
}

/// The last thing the server wrote, on computers where users may read that.
fn last_words() -> Option<String> {
    let mut journal = Command::new("journalctl");
    journal.args(["--user", "-u", NAME, "-t", "guccibot-server", "-n", "1", "-o", "cat", "-q"]).stdin(Stdio::null());
    let said = String::from_utf8(journal.output().ok()?.stdout).ok()?.trim().to_string();
    (!said.is_empty()).then_some(said)
}

// MARK: systemd

/// The server's process, while systemd runs it.
fn process() -> Option<u32> {
    systemctl(&["show", "--property=MainPID", "--value", NAME]).ok()?.trim().parse().ok().filter(|it| *it != 0)
}

/// Whether systemd runs for this user. Right after `linger` it takes a moment.
fn is_there() -> bool {
    if !Path::new("/run/systemd/system").exists() {
        return false;
    }
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        if systemctl(&["show-environment"]).is_ok() {
            return true;
        }
        if Instant::now() > until {
            return false;
        }
        sleep(Duration::from_millis(200));
    }
}

fn systemctl(what: &[&str]) -> Result<String, String> {
    let mut command = Command::new("systemctl");
    command.arg("--user").args(what).stdin(Stdio::null());
    // It isn't set after `su`, for one.
    if env::var_os("XDG_RUNTIME_DIR").is_none() {
        command.env("XDG_RUNTIME_DIR", format!("/run/user/{}", rustix::process::geteuid().as_raw()));
    }
    let done = command.output().map_err(|error| format!("systemctl can't be started: {error}"))?;
    if done.status.success() {
        return Ok(String::from_utf8_lossy(&done.stdout).into());
    }
    Err(format!("systemctl --user {}: {}", what.join(" "), String::from_utf8_lossy(&done.stderr).trim()))
}

/// Has systemd run this user's services when they aren't logged in too, and returns whether it does. Some computers only
/// let an administrator turn that on.
fn linger() -> bool {
    let Some(user) = user() else { return false };
    let lingers = || Path::new("/var/lib/systemd/linger").join(&user).exists();
    if !lingers() {
        let mut command = Command::new("loginctl");
        command.args(["--no-ask-password", "enable-linger", &user]);
        _ = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
    lingers()
}

pub fn user() -> Option<String> {
    let name = Command::new("id").arg("-un").output().ok().filter(|it| it.status.success())?;
    Some(String::from_utf8(name.stdout).ok()?.trim().to_string())
}
