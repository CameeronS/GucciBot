//! What the user can type after `guccibot-server`, and what they read then.

use std::{
    env, fs,
    io::{self, IsTerminal, Write},
    path::Path,
    process::{Command as Program, ExitCode, Stdio},
};

use guccibot_core::place;
use jiff::{Timestamp, tz::TimeZone};
use qrcode::{QrCode, render::unicode::Dense1x2};

use crate::{
    link::{Device, Invite},
    run,
    service::{self, Kept},
    socket::{self, Agent, Answer, Ask, Status},
};

const USAGE: &str = "\
GucciBot's home on this computer. It runs your bots, and your other devices join it.

  guccibot-server status            how the home is
  guccibot-server invite            a code to join another device with
  guccibot-server devices           the devices that joined
  guccibot-server remove <device>   lets a device in no more
  guccibot-server update            gets the newest version
  guccibot-server uninstall         removes the home and keeps your bots
      --bots-too                    deletes your bots, chats and secrets as well
      --yes                         doesn't ask
  guccibot-server run               runs the home here, where there's no systemd to do it";

const INSTALLER: &str = "install-home.sh";
const DOWNLOADS: &str = "https://github.com/CameeronS/GucciBot/releases/latest/download";
const ODD: &str = "The running home gave another answer than it was asked for. Start it again.";

#[derive(Debug, PartialEq)]
enum Command {
    Run,
    Status,
    Invite,
    Devices,
    Remove(String),
    Update,
    Uninstall {
        bots_too: bool,
        is_sure: bool,
    },
    /// What the installer ends with.
    SetUp,
    Version,
    Help,
}

pub fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    let done = match parse(&args) {
        None => {
            eprintln!("{USAGE}");
            return ExitCode::from(64);
        }
        Some(Command::Run) => return run::run(),
        Some(Command::Help) => say(USAGE),
        Some(Command::Version) => say(env!("GUCCIBOT_VERSION")),
        Some(Command::Status) => status(),
        Some(Command::Invite) => invite(),
        Some(Command::Devices) => devices(),
        Some(Command::Remove(which)) => remove(which),
        Some(Command::Update) => update(),
        Some(Command::Uninstall { bots_too, is_sure }) => uninstall(bots_too, is_sure),
        Some(Command::SetUp) => set_up(),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("{problem}");
            ExitCode::FAILURE
        }
    }
}

fn parse(args: &[&str]) -> Option<Command> {
    Some(match args {
        ["run"] => Command::Run,
        ["status"] => Command::Status,
        ["invite"] => Command::Invite,
        ["devices"] => Command::Devices,
        // A name can have spaces, and not everyone thinks of quotes.
        ["remove", name @ ..] if !name.is_empty() => Command::Remove(name.join(" ")),
        ["update"] => Command::Update,
        ["uninstall", options @ ..] if options.iter().all(|it| ["--bots-too", "--yes"].contains(it)) => {
            Command::Uninstall { bots_too: options.contains(&"--bots-too"), is_sure: options.contains(&"--yes") }
        }
        ["set-up"] => Command::SetUp,
        ["version" | "--version" | "-V"] => Command::Version,
        [] | ["help" | "--help" | "-h"] => Command::Help,
        _ => return None,
    })
}

/// Unlike `println!`, it doesn't mind when nobody reads on, as in `guccibot-server status | head -1`.
fn say(what: impl AsRef<str>) -> Result<(), String> {
    _ = writeln!(io::stdout(), "{}", what.as_ref());
    Ok(())
}

// MARK: The running home

fn ask(what: Ask) -> Result<Answer, String> {
    socket::ask(&what).unwrap_or_else(|| Err(not_running()))
}

fn not_running() -> String {
    let start = match service::is_set_up() {
        true => "systemctl --user start guccibot-server".into(),
        false => command("run"),
    };
    format!("GucciBot's home isn't running. Start it with: {start}")
}

fn status() -> Result<(), String> {
    let status = socket::status().unwrap_or_else(|| Err(not_running()))?;
    say(written(&status, &TimeZone::system()))
}

fn written(status: &Status, zone: &TimeZone) -> String {
    let count = |count: &Result<usize, String>| count.as_ref().map_or_else(Clone::clone, usize::to_string);
    let devices = [Some(count(&status.devices)), status.reach.clone()].into_iter().flatten().collect::<Vec<_>>().join(". ");
    let lines = [
        ("Version", status.version.clone()),
        ("Running since", time(status.since, zone)),
        ("Bots", status.bots.join(", ")),
        ("Now", status.doing.clone()),
        ("Agents", agents(&status.agents)),
        ("Secrets", count(&status.secrets)),
        ("Devices", devices),
        ("Folder", status.folder.display().to_string()),
    ];
    let lines = lines.map(|(name, what)| format!("  {name:<15}{what}"));
    format!("GucciBot's home is running.\n{}", lines.join("\n"))
}

fn agents(agents: &[Agent]) -> String {
    let all: Vec<_> =
        agents.iter().map(|it| format!("{} {}", it.name, if it.is_there { "found" } else { "not found" })).collect();
    all.join(", ")
}

