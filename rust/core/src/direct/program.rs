use std::{
    env,
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::{Output, Stdio},
    time::Duration,
};

use serde_json::Value;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Split},
    process::{Child, ChildStderr, ChildStdin, ChildStdout, Command},
    sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
    task::JoinHandle,
    time::timeout,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::client::FOLDERS;

/// Where the user's commands are, and what those need to run. An app opened from the Finder only gets macOS's own
/// folders. A `codex` from npm is a script that needs `node` then, and one from nvm isn't found at all, so the user's
/// shell is asked.
pub async fn search_path() -> OsString {
    let path = env::var_os("PATH").unwrap_or_default();
    let is_bare = |path: &OsStr| {
        env::split_paths(path).all(|folder| ["/usr/bin", "/bin", "/usr/sbin", "/sbin", ""].map(Path::new).contains(&&*folder))
    };
    if cfg!(windows) || !is_bare(&path) {
        return path;
    }
    let path = timeout(Duration::from_secs(5), shells_path()).await.ok().flatten().unwrap_or(path);
    let folders = env::split_paths(&path).filter(|folder| folder.is_absolute());
    env::join_paths(folders.chain(FOLDERS.iter().map(PathBuf::from))).unwrap_or_default()
}

/// The PATH in a terminal. What the user's shell prints while it starts is skipped, and what it leaves running in the
/// background isn't waited for.
async fn shells_path() -> Option<OsString> {
    const MARK: &str = "__GUCCIBOT_PATH__";
    let mut shell = Command::new(env::var_os("SHELL").unwrap_or("/bin/zsh".into()));
    shell.args(["-ilc", &format!("echo {MARK}; /usr/bin/printenv PATH")]);
    let mut shell = shell.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true).spawn().ok()?;
    let mut lines = BufReader::new(shell.stdout.take()?).lines();
    while !lines.next_line().await.ok()??.ends_with(MARK) {}
    lines.next_line().await.ok()?.map(Into::into)
}

/// Runs a command to its end with `input` on its stdin, or nothing when it couldn't start. Dropping it ends the
/// command.
pub(super) async fn run_once(mut command: Command, input: String) -> Option<Output> {
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    let mut child = command.spawn().ok()?;
    let mut stdin = child.stdin.take()?;
    // On its own, or a long question could fill the pipe while the command waits to be read.
    tokio::spawn(async move { _ = stdin.write_all(input.as_bytes()).await });
    child.wait_with_output().await.ok()
}

/// What a command said last on its stderr, for the user.
pub(super) fn complaint(output: &Output) -> Option<String> {
    let said = String::from_utf8_lossy(&output.stderr);
    said.lines().rev().map(str::trim).find(|line| !line.is_empty()).map(String::from)
}

/// A running program that ends with everything it started when this is dropped. A command from npm is a `.cmd` on Windows,
/// and ending that alone leaves the program behind it running.
pub(super) struct Whole(pub Child);

impl Whole {
    pub fn start(mut command: Command) -> Option<Self> {
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        command.kill_on_drop(cfg!(not(windows))).spawn().ok().map(Self)
    }
}

impl Drop for Whole {
    fn drop(&mut self) {
        #[cfg(windows)]
        if let Some(process) = self.0.id() {
            use std::os::windows::process::CommandExt;
            let mut end = std::process::Command::new("taskkill");
            end.args(["/T", "/F", "/PID", &process.to_string()]).creation_flags(0x0800_0000); // CREATE_NO_WINDOW
            // It takes a moment, which nobody has to wait for.
            _ = end.stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        }
    }
}

/// A running command-line tool that speaks in lines of JSON. Dropping it ends the tool.
pub(super) struct Program {
    child: Child,
    output: Split<BufReader<ChildStdout>>,
    complaints: JoinHandle<String>,
    /// Gone once the tool is to end.
    input: Option<UnboundedSender<Value>>,
}

impl Program {
    pub fn start(mut command: Command) -> Option<Self> {
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        let program = command.as_std().get_program().to_owned();
        let mut child = command.spawn().inspect_err(|error| log::error!("{program:?} didn't start: {error}")).ok()?;
        log::info!("Started {program:?} as process {}", child.id().unwrap_or_default());
        let (stdin, stdout, stderr) = (child.stdin.take()?, child.stdout.take()?, child.stderr.take()?);
        let (input, lines) = unbounded_channel();
        tokio::spawn(write(stdin, lines));
        let output = BufReader::new(stdout).split(b'\n');
        Some(Self { child, output, complaints: tokio::spawn(last_words(stderr)), input: Some(input) })
    }

    /// The next thing it says, or nothing once it has ended. A line that can't be read is null, so it never counts as
    /// a yes to anything.
    pub async fn next(&mut self) -> Option<Value> {
        let line = self.output.next_segment().await.ok()??;
        Some(serde_json::from_slice(&line).unwrap_or_default())
    }

    pub fn send(&self, message: Value) {
        if let Some(input) = &self.input {
            _ = input.send(message);
        }
    }

    /// For what is answered later.
    pub fn input(&self) -> Option<UnboundedSender<Value>> {
        self.input.clone()
    }

    /// Lets it finish and end.
    pub fn end(&mut self) {
        self.input = None;
    }

    pub fn is_ending(&self) -> bool {
        self.input.is_none()
    }

    /// Why it ended, for the user.
    pub async fn reason(&mut self, name: &str) -> String {
        let process = self.child.id().unwrap_or_default();
        match timeout(Duration::from_secs(2), self.child.wait()).await {
            Ok(Ok(status)) => log::info!("{name}, process {process}, ended with {status}"),
            _ => log::warn!("{name}, process {process}, closed its output but hasn't ended"),
        }
        let said = timeout(Duration::from_secs(1), &mut self.complaints).await;
        let said = said.ok().and_then(|said| said.ok()).unwrap_or_default();
        match said.trim() {
            "" => format!("{name} stopped unexpectedly."),
            said => format!("{name} stopped. It said: {said}"),
        }
    }
}

/// On its own, or a long message could fill the pipe while the program waits to be read.
async fn write(mut stdin: ChildStdin, mut lines: UnboundedReceiver<Value>) {
    while let Some(line) = lines.recv().await {
        if stdin.write_all(format!("{line}\n").as_bytes()).await.is_err() || stdin.flush().await.is_err() {
            return;
        }
    }
}

/// Reads everything, or the program would hang once the pipe is full, and keeps the end.
pub(super) async fn last_words(mut stderr: ChildStderr) -> String {
    let (mut kept, mut more) = (vec![], [0; 4096]);
    while let Ok(count @ 1..) = stderr.read(&mut more).await {
        kept.extend_from_slice(&more[..count]);
        kept.drain(..kept.len().saturating_sub(4096));
    }
    let said = String::from_utf8_lossy(&kept);
    let said = said.trim();
    let start = said.grapheme_indices(true).rev().nth(299).map_or(0, |(at, _)| at);
    said[start..].into()
}
