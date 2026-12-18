//! What a bot relies on from whatever runs its agents, checked against T3 Code's stand-in and against `Direct` with
//! a scripted agent. Written from the contract in `provider.rs` and `direct.rs`, not from either implementation.

mod support;

use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use futures_util::future::{BoxFuture, FutureExt};
use serde_json::json;
use support::TestServer;
use t3bot_core::{
    Error, Result,
    brain::{Brain, Context, Ending, Input},
    brain_model::BrainModel,
    client::{Asked, Choice, Question, Snapshot, T3Client},
    connection::Mode,
    direct::{
        Agent, Ask, Command, Ending as Turn, Found, Happening, Opening, Permission, Reply, Request, Session, threads::Direct,
    },
    orders::ThreadRef,
    provider::{NewThread, Provider},
};
use tokio::sync::{
    Notify,
    mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
};

/// What the watcher takes as a turn that is over.
const FINISHED: [&str; 6] = ["completed", "failed", "interrupted", "cancelled", "rolled_back", "idle"];

fn model(slug: &str) -> BrainModel {
    BrainModel {
        provider: "local".into(),
        provider_name: "Local".into(),
        slug: slug.into(),
        name: slug.into(),
        is_legacy: false,
        fast_option: None,
    }
}

fn here(id: &str) -> ThreadRef {
    ThreadRef { id: id.into(), environment: None }
}

/// Starts a thread in `folder`, and gives it with the run that answers.
async fn start(provider: &dyn Provider, folder: &Path, message: &str) -> (ThreadRef, String) {
    let model = model("test");
    let new = NewThread { folder, title: "Contract", model: &model, message };
    let started = provider.start(new).await.unwrap();
    (here(&started.thread_id), started.run_id.expect("starting gives a run"))
}

async fn send(provider: &dyn Provider, thread: &ThreadRef, message: &str, mode: Mode) -> String {
    provider.send(thread, message, mode, &[]).await.unwrap().run_id.expect("each message gives a run")
}