fn time(at: Timestamp, zone: &TimeZone) -> String {
    at.to_zoned_datetime(zone.clone()).strftime("%Y-%m-%d %H:%M").to_string()
}

fn invite() -> Result<(), String> {
    let Answer::Invite(invite) = ask(Ask::Invite)? else { return Err(ODD.into()) };
    say(invitation(&invite, Timestamp::now(), io::stdout().is_terminal())?)
}

fn invitation(invite: &Invite, now: Timestamp, with_picture: bool) -> Result<String, String> {
    let minutes = (invite.until.duration_since(now).as_secs() + 59) / 60;
    let picture = if with_picture { format!("{}\n\n", picture(&invite.link)?) } else { String::new() };
    let unit = if minutes == 1 { "minute" } else { "minutes" };
    Ok(format!(
        "To join a device, open GucciBot on it, choose “On another computer of mine” and enter this code:\n\n  {}\n\n{picture}\
         It works once, for {minutes} {unit}. For another one: {}",
        invite.code,
        command("invite")
    ))
}

/// Black on white whatever the terminal's colors are, or some cameras don't see it.
fn picture(link: &str) -> Result<String, String> {
    let code = QrCode::new(link).map_err(|error| format!("The QR code can't be drawn: {error}"))?;
    let drawn = code.render::<Dense1x2>().build();
    Ok(drawn.lines().map(|line| format!("\x1b[30;107m{line}\x1b[0m")).collect::<Vec<_>>().join("\n"))
}

fn devices() -> Result<(), String> {
    let Answer::Devices(all) = ask(Ask::Devices)? else { return Err(ODD.into()) };
    say(list(&all, &TimeZone::system()))
}

fn list(all: &[Device], zone: &TimeZone) -> String {
    if all.is_empty() {
        return format!("No device has joined yet. Get a code for one with: {}", command("invite"));
    }
    let widest = all.iter().map(|it| it.name.chars().count()).max().unwrap_or_default();
    let line = |it: &Device| {
        let seen = match it.last_seen {
            _ if it.is_on => "connected now".into(),
            Some(at) => format!("last seen {}", time(at, zone)),
            None => "never connected".into(),
        };
        format!("{:<widest$}  {:<8} {seen}", it.name, it.platform)
    };
    all.iter().map(line).collect::<Vec<_>>().join("\n")
}

fn remove(which: String) -> Result<(), String> {
    let Answer::Removed(device) = ask(Ask::Remove(which))? else { return Err(ODD.into()) };
    say(format!("{} can't reach this home any more. It needs a new code to join again.", device.name))
}

// MARK: Installing

/// The words for a command the way it works in this terminal.
fn command(what: &str) -> String {
    let program = service::program();
    let folders = env::var_os("PATH").unwrap_or_default();
    let is_on_path = env::split_paths(&folders).any(|folder| Some(folder.as_path()) == program.parent());
    format!("{} {what}", if is_on_path { "guccibot-server" } else { "~/.local/bin/guccibot-server" })
}

fn set_up() -> Result<(), String> {
    let (kept, status) = service::set_up()?;
    let user = service::user().unwrap_or("$USER".into());
    say(match kept {
        Kept::Always => {
            format!("GucciBot's home {} runs on this computer now, and starts by itself with it.", env!("GUCCIBOT_VERSION"))
        }
        Kept::WhileLoggedIn => format!(
            "GucciBot's home {} runs on this computer now, but it stops when you log out. An administrator has to allow it \
             to stay, once:\n\n  sudo loginctl enable-linger {user}",
            env!("GUCCIBOT_VERSION")
        ),
        Kept::ByHand => by_hand(status.as_ref(), &user),
    })?;
    let found = match &status {
        Some(status) => status.agents.iter().any(|it| it.is_there).then(|| agents(&status.agents)),
        None => {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            let all = runtime.block_on(socket::agents());
            all.iter().any(|it| it.is_there).then(|| agents(&all))
        }
    };
    say(match found {
        Some(found) => format!("\n{found}."),
        None => "\nNeither Claude Code nor Codex is on this computer, and your bots need one of them. Install it here and sign \
                 in to it:\n\n  https://claude.com/claude-code\n  https://github.com/openai/codex"
            .into(),
    })?;
    if status.is_some() {
        say("")?;
        // The home runs, so not having a code yet is no reason to call the installation failed.
        invite().or_else(say)?;
    }
    Ok(())
}

fn by_hand(running: Option<&Status>, user: &str) -> String {
    let version = env!("GUCCIBOT_VERSION");
    if let Some(running) = running {
        return match socket::runs(running.process, &service::program()) {
            true => format!("GucciBot's home {version} is installed and runs."),
            false => format!(
                "GucciBot's home {version} is installed, but an older one still runs, as process {}. Stop that one and start \
                 this one with: {}",
                running.process,
                command("run")
            ),
        };
    }
    if Path::new("/run/systemd/system").exists() {
        return format!(
            "GucciBot's home {version} is installed, but systemd doesn't run anything for you yet. An administrator has to \
             allow it, once:\n\n  sudo loginctl enable-linger {user}\n\nThen install it again, and it starts by itself."
        );
    }
    format!(
        "GucciBot's home {version} is installed, but it can't start by itself: this computer has no systemd. Start it with:\n\n  \
         {}\n\nIt runs until you close the terminal. Then get a code for a device in another one: {}",
        command("run"),
        command("invite")
    )
}

