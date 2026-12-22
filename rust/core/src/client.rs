use std::{
    env,
    ffi::OsStr,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};

use futures_util::future::{BoxFuture, FutureExt};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tokio::{io::AsyncWriteExt, process::Command};
use unicode_segmentation::UnicodeSegmentation;

use crate::{
    Error, Result,
    brain_model::BrainModel,
    chat_image::ChatImage,
    connection::{Mode, T3Connection, unreadable},
    orders::ThreadRef,
    place,
    provider::{Before, Capabilities, MessagePage, NewThread, Provider},
};

const TIMEOUT: Duration = Duration::from_secs(30);
const NAMES: &[&str] = if cfg!(windows) { &["t3.exe", "t3.cmd"] } else { &["t3"] };
/// Where Homebrew and others put commands. An app opened from the Finder doesn't have these on its PATH.
pub(crate) const FOLDERS: &[&str] = if cfg!(windows) { &[] } else { &["/opt/homebrew/bin", "/usr/local/bin"] };

/// A message T3 Code has accepted, and the turn that will answer it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Started {
    pub thread_id: String,
    pub run_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Snapshot {
    pub thread: ThreadState,
    pub messages: Vec<Message>,
    /// Its latest turns, or none when only `thread` says how it's going.
    #[serde(default)]
    pub runs: Vec<Run>,
    #[serde(default, skip_deserializing)]
    pub activity: Vec<crate::activity::Step>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub run_id: String,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadState {
    pub status: String,
    pub latest_run_id: Option<String>,
    pub title: Option<String>,
    pub archived: Option<bool>,
    /// When it was started, as T3 Code writes times.
    #[serde(default)]
    pub created_at: Option<String>,
    /// Either "user" or "agent".
    #[serde(default)]
    pub created_by: Option<String>,
    pub pending_request_count: Option<i64>,
    pub pending_background_tasks: Option<Vec<serde::de::IgnoredAny>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub created_at: Option<String>,
    pub role: String,
    pub run_id: Option<String>,
    pub text: String,
    /// Where it is in the thread, which stays the same. Only the direct connection tells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<i64>,
}

/// Questions a thread is waiting for the user to answer, all in one request. Approvals aren't among them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub request: String,
    pub asked: Vec<Asked>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Asked {
    /// What the answer is filed under.
    pub id: String,
    pub question: String,
    #[serde(default)]
    pub options: Vec<Choice>,
    #[serde(default)]
    pub multi_select: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Choice {
    pub label: String,
}

/// Drives T3 Code through its `t3` command, which already knows how to reach the running app.
/// Once the user has approved a direct connection, the calls every reply needs go that way instead.
#[derive(Debug, Clone)]
pub struct T3Client {
    /// None on a computer without T3 Code.
    executable: Option<PathBuf>,
    pub connection: Option<T3Connection>,
}

impl T3Client {
    /// Finds the `t3` command, or uses the one given.
    pub fn new(executable: Option<PathBuf>) -> Result<Self> {
        let own = [place::home().join(".t3").join("bin")];
        find_program(executable, "GUCCIBOT_T3", NAMES, &own, &env::var_os("PATH").unwrap_or_default())
            .map(|executable| Self { executable: Some(executable), connection: None })
            .ok_or_else(|| {
                Error::new(
                    "I can't find the t3 command. Install it from T3 Code, then reopen GucciBot. Or pick another agent under \
                     Settings → Run bots with.",
                )
            })
    }

    /// For a computer without T3 Code. Only a connection reaches one from there.
    pub fn absent() -> Self {
        Self { executable: None, connection: None }
    }

    pub fn is_installed(&self) -> bool {
        self.executable.is_some()
    }

    pub async fn add_project(&self, path: &str, title: &str) -> Result<()> {
        self.run(&["project", "add", path, "--title", title], None).await?;
        Ok(())
    }

    pub async fn start(&self, project: &str, title: &str, model: &BrainModel, message: &str) -> Result<Started> {
        let model = model.arguments();
        let mut args = vec!["thread", "start", project, "-", "--title", title];
        args.extend(model.iter().map(String::as_str));
        self.json(args, Some(message)).await
    }

    /// With `cutting_in`, whatever the agent was doing stops and it answers this instead. The `t3` command
    /// can't do that, so there the message waits its turn.
    pub async fn send(&self, thread: &str, message: &str, cutting_in: bool, images: &[ChatImage]) -> Result<Started> {
        let mode = if cutting_in { Mode::Restart } else { Mode::Queue };
        self.send_to(&ThreadRef { id: thread.into(), environment: None }, message, mode, images).await
    }

    /// The same, to a thread that may be on another machine.
    pub async fn send_to(&self, thread: &ThreadRef, message: &str, mode: Mode, images: &[ChatImage]) -> Result<Started> {
        if let Some(connection) = &self.connection {
            return connection.send(&thread.id, message, thread.environment.as_deref(), mode, images).await;
        }
        if thread.environment.is_some() {
            return Err(far_away());
        }
        if !images.is_empty() {
            return Err(Error::new("Connect to T3 Code in Plugins to send images."));
        }
        self.json(vec!["thread", "send", &thread.id, "-"], Some(message)).await
    }

    /// Delivers the user's words to one of their threads. A busy agent sees them while it works.
    pub async fn tell(&self, thread: &ThreadRef, message: &str, images: &[ChatImage]) -> Result<()> {
        self.send_to(thread, message, Mode::Auto, images).await.map(drop)
    }

    fn page<'a>(
        &'a self, thread: &'a ThreadRef, limit: usize, before: Option<Before>, activity: bool,
    ) -> BoxFuture<'a, Result<MessagePage>> {
        async move {
            let position = match before {
                Some(Before::Position(at)) => Some(at),
                None => None,
                #[cfg(feature = "direct")]
                _ => return Err(Error::new("This conversation has changed.")),
            };
            if let Some(connection) = &self.connection {
                return connection.read(&thread.id, limit, thread.environment.as_deref(), position, activity).await;
            }
            if position.is_some() {
                return Err(Error::new("Connect to T3 Code in Plugins to load older messages."));
            }
            Ok(MessagePage { snapshot: self.show(thread, limit).await?, earlier: None })
        }
        .boxed()
    }

    pub async fn show(&self, thread: &ThreadRef, messages: usize) -> Result<Snapshot> {
        if let Some(connection) = &self.connection {
            return connection.show(&thread.id, messages, thread.environment.as_deref()).await;
        }
        if thread.environment.is_some() {
            return Err(far_away());
        }
        self.json(vec!["thread", "show", &thread.id, "--messages", &messages.to_string()], None).await
    }

    /// What the thread is waiting for the user to answer. Only the direct connection can tell.
    pub async fn questions(&self, thread: &ThreadRef) -> Result<Vec<Question>> {
        let Some(connection) = &self.connection else { return Ok(vec![]) };
        connection.questions(&thread.id, thread.environment.as_deref()).await
    }

    pub async fn configure(&self, thread: &str, model: &BrainModel) -> Result<()> {
        let model = model.arguments();
        let mut args = vec!["thread", "configure", thread];
        args.extend(model.iter().map(String::as_str));
        self.run(&args, None).await?;
        Ok(())
    }

    async fn json<T: DeserializeOwned>(&self, mut args: Vec<&str>, stdin: Option<&str>) -> Result<T> {
        args.push("--json");
        serde_json::from_slice(&self.run(&args, stdin).await?).map_err(unreadable)
    }

    /// What the command prints. It finishes even when the caller no longer waits, so nothing is left half sent.
    async fn run(&self, args: &[&str], stdin: Option<&str>) -> Result<Vec<u8>> {
        let executable = self.executable.as_ref().ok_or_else(|| Error::new("T3 Code isn't installed on this computer."))?;
        let mut command = Command::new(executable);
        command.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let failed = |_| Error::new("I couldn't run the t3 command.");
        let mut child = command.spawn().map_err(failed)?;
        let (mut input, text) = (child.stdin.take(), stdin.unwrap_or_default().to_string());
        let write = async move {
            if let Some(input) = &mut input {
                _ = input.write_all(text.as_bytes()).await;
            }
        };
        // Read both outputs while writing, or a chatty command could fill a pipe and hang.
        let work = async { tokio::join!(write, child.wait_with_output()).1 };
        let done = tokio::spawn(tokio::time::timeout(TIMEOUT, work)).await;
        let Ok(Ok(output)) = done else {
            return Err(Error::no_answer("T3 Code took too long to answer."));
        };
        let output = output.map_err(failed)?;
        if output.status.success() {
            return Ok(output.stdout);
        }
        let detail = [output.stderr, output.stdout].map(|text| String::from_utf8_lossy(&text).into_owned()).join("\n");
        let detail = detail.trim();
        let start = detail.grapheme_indices(true).rev().nth(299).map_or(0, |(at, _)| at);
        let said = format!("T3 Code said: {}", &detail[start..]);
        // The command gives no code, only words.
        let is_missing = detail.starts_with("Thread ") && detail.contains(" is no longer available.");
        Err(if is_missing { Error::MissingThread(said) } else { Error::Other(said) })
    }
}