/// Looks until the run is over and nothing is asked, for up to five seconds.
async fn finished(provider: &dyn Provider, thread: &ThreadRef, run: &str) -> Snapshot {
    let since = Instant::now();
    loop {
        let snapshot = provider.show(thread, 40).await.unwrap();
        let now = &snapshot.thread;
        let is_over = FINISHED.contains(&now.status.as_str()) && now.pending_request_count.unwrap_or(0) == 0;
        if is_over && now.latest_run_id.as_deref() == Some(run) {
            return snapshot;
        }
        assert!(since.elapsed() < Duration::from_secs(5), "run {run} never finished: {snapshot:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// What the agent wrote in that run.
fn reply(snapshot: &Snapshot, run: &str) -> String {
    let written = snapshot.messages.iter().filter(|message| message.role == "assistant");
    written.filter(|message| message.run_id.as_deref() == Some(run)).map(|message| message.text.as_str()).collect()
}

async fn starts_a_thread_whose_run_answers(provider: &dyn Provider, folder: &Path, answer: &str) -> ThreadRef {
    let (thread, run) = start(provider, folder, "one").await;
    assert_eq!(reply(&finished(provider, &thread, &run).await, &run), answer);
    thread
}

/// A bot through `Brain`, the way the app uses a provider: it starts its own thread, then talks in it.
async fn talks_through_a_brain(provider: Arc<dyn Provider>, folder: &Path, answer: &str) {
    let bot = Brain::new(provider, model("test"), None, None, "T3Bot", "", folder.join("bot"));
    let thread = bot.prepare().await.unwrap();
    assert_eq!(bot.thread(), Some(here(&thread)));
    let outcome = bot.ask("Hello", &Input::Spoken, Context::default(), |_| ()).await.unwrap();
    assert_eq!((outcome.ending, outcome.text.as_str()), (Ending::Finished, answer));
    assert_eq!(bot.prepare().await, Ok(thread));
}

/// The thread asks something, which keeps it from being done until it's answered.
async fn asks(provider: &dyn Provider, thread: &ThreadRef) -> Question {
    let since = Instant::now();
    let snapshot = loop {
        let snapshot = provider.show(thread, 40).await.unwrap();
        if snapshot.thread.pending_request_count.unwrap_or(0) > 0 {
            break snapshot;
        }
        assert!(since.elapsed() < Duration::from_secs(5), "it never asked: {snapshot:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert_eq!(snapshot.thread.pending_request_count, Some(1));
    assert!(!FINISHED.contains(&snapshot.thread.status.as_str()), "{snapshot:?}");
    let mut questions = provider.questions(thread).await.unwrap();
    assert_eq!(questions.len(), 1);
    let question = questions.remove(0);
    assert_eq!(question.asked.iter().map(|asked| asked.question.as_str()).collect::<Vec<_>>(), ["Which color?"]);
    question
}

/// `gone` is a thread that isn't there.
async fn a_missing_thread_is_said_so(provider: &dyn Provider, gone: &ThreadRef) {
    let missing = |error: Error| assert!(matches!(error, Error::MissingThread(_)), "{error:?}");
    missing(provider.show(gone, 5).await.unwrap_err());
    missing(provider.send(gone, "Hi", Mode::Queue, &[]).await.unwrap_err());
    missing(provider.questions(gone).await.unwrap_err());
    if provider.can().archives {
        missing(provider.archive(gone, true).await.unwrap_err());
    }
}

/// What `can()` leaves out fails, even for a thread that is there.
async fn what_it_cannot_do_fails(provider: &dyn Provider, thread: &ThreadRef) {
    let can = provider.can();
    if !can.other_computers {
        let far = ThreadRef { id: thread.id.clone(), environment: Some("elsewhere".into()) };
        assert!(provider.show(&far, 5).await.is_err());
        assert!(provider.send(&far, "Hi", Mode::Queue, &[]).await.is_err());
    }
    if !can.archives {
        assert!(provider.archive(thread, true).await.is_err());
        assert!(provider.archive(thread, false).await.is_err());
    }
}

// MARK: T3 Code

/// A stand-in for the `t3` command. It writes down what it was asked, and starts thread "chat" with run "turn",
/// which the stand-in server answers.
fn fake_t3(folder: &Path) -> PathBuf {
    let (name, script) = if cfg!(windows) {
        (
            "t3.cmd",
            "@echo off\r\necho %*>> \"%~dp0t3.log\"\r\nif \"%1 %2\"==\"thread start\" echo {\"threadId\": \"chat\", \"runId\": \"turn\"}\r\n",
        )
    } else {
        (
            "t3",
            "#!/bin/sh\necho \"$*\" >> \"$(dirname \"$0\")/t3.log\"\ncat > /dev/null\n\
             [ \"$1 $2\" != \"thread start\" ] || echo '{\"threadId\": \"chat\", \"runId\": \"turn\"}'\n",
        )
    };
    let t3 = folder.join(name);
    std::fs::write(&t3, script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&t3, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    t3
}

/// T3 Code through its stand-ins, connected unless `server` is nothing.
fn t3_code(folder: &Path, server: Option<&TestServer>) -> T3Client {
    let mut client = T3Client::new(Some(fake_t3(folder))).unwrap();
    client.connection = server.map(TestServer::connection);
    client
}

#[tokio::test]
async fn t3_code_starts_a_thread_whose_run_answers_and_changes_its_model() {
    let (server, folder) = (TestServer::start().await, tempfile::tempdir().unwrap());
    let t3 = t3_code(folder.path(), Some(&server));
    let thread = starts_a_thread_whose_run_answers(&t3, folder.path(), "Received.").await;
    Provider::configure(&t3, &thread, &model("other")).await.unwrap();
    let log = std::fs::read_to_string(folder.path().join("t3.log")).unwrap();
    assert!(log.contains("thread configure chat --provider local --model other"), "{log}");
}

#[tokio::test]
async fn t3_code_carries_a_bots_conversation() {
    let (server, folder) = (TestServer::start().await, tempfile::tempdir().unwrap());
    talks_through_a_brain(Arc::new(t3_code(folder.path(), Some(&server))), folder.path(), "Received.").await;
}

/// The way T3 Code shows a question: the turn still running, with a request pending.
#[tokio::test]
async fn t3_code_tells_what_a_thread_asks() {
    let answer = |output| Some((200, "application/json", json!({"result": {"structuredContent": output}}).to_string()));
    let server = TestServer::scripted(move |request| match (request.tool().as_str(), request.args()["action"].as_str()) {
        ("t3_thread_read", _) => answer(json!({
            "thread": {"status": "running", "latestRunId": "turn", "pendingRequestCount": 1}, "items": [],
        })),
        ("t3_pending_request", Some("list")) => answer(json!({"requestIds": ["r1"]})),
        ("t3_pending_request", Some("read")) => answer(json!({"questions": [{
            "id": "color", "question": "Which color?", "options": [{"label": "Blue"}], "multiSelect": false,
        }]})),
        _ => None,
    })
    .await;
    let folder = tempfile::tempdir().unwrap();
    assert_eq!(asks(&t3_code(folder.path(), Some(&server)), &here("chat")).await.request, "r1");
}

#[tokio::test]
async fn t3_code_says_a_thread_is_missing_and_fails_what_it_cannot_do() {
    let (server, folder) = (TestServer::start().await, tempfile::tempdir().unwrap());
    a_missing_thread_is_said_so(&t3_code(folder.path(), Some(&server)), &here("gone")).await;
    let unconnected = t3_code(folder.path(), None);
    assert!(!unconnected.can().archives && !unconnected.can().other_computers);
    what_it_cannot_do_fails(&unconnected, &here("chat")).await;
}

// MARK: Direct

/// An agent that follows a script, so its threads can be driven. A message starting with "slow" is worked on until
/// `release`, "ask" asks which color, "approve" asks to run a command, and anything else is answered right away.
#[derive(Default)]
struct Script {
    release: Notify,
    /// Each reply to a request that was open, with that request's id.
    replies: Mutex<Vec<(String, Reply)>>,
    /// Every model it was told to use, the first from when it opened.
    models: Mutex<Vec<String>>,
    interrupts: AtomicUsize,
    count: AtomicUsize,
}

struct Scripted(Arc<Script>);

/// What a session is in the middle of.
struct Working {
    message: String,
    request: Option<String>,
    is_slow: bool,
}

impl Agent for Scripted {
    fn permissions(&self) -> &'static [Permission] {
        &[Permission::Ask, Permission::AcceptEdits]
    }

    fn check(&self) -> BoxFuture<'_, Result<Found>> {
        async { Ok(Found { name: "Script 1.0".into(), models: vec![model("test"), model("other")] }) }.boxed()
    }

    fn open(&self, opening: Opening) -> BoxFuture<'_, Result<Session>> {
        let script = self.0.clone();
        async move {
            script.models.lock().unwrap().push(opening.model.slug);
            let (commands, heard) = unbounded_channel();
            let (tell, happenings) = unbounded_channel();
            tokio::spawn(script.converse(heard, tell));
            Ok(Session { commands, happenings })
        }
        .boxed()
    }
}

impl Script {
    fn next(&self) -> usize {
        self.count.fetch_add(1, Ordering::SeqCst)
    }

    fn allowed(&self) -> Vec<String> {
        let replies = self.replies.lock().unwrap();
        replies.iter().filter(|(_, reply)| *reply == Reply::Allow).map(|(request, _)| request.clone()).collect()
    }

    async fn converse(self: Arc<Self>, mut commands: UnboundedReceiver<Command>, tell: UnboundedSender<Happening>) {
        let say = |happening| _ = tell.send(happening);
        let finish = |working: Working, piece: &str| {
            say(Happening::Text { message: working.message, piece: piece.into() });
            say(Happening::Finished(Turn::Completed));
        };
        let (mut waiting, mut working) = (VecDeque::<String>::new(), None::<Working>);
        loop {
            if working.is_none()
                && let Some(text) = waiting.pop_front()
            {
                working = self.begin(&text, &say);
                continue;
            }
            let is_slow = working.as_ref().is_some_and(|working| working.is_slow);
            let command = tokio::select! {
                command = commands.recv() => command,
                _ = self.release.notified(), if is_slow => {
                    finish(working.take().unwrap(), " Done.");
                    continue;
                }
            };
            match command {
                None => break,
                Some(Command::Say { text, .. }) => waiting.push_back(text),
                Some(Command::Reply { request, reply }) => {
                    if working.as_ref().and_then(|working| working.request.as_ref()) != Some(&request) {
                        continue;
                    }
                    self.replies.lock().unwrap().push((request, reply.clone()));
                    let piece = match reply {
                        Reply::Answers(answers) => format!("Answered {}.", answers.into_values().flatten().collect::<String>()),
                        Reply::Allow => "Allowed.".into(),
                        Reply::Decline => "Declined.".into(),
                    };
                    finish(working.take().unwrap(), &piece);
                }
                Some(Command::Interrupt) => {
                    self.interrupts.fetch_add(1, Ordering::SeqCst);
                    if let Some(stopped) = working.take() {
                        if let Some(request) = stopped.request {
                            say(Happening::Withdrawn(request));
                        }
                        say(Happening::Finished(Turn::Interrupted));
                    }
                }
                Some(Command::Use(model)) => self.models.lock().unwrap().push(model.slug),
            }
        }
        say(Happening::Gone(None));
    }

    fn begin(&self, text: &str, say: &impl Fn(Happening)) -> Option<Working> {
        say(Happening::Began);
        let number = self.next();
        let message = format!("message-{number}");
        let asking = |ask| {
            let request = format!("request-{number}");
            say(Happening::Asks(Request { id: request.clone(), ask }));
            Some(Working { message: message.clone(), request: Some(request), is_slow: false })
        };
        match text.split_whitespace().next().unwrap_or_default() {
            "slow" => {
                say(Happening::Text { message: message.clone(), piece: "Working on it.".into() });
                Some(Working { message, request: None, is_slow: true })
            }
            "ask" => asking(Ask::Questions(vec![Asked {
                id: "color".into(),
                question: "Which color?".into(),
                options: vec![Choice { label: "Blue".into() }],
                multi_select: false,
            }])),
            "approve" => asking(Ask::Approval {
                tool: "Bash".into(),
                input: json!({"command": "cargo clean"}),
                about: Some("Clean the build".into()),
            }),
            _ => {
                // In two pieces of one message.
                let first = text.lines().next().unwrap_or_default();
                say(Happening::Text { message: message.clone(), piece: "Answer to ".into() });
                say(Happening::Text { message, piece: format!("{first}.") });
                say(Happening::Finished(Turn::Completed));
                None
            }
        }
    }
}

/// `Direct` with a scripted agent, keeping its threads in a folder of its own, which is also where they work.
fn direct() -> (Arc<Direct>, Arc<Script>, tempfile::TempDir) {
    let (script, folder) = (Arc::new(Script::default()), tempfile::tempdir().unwrap());
    let direct = Direct::new(Arc::new(Scripted(script.clone())), &folder.path().join("threads"));
    (direct, script, folder)
}

/// The request open in that thread, once there is one.
async fn waiting(direct: &Direct, thread: &ThreadRef) -> Request {
    let since = Instant::now();
    loop {
        if let Some(open) = direct.waiting().into_iter().find(|open| open.thread == thread.id) {
            return open.request;
        }
        assert!(since.elapsed() < Duration::from_secs(5), "nothing was asked in {}", thread.id);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn direct_threads_answer_each_message_in_its_own_run_with_the_model_they_are_given() {
    let (direct, script, folder) = direct();
    let thread = starts_a_thread_whose_run_answers(&*direct, folder.path(), "Answer to one.").await;
    let two = send(&*direct, &thread, "two", Mode::Queue).await;
    assert_eq!(reply(&finished(&*direct, &thread, &two).await, &two), "Answer to two.");
    direct.configure(&thread, &model("other")).await.unwrap();
    let three = send(&*direct, &thread, "three", Mode::Queue).await;
    let snapshot = finished(&*direct, &thread, &three).await;
    assert_eq!(script.models.lock().unwrap().last().map(String::as_str), Some("other"));

    let mut runs = snapshot.messages.iter().filter_map(|message| message.run_id.clone()).collect::<Vec<_>>();
    runs.dedup();
    assert_eq!(runs.len(), 3, "{snapshot:?}");
    let newest = direct.show(&thread, 3).await.unwrap().messages;
    let newest = newest.iter().map(|message| (message.role.as_str(), message.text.as_str())).collect::<Vec<_>>();
    assert_eq!(newest, [("assistant", "Answer to two."), ("user", "three"), ("assistant", "Answer to three.")]);
}

#[tokio::test]
async fn direct_carries_a_bots_conversation() {
    let (direct, _, folder) = direct();
    talks_through_a_brain(direct, folder.path(), "Answer to Hello.").await;
}

#[tokio::test]
async fn direct_answers_a_queued_message_after_and_a_restart_instead() {
    let (direct, script, folder) = direct();
    let (thread, one) = start(&*direct, folder.path(), "slow one").await;
    let two = send(&*direct, &thread, "two", Mode::Queue).await;
    assert_ne!(one, two);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let snapshot = direct.show(&thread, 40).await.unwrap();
    assert!(!FINISHED.contains(&snapshot.thread.status.as_str()) && reply(&snapshot, &two).is_empty(), "{snapshot:?}");
    script.release.notify_one();
    let snapshot = finished(&*direct, &thread, &two).await;
    assert_eq!((reply(&snapshot, &one).as_str(), reply(&snapshot, &two).as_str()), ("Working on it. Done.", "Answer to two."));
    let at = |run: &str| {
        snapshot.messages.iter().position(|message| message.role == "assistant" && message.run_id.as_deref() == Some(run))
    };
    assert!(at(&one) < at(&two));

    let (thread, one) = start(&*direct, folder.path(), "slow one").await;
    let since = Instant::now();
    while reply(&direct.show(&thread, 40).await.unwrap(), &one).is_empty() {
        assert!(since.elapsed() < Duration::from_secs(5), "it never began");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let two = send(&*direct, &thread, "two", Mode::Restart).await;
    let snapshot = finished(&*direct, &thread, &two).await;
    assert_eq!((reply(&snapshot, &one).as_str(), reply(&snapshot, &two).as_str()), ("Working on it.", "Answer to two."));
    assert_eq!(script.interrupts.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn direct_says_a_thread_is_missing_puts_threads_away_and_fails_what_it_cannot_do() {
    let (direct, _, folder) = direct();
    a_missing_thread_is_said_so(&*direct, &here("gone")).await;
    assert!(matches!(direct.configure(&here("gone"), &model("other")).await, Err(Error::MissingThread(_))));

    let thread = starts_a_thread_whose_run_answers(&*direct, folder.path(), "Answer to one.").await;
    what_it_cannot_do_fails(&*direct, &thread).await;
    assert!(direct.can().archives);
    let archived = async || direct.show(&thread, 5).await.unwrap().thread.archived;
    direct.archive(&thread, true).await.unwrap();
    assert_eq!(archived().await, Some(true));
    direct.archive(&thread, false).await.unwrap();
    assert_ne!(archived().await, Some(true));
    let two = send(&*direct, &thread, "two", Mode::Queue).await;
    assert_eq!(reply(&finished(&*direct, &thread, &two).await, &two), "Answer to two.");
}

/// Nothing an agent asks is ever allowed but by the user, and anything can be turned down.
#[tokio::test]
async fn direct_only_allows_what_the_user_allows() {
    let (direct, script, folder) = direct();
    let (asking, _) = start(&*direct, folder.path(), "ask").await;
    let question = asks(&*direct, &asking).await;
    assert_eq!(question.request, waiting(&direct, &asking).await.id);
    direct.respond(&asking.id, &question.request, Reply::Decline).unwrap();

    let (thread, _) = start(&*direct, folder.path(), "approve").await;
    let approval = waiting(&direct, &thread).await;
    assert!(matches!(&approval.ask, Ask::Approval { tool, .. } if tool == "Bash"), "{approval:?}");
    assert_eq!(direct.questions(&thread).await.unwrap(), []);
    let snapshot = direct.show(&thread, 5).await.unwrap();
    assert_eq!(snapshot.thread.pending_request_count, Some(1));
    assert!(!FINISHED.contains(&snapshot.thread.status.as_str()), "{snapshot:?}");
    tokio::time::sleep(Duration::from_millis(300)).await;
    send(&*direct, &thread, "Hi", Mode::Auto).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    direct.interrupt(&thread.id).await.unwrap();
    assert!(direct.respond(&thread.id, &approval.id, Reply::Allow).is_err());

    let (declined, _) = start(&*direct, folder.path(), "approve").await;
    let turned_down = waiting(&direct, &declined).await;
    direct.respond(&declined.id, &turned_down.id, Reply::Decline).unwrap();
    let (allowed, run) = start(&*direct, folder.path(), "approve").await;
    let yes = waiting(&direct, &allowed).await;
    direct.respond(&allowed.id, &yes.id, Reply::Allow).unwrap();
    assert_eq!(reply(&finished(&*direct, &allowed, &run).await, &run), "Allowed.");
    let (left, _) = start(&*direct, folder.path(), "approve").await;
    waiting(&direct, &left).await;
    direct.close().await;
    tokio::time::sleep(Duration::from_millis(200)).await;

    assert_eq!(script.allowed(), [yes.id]);
    let replies = script.replies.lock().unwrap().clone();
    for (request, answer) in [(&question.request, Reply::Decline), (&turned_down.id, Reply::Decline)] {
        assert!(replies.contains(&(request.clone(), answer)), "{replies:?}");
    }
}