/// Does what the line that installed it does.
fn update() -> Result<(), String> {
    let base = env::var("GUCCIBOT_DOWNLOADS").unwrap_or(DOWNLOADS.into());
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let script = runtime.block_on(async { reqwest::get(format!("{base}/{INSTALLER}")).await?.error_for_status()?.text().await });
    let script = script.map_err(|error| format!("The newest version can't be downloaded: {error}"))?;
    let mut shell = Program::new("sh").arg("-s").stdin(Stdio::piped()).spawn().map_err(|error| error.to_string())?;
    let sent = shell.stdin.take().unwrap().write_all(script.as_bytes());
    let is_done = sent.and_then(|()| shell.wait()).is_ok_and(|it| it.success());
    if is_done { Ok(()) } else { Err("GucciBot's home wasn't updated.".into()) }
}

fn uninstall(bots_too: bool, is_sure: bool) -> Result<(), String> {
    let folder = place::support();
    let bots = match bots_too {
        true => format!("This DELETES your bots, their chats and their secrets for good, in {}.", folder.display()),
        false => format!("Your bots, their chats and their secrets stay in {}.", folder.display()),
    };
    if !is_sure && !agrees(&format!("Remove GucciBot's home from this computer? {bots}"))? {
        return say("Nothing was removed.");
    }
    service::take_down()?;
    if bots_too {
        gone(fs::remove_dir_all(&folder), &folder)?;
    }
    gone(fs::remove_file(service::program()), &service::program())?;
    say(format!("GucciBot's home is gone. {}", if bots_too { "So are your bots.".into() } else { bots }))
}

fn gone(removed: io::Result<()>, what: &Path) -> Result<(), String> {
    match removed {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(format!("{} can't be removed: {error}", what.display())),
        _ => Ok(()),
    }
}

fn agrees(question: &str) -> Result<bool, String> {
    if !io::stdin().is_terminal() {
        return Err("Nobody is there to ask. To go ahead without that, add --yes.".into());
    }
    print!("{question} [y/N] ");
    _ = io::stdout().flush();
    let mut answer = String::new();
    io::stdin().read_line(&mut answer).map_err(|error| error.to_string())?;
    Ok(["y", "yes"].contains(&answer.trim().to_lowercase().as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    #[test]
    fn a_device_can_be_removed_by_a_name_with_spaces() {
        assert_eq!(parse(&["remove", "Cameron's", "iPhone"]), Some(Command::Remove("Cameron's iPhone".into())));
        assert_eq!(parse(&["remove"]), None);
    }

    #[test]
    fn uninstalling_keeps_the_bots_and_asks_unless_told_otherwise() {
        assert_eq!(parse(&["uninstall"]), Some(Command::Uninstall { bots_too: false, is_sure: false }));
        let all = parse(&["uninstall", "--yes", "--bots-too"]);
        assert_eq!(all, Some(Command::Uninstall { bots_too: true, is_sure: true }));
        assert_eq!(parse(&["uninstall", "--all"]), None, "what it doesn't know could mean anything");
    }

    #[test]
    fn an_invitation_has_the_code_how_long_it_works_and_a_picture_only_in_a_terminal() {
        let link = "guccibot://join/7KQ4M2XP".into();
        let invite = Invite { code: "7KQ4-M2XP".into(), link, until: at("2026-12-22T12:05:00Z") };
        let now = at("2026-12-22T12:00:00.5Z");
        let text = invitation(&invite, now, false).unwrap();
        assert!(text.contains("\n  7KQ4-M2XP\n") && text.contains("for 5 minutes"), "{text}");
        assert!(!text.contains('\x1b'));
        let drawn = invitation(&invite, now, true).unwrap();
        let rows: Vec<_> = drawn.lines().filter(|line| line.starts_with("\x1b[30;107m")).collect();
        // Two rows of dots to a line, and the white edge that cameras need.
        assert!(rows.len() > 12 && !rows[0].contains(['█', '▀', '▄']), "{drawn}");
    }

    #[test]
    fn devices_are_listed_with_when_they_were_last_there() {
        let device = |name: &str, platform: &str, is_on, last_seen: Option<&str>| Device {
            id: name.into(),
            name: name.into(),
            platform: platform.into(),
            is_on,
            last_seen: last_seen.map(at),
        };
        let seen = Some("2026-12-22T12:05:00Z");
        let all =
            [device("MacBook", "mac", true, seen), device("Pixel", "android", false, seen), device("PC", "windows", false, None)];
        let expected = "MacBook  mac      connected now\n\
                        Pixel    android  last seen 2026-12-22 12:05\n\
                        PC       windows  never connected";
        assert_eq!(list(&all, &TimeZone::UTC), expected);
    }
}