/// What needs the direct connection can't be done without it.
impl Provider for T3Client {
    fn can(&self) -> Capabilities {
        let is_connected = self.connection.is_some();
        Capabilities {
            archives: is_connected,
            other_computers: is_connected,
            is_quick: is_connected,
            images: is_connected,
            asks_here: false,
        }
    }

    fn can_steer(&self, _thread: &ThreadRef, has_images: bool) -> bool {
        // Only t3_thread_send takes a mode. Attachments have their own endpoint.
        self.connection.is_some() && !has_images
    }

    fn start<'a>(&'a self, new: NewThread<'a>) -> BoxFuture<'a, Result<Started>> {
        async move {
            let folder = new.folder.to_string_lossy();
            match self.start(&folder, new.title, new.model, new.message).await {
                Ok(started) => Ok(started),
                // The usual reason is that T3 Code doesn't know the folder yet.
                Err(_) => {
                    self.add_project(&folder, new.title).await?;
                    self.start(&folder, new.title, new.model, new.message).await
                }
            }
        }
        .boxed()
    }

    fn send<'a>(
        &'a self, thread: &'a ThreadRef, message: &'a str, mode: Mode, images: &'a [ChatImage],
    ) -> BoxFuture<'a, Result<Started>> {
        self.send_to(thread, message, mode, images).boxed()
    }

    fn show<'a>(&'a self, thread: &'a ThreadRef, messages: usize) -> BoxFuture<'a, Result<Snapshot>> {
        self.show(thread, messages).boxed()
    }

    fn read<'a>(&'a self, thread: &'a ThreadRef, limit: usize, before: Option<Before>) -> BoxFuture<'a, Result<MessagePage>> {
        self.page(thread, limit, before, false)
    }

    fn read_with_activity<'a>(
        &'a self, thread: &'a ThreadRef, limit: usize, before: Option<Before>,
    ) -> BoxFuture<'a, Result<MessagePage>> {
        self.page(thread, limit, before, true)
    }

    fn show_with_activity<'a>(&'a self, thread: &'a ThreadRef, limit: usize) -> BoxFuture<'a, Result<Snapshot>> {
        async move {
            let page = self.read_with_activity(thread, limit, None).await?;
            let snapshot = page.snapshot;
            // A long stretch of tools can push part of the assistant's reply off the page.
            let start_visible = snapshot.messages.iter().any(|message| {
                message.role == "user" && message.run_id.is_some() && message.run_id == snapshot.thread.latest_run_id
            });
            if page.earlier.is_some() && snapshot.messages.len() < limit && !start_visible {
                let mut full = self.show(thread, limit).await?;
                full.activity = snapshot.activity;
                return Ok(full);
            }
            Ok(snapshot)
        }
        .boxed()
    }

    fn questions<'a>(&'a self, thread: &'a ThreadRef) -> BoxFuture<'a, Result<Vec<Question>>> {
        self.questions(thread).boxed()
    }

    fn configure<'a>(&'a self, thread: &'a ThreadRef, model: &'a BrainModel) -> BoxFuture<'a, Result<()>> {
        self.configure(&thread.id, model).boxed()
    }

    fn archive<'a>(&'a self, thread: &'a ThreadRef, is_archived: bool) -> BoxFuture<'a, Result<()>> {
        async move {
            let connection = self.connection.as_ref().ok_or_else(far_away)?;
            connection.organize(&thread.id, if is_archived { "archive" } else { "unarchive" }).await
        }
        .boxed()
    }

    fn with_connection(&self, connection: Option<T3Connection>) -> Option<Arc<dyn Provider>> {
        Some(Self { connection, ..self.clone() }.into())
    }
}

impl From<T3Client> for Arc<dyn Provider> {
    fn from(client: T3Client) -> Self {
        Arc::new(client)
    }
}

fn far_away() -> Error {
    Error::new("I need the direct connection to reach other machines. Connect to T3 Code in Plugins.")
}

/// The program given and no other, or the one in `variable`, or the first with one of `names` in `own`, the PATH or the
/// usual folders.
pub(crate) fn find_program(
    given: Option<PathBuf>, variable: &str, names: &[&str], own: &[PathBuf], path: &OsStr,
) -> Option<PathBuf> {
    if given.is_some() {
        return given.filter(|file| is_executable(file));
    }
    let folders = (own.iter().cloned())
        .chain(env::split_paths(path).filter(|folder| folder.is_absolute()))
        .chain(FOLDERS.iter().map(PathBuf::from));
    (env::var_os(variable).map(PathBuf::from).into_iter())
        .chain(folders.flat_map(|folder| names.iter().map(move |name| folder.join(name))))
        .find(|file| is_executable(file))
}

#[cfg(unix)]
pub(crate) fn is_executable(file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    file.metadata().is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
pub(crate) fn is_executable(file: &Path) -> bool {
    file.is_file()
}
