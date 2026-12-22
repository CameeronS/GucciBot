//! Runs the real program with a home folder of its own and a stand-in for `claude`.
#![cfg(target_os = "linux")]

use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

use guccibot_core::vault::{Secret, SecretName};
use guccibot_home::vault::{BotVault, keep_in};
use tempfile::TempDir;

/// Signed in, says hello as Claude Code does, and has nothing to say to anything else.
const CLAUDE: &str = r#"#!/bin/sh
if [ "$1" = auth ]; then echo '{"loggedIn": true}'; exit; fi
read -r _
sed -n 's/^< //p' "$RECORDING"
while read -r line; do
  case $line in *'"type":"user"'*)
    echo '{"type": "system", "subtype": "init"}'
    echo '{"type": "result", "subtype": "success", "is_error": false, "result": "Got it."}' ;;
  esac
done
"#;

struct Computer {
    home: TempDir,
}

impl Computer {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let claude = home.path().join("claude");
        fs::write(&claude, CLAUDE).unwrap();
        fs::set_permissions(claude, fs::Permissions::from_mode(0o755)).unwrap();
        Self { home }
    }

    fn folder(&self) -> PathBuf {
        self.home.path().join(".local/share/GucciBot")
    }

    fn command(&self, args: &[&str]) -> Command {
        let home = self.home.path();
        let mut command = Command::new(env!("CARGO_BIN_EXE_guccibot-server"));
        // Nothing of this computer's own accounts. A folder of its own on the PATH keeps the user's shell out of it.
        command.env_clear().env("HOME", home).env("T3CODE_HOME", home.join("t3")).env("GUCCIBOT_CLAUDE", home.join("claude"));
        command.env("PATH", format!("{}:/usr/bin:/bin", home.join("bin").display()));
        command.env("RECORDING", Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/recordings/hello.ndjson"));
        command.args(args).stdin(Stdio::null());
        command
    }

    fn ask(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn start(&self) -> Server {
        Server(self.command(&["run"]).stderr(Stdio::null()).spawn().unwrap())
    }

    /// Waits until its status says this.
    fn status_with(&self, what: &str) -> String {
        let until = Instant::now() + Duration::from_secs(30);
        loop {
            let status = self.ask(&["status"]);
            let said = String::from_utf8_lossy(&[status.stdout, status.stderr].concat()).into_owned();
            if said.contains(what) {
                return said;
            }
            assert!(Instant::now() < until, "still not {what:?}: {said}");
            sleep(Duration::from_millis(50));
        }
    }
}

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        _ = self.0.kill();
        _ = self.0.wait();
    }
}

fn said(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().mode() & 0o777
}

#[test]
fn it_runs_the_bots_and_has_everything_after_a_crash() {
    let computer = Computer::new();
    let folder = computer.folder();
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("settings.json"), r#"{"direct": {"runner": "claude"}, "ofAnotherVersion": 7}"#).unwrap();
    assert!(said(&computer.ask(&["status"])).contains("isn't running"));

    let mut server = computer.start();
    let status = computer.status_with("Ready, with Claude Code 2.1.352.");
    assert!(status.contains("Claude Code found") && status.contains("Secrets        0"), "{status}");
    assert_eq!((mode(&folder), mode(&folder.join("server.sock"))), (0o700, 0o600));
    let invite = computer.ask(&["invite"]);
    assert!(!invite.status.success() && said(&invite).contains("can't let devices in yet"), "{invite:?}");
    let second = computer.ask(&["run"]);
    assert!(!second.status.success() && said(&second).contains("runs already"), "{second:?}");

    // Another program saves a secret next to the one that runs.
    keep_in(&folder.join("secrets")).unwrap();
    let name = SecretName::parse("GUCCIBOT_TEST_TOKEN").unwrap();
    BotVault::system().save(&name, &Secret::new("guccibot-fake-secret-9f2c".into())).unwrap();
    computer.status_with("Secrets        1");

    server.0.kill().unwrap();
    server.0.wait().unwrap();
    let _server = computer.start();
    computer.status_with("Ready, with Claude Code 2.1.352.");
    computer.status_with("Secrets        1");
    let lent = BotVault::system().lend(&[name]).unwrap();
    assert_eq!(lent[0].1.reveal(), "guccibot-fake-secret-9f2c");
    let settings: serde_json::Value = serde_json::from_slice(&fs::read(folder.join("settings.json")).unwrap()).unwrap();
    assert_eq!((&settings["direct"]["runner"], &settings["ofAnotherVersion"]), (&"claude".into(), &7.into()));
    assert!(settings["bots"].is_object(), "it saved its bots: {settings}");
}

#[test]
fn it_ends_when_asked_to_and_leaves_no_program_behind() {
    let computer = Computer::new();
    fs::create_dir_all(computer.folder()).unwrap();
    fs::write(computer.folder().join("settings.json"), r#"{"direct": {"runner": "claude"}}"#).unwrap();
    let mut server = computer.start();
    computer.status_with("Ready, with Claude Code 2.1.352.");
    let process = server.0.id().to_string();
    assert!(Command::new("kill").args(["-TERM", &process]).status().unwrap().success());
    assert!(server.0.wait().unwrap().success());
    let claude = computer.home.path().join("claude");
    let left = Command::new("pgrep").args(["-f", claude.to_str().unwrap()]).output().unwrap();
    assert!(left.stdout.is_empty(), "{left:?}");
}

/// Systemd doesn't start it again after this, see `service`.
#[test]
fn it_refuses_a_place_that_is_not_the_users_own() {
    if fs::metadata("/usr").unwrap().uid() == fs::metadata("/proc/self").unwrap().uid() {
        return;
    }
    let computer = Computer::new();
    fs::create_dir_all(computer.folder().parent().unwrap()).unwrap();
    symlink("/usr", computer.folder()).unwrap();
    let refused = computer.ask(&["run"]);
    assert_eq!(refused.status.code(), Some(78));
    assert!(said(&refused).contains("belongs to another user"), "{refused:?}");
}

#[test]
fn removing_it_asks_first() {
    let computer = Computer::new();
    let refused = computer.ask(&["uninstall"]);
    assert!(!refused.status.success() && said(&refused).contains("--yes"), "{refused:?}");
}
