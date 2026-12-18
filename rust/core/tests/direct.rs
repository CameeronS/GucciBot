//! Threads that T3Bot runs itself, with a scripted agent in place of a real program.

use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use futures_util::future::{BoxFuture, FutureExt};
use serde_json::{Value, json};
use t3bot_core::{
    Error, Result,
    brain_model::BrainModel,
    client::{Asked, Choice, Snapshot, Started},
    connection::Mode,
    direct::{
        Agent, Ask, Command, Ending, Found, Happening, Opening, Permission, Reply, Request, Role, Session,
        threads::{Direct, Limits},
    },
    orders::ThreadRef,
    provider::{NewThread, Provider},
};
use tempfile::TempDir;
use tokio::{
    sync::mpsc::{self, UnboundedReceiver, UnboundedSender, error::TryRecvError},
    time::timeout,
};

const PATIENCE: Duration = Duration::from_secs(5);

fn model(slug: &str) -> BrainModel {
    BrainModel {
        provider: "claude".into(),
        provider_name: "Claude Code".into(),
        slug: slug.into(),
        name: slug.to_uppercase(),
        is_legacy: false,
        fast_option: Some("effort=low".into()),
    }
}

fn chat(id: &str) -> ThreadRef {
    ThreadRef { id: id.into(), environment: None }
}

/// Opens a program for every opening, after failing with the errors it's given.
struct Script {
    opened: UnboundedSender<Program>,
    failures: Mutex<Vec<Error>>,
}

/// One program the script opened, as the test drives it.
struct Program {
    opening: Opening,
    commands: UnboundedReceiver<Command>,
    happenings: UnboundedSender<Happening>,
}

impl Program {
    async fn next(&mut self) -> Command {
        timeout(PATIENCE, self.commands.recv()).await.expect("no command came").expect("the program was closed")
    }

    fn says(&self, happening: Happening) {
        self.happenings.send(happening).unwrap();
    }

    fn text(&self, message: &str, piece: &str) {
        self.says(Happening::Text { message: message.into(), piece: piece.into() });
    }

    /// Whether T3Bot let go of it.
    async fn is_closed(&mut self) -> bool {
        timeout(PATIENCE, async { while self.commands.recv().await.is_some() {} }).await.is_ok()
    }
}

impl Agent for Script {
    fn permissions(&self) -> &'static [Permission] {
        &[Permission::Ask, Permission::Auto]
    }

    fn check(&self) -> BoxFuture<'_, Result<Found>> {
        async { Ok(Found { name: "Script 1.0".into(), models: vec![model("sonnet"), model("opus")] }) }.boxed()
    }

    fn open(&self, opening: Opening) -> BoxFuture<'_, Result<Session>> {
        async move {
            if let Some(error) = self.failures.lock().unwrap().pop() {
                return Err(error);
            }
            let (commands, commands_in) = mpsc::unbounded_channel();
            let (happenings_out, happenings) = mpsc::unbounded_channel();
            _ = self.opened.send(Program { opening, commands: commands_in, happenings: happenings_out });
            Ok(Session { commands, happenings })
        }
        .boxed()
    }
}

struct Setup {
    direct: Arc<Direct>,
    programs: UnboundedReceiver<Program>,
    agent: Arc<Script>,
    folder: TempDir,
    project: PathBuf,
}

impl Setup {
    fn new(limits: Limits) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let (opened, programs) = mpsc::unbounded_channel();
        let agent = Arc::new(Script { opened, failures: Mutex::new(vec![]) });
        let direct = Direct::with_limits(agent.clone(), &folder.path().join("threads"), limits);
        let project = folder.path().join("app");
        fs::create_dir_all(&project).unwrap();
        direct.allow(vec![project.clone()], Permission::Ask);
        Self { direct, programs, agent, folder, project }
    }

    fn usual() -> Self {
        Self::new(Limits::default())
    }

    /// The same threads, as T3Bot finds them after a restart.
    fn restarted(&self) -> Arc<Direct> {
        let direct = Direct::new(self.agent.clone(), &self.folder.path().join("threads"));
        direct.allow(vec![self.project.clone()], Permission::Ask);
        direct
    }

    async fn launch(&self, message: &str) -> Started {
        let model = model("sonnet");
        let new = NewThread { folder: &self.project, title: "Fix the app", model: &model, message };
        self.direct.launch(new).unwrap()
    }

    async fn program(&mut self) -> Program {
        timeout(PATIENCE, self.programs.recv()).await.expect("no program opened").unwrap()
    }

    /// A thread whose first turn has begun, and its program.
    async fn busy(&mut self) -> (Started, Program) {
        let started = self.launch("Fix it").await;
        let mut program = self.program().await;
        assert_eq!(program.next().await, say("Fix it"));
        program.says(Happening::Began);
        until(&self.direct, &started.thread_id, |now| now.thread.status == "running").await;
        (started, program)
    }

    async fn send(&self, thread: &str, message: &str, mode: Mode) -> Started {
        self.direct.send(&chat(thread), message, mode, &[]).await.unwrap()
    }
}

fn say(text: &str) -> Command {
    Command::Say { text: text.into(), images: vec![] }
}

/// The thread once it's as wanted.
async fn until(direct: &Direct, thread: &str, is_it: impl Fn(&Snapshot) -> bool) -> Snapshot {
    let waited = timeout(PATIENCE, async {
        loop {
            let now = direct.show(&chat(thread), 50).await.unwrap();
            if is_it(&now) {
                return now;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });
    waited.await.unwrap_or_else(|_| panic!("the thread never got there: {:?}", direct.show(&chat(thread), 50).now_or_never()))
}

fn said(snapshot: &Snapshot) -> Vec<(String, String, String)> {
    let messages = snapshot.messages.iter();
    messages.map(|message| (message.role.clone(), message.run_id.clone().unwrap(), message.text.clone())).collect()
}

fn line(role: &str, run: &Option<String>, text: &str) -> (String, String, String) {
    (role.into(), run.clone().unwrap(), text.into())
}

fn question(id: &str) -> Request {
    let options = vec![Choice { label: "Blue".into() }, Choice { label: "Green".into() }];
    let asked = Asked { id: "colour".into(), question: "Which colour?".into(), options, multi_select: false };
    Request { id: id.into(), ask: Ask::Questions(vec![asked]) }
}

fn approval(id: &str) -> Request {
    Request { id: id.into(), ask: Ask::Approval { tool: "Bash".into(), input: json!({"command": "rm -r build"}), about: None } }
}

fn answer(text: &str) -> Reply {
    Reply::Answers(BTreeMap::from([("colour".into(), vec![text.into()])]))
}

#[tokio::test]
async fn a_message_runs_at_once_and_its_text_shows_while_it_streams() {
    let mut setup = Setup::usual();
    let started = setup.launch("Fix it").await;
    let mut program = setup.program().await;
    assert_eq!(program.opening.conversation, started.thread_id);
    assert!(!program.opening.is_resuming);
    assert!(matches!(program.opening.role, Role::Work(Permission::Ask)));
    assert_eq!(program.next().await, say("Fix it"));
    assert!(setup.direct.is_busy());

    program.says(Happening::Began);
    program.text("m1", "Hel");
    let run = &started.run_id;
    let now = until(&setup.direct, &started.thread_id, |now| now.messages.len() == 2).await;
    assert_eq!(said(&now), [line("user", run, "Fix it"), line("assistant", run, "Hel")]);
    program.text("m1", "lo.");
    program.text("m2", "Done.");
    program.says(Happening::Finished(Ending::Completed));

    let now = until(&setup.direct, &started.thread_id, |now| now.thread.status == "completed").await;
    assert_eq!(now.thread.latest_run_id, started.run_id);
    let expected = [line("user", run, "Fix it"), line("assistant", run, "Hello."), line("assistant", run, "Done.")];
    assert_eq!(said(&now), expected);
    assert_eq!(said(&setup.direct.show(&chat(&started.thread_id), 1).await.unwrap()), [line("assistant", run, "Done.")]);
    assert!(!setup.direct.is_busy());
}

#[tokio::test]
async fn threads_only_work_in_the_projects_the_user_allowed() {
    let mut setup = Setup::usual();
    let elsewhere = setup.folder.path().join("elsewhere");
    let model = model("sonnet");
    let new = |message| NewThread { folder: &elsewhere, title: "Sneaky", model: &model, message };
    assert!(setup.direct.launch(new("Hi")).is_err());
    assert!(setup.programs.try_recv().is_err());

    let bot = setup.direct.start(new("You are a bot.")).await.unwrap();
    let program = setup.program().await;
    assert!(matches!(program.opening.role, Role::Bot(_)));
    assert_eq!(program.opening.folder, elsewhere);
    let projects: Vec<_> = setup.direct.projects().into_iter().map(|project| project.workspace_root.unwrap()).collect();
    assert_eq!(projects, [setup.project.to_string_lossy()]);

    let work = setup.launch("Fix it").await;
    let threads: Vec<_> = setup.direct.threads().into_iter().map(|thread| thread.thread_id).collect();
    assert_eq!(threads, [work.thread_id]);
    assert!(!threads.contains(&bot.thread_id));
}

#[tokio::test]
async fn a_queued_message_waits_for_the_turn_with_its_own_run() {
    let mut setup = Setup::usual();
    let (started, mut program) = setup.busy().await;
    let queued = setup.send(&started.thread_id, "Then this", Mode::Queue).await;
    assert_ne!(queued.run_id, started.run_id);
    let now = setup.direct.show(&chat(&started.thread_id), 50).await.unwrap();
    assert_eq!((now.thread.status.as_str(), &now.thread.latest_run_id), ("running", &started.run_id));
    assert_eq!(program.commands.try_recv(), Err(TryRecvError::Empty));

    program.says(Happening::Finished(Ending::Completed));
    assert_eq!(program.next().await, say("Then this"));
    let now = until(&setup.direct, &started.thread_id, |now| now.thread.latest_run_id == queued.run_id).await;
    assert_eq!(now.thread.status, "running");
    program.says(Happening::Began);
    program.says(Happening::Finished(Ending::Completed));
    until(&setup.direct, &started.thread_id, |now| now.thread.status == "completed").await;
}

#[tokio::test]
async fn restarting_stops_the_turn_and_goes_before_what_was_queued() {
    let mut setup = Setup::usual();
    let (started, mut program) = setup.busy().await;
    let thread = &started.thread_id;
    let later = setup.send(thread, "Later", Mode::Queue).await;
    let now = setup.send(thread, "Now", Mode::Restart).await;
    assert_eq!(program.next().await, Command::Interrupt);
    // It's still the old turn until the agent has stopped.
    let snapshot = setup.direct.show(&chat(thread), 50).await.unwrap();
    assert_eq!((snapshot.thread.status.as_str(), &snapshot.thread.latest_run_id), ("running", &started.run_id));

    program.says(Happening::Finished(Ending::Interrupted));
    assert_eq!(program.next().await, say("Now"));
    until(&setup.direct, thread, |snapshot| snapshot.thread.latest_run_id == now.run_id).await;
    program.says(Happening::Began);
    program.says(Happening::Finished(Ending::Completed));
    assert_eq!(program.next().await, say("Later"));
    until(&setup.direct, thread, |snapshot| snapshot.thread.latest_run_id == later.run_id).await;
}

#[tokio::test]
async fn a_message_during_the_turn_goes_straight_to_the_agent() {
    let mut setup = Setup::usual();
    let (started, mut program) = setup.busy().await;
    let also = setup.send(&started.thread_id, "Also this", Mode::Auto).await;
    assert_eq!(also.run_id, started.run_id);
    assert_eq!(program.next().await, say("Also this"));

    setup.direct.configure(&chat(&started.thread_id), &model("opus")).await.unwrap();
    assert_eq!(program.next().await, Command::Use(model("opus")));
}

#[tokio::test]
async fn the_agent_starting_by_itself_makes_a_new_run() {
    let mut setup = Setup::usual();
    let (started, program) = setup.busy().await;
    program.says(Happening::Background(1));
    program.says(Happening::Finished(Ending::Completed));
    let now = until(&setup.direct, &started.thread_id, |now| now.thread.status == "completed").await;
    assert_eq!(now.thread.pending_background_tasks.map(|tasks| tasks.len()), Some(1));
    assert!(setup.direct.is_busy());

    program.says(Happening::Background(0));
    program.says(Happening::Began);
    program.text("m9", "The tests passed.");
    let now = until(&setup.direct, &started.thread_id, |now| now.thread.status == "running").await;
    assert_ne!(now.thread.latest_run_id, started.run_id);
    assert_eq!(said(&now).last(), Some(&line("assistant", &now.thread.latest_run_id, "The tests passed.")));
}

#[tokio::test]
async fn a_question_keeps_the_turn_running_until_it_is_answered() {
    let mut setup = Setup::usual();
    let (started, mut program) = setup.busy().await;
    let (direct, thread) = (&setup.direct, &started.thread_id);
    let mut changes = direct.changes();
    changes.mark_unchanged();
    program.says(Happening::Asks(question("r1")));
    let now = until(direct, thread, |now| now.thread.pending_request_count == Some(1)).await;
    assert_eq!(now.thread.status, "running");
    assert!(changes.has_changed().unwrap());
    let questions = direct.questions(&chat(thread)).await.unwrap();
    assert_eq!((questions.len(), questions[0].request.as_str()), (1, "r1"));

    assert!(direct.respond(thread, "r1", Reply::Allow).is_err());
    let wrong = Reply::Answers(BTreeMap::from([("size".into(), vec!["Big".into()])]));
    assert!(direct.respond(thread, "r1", wrong).is_err());
    direct.respond(thread, "r1", answer("Blue")).unwrap();
    assert_eq!(program.next().await, Command::Reply { request: "r1".into(), reply: answer("Blue") });
    let now = direct.show(&chat(thread), 1).await.unwrap();
    assert_eq!(now.thread.pending_request_count, Some(0));
    assert!(direct.respond(thread, "r1", answer("Blue")).is_err());
}

#[tokio::test]
async fn nothing_is_allowed_unless_the_user_allows_it() {
    let mut setup = Setup::usual();
    let (started, mut program) = setup.busy().await;
    let (direct, thread) = (&setup.direct, &started.thread_id);
    program.says(Happening::Asks(approval("a1")));
    program.says(Happening::Asks(approval("a2")));
    program.says(Happening::Asks(question("q1")));
    until(direct, thread, |now| now.thread.pending_request_count == Some(3)).await;
    let waiting: Vec<_> = direct.waiting().into_iter().map(|waiting| (waiting.title, waiting.request.id)).collect();
    let title = "Fix the app".to_string();
    assert_eq!(waiting, [(title.clone(), "a1".into()), (title.clone(), "a2".into()), (title, "q1".into())]);
    assert_eq!(direct.questions(&chat(thread)).await.unwrap().len(), 1);

    assert!(direct.respond(thread, "a1", answer("Blue")).is_err());
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(program.commands.try_recv(), Err(TryRecvError::Empty));
    direct.respond(thread, "a1", Reply::Allow).unwrap();
    assert_eq!(program.next().await, Command::Reply { request: "a1".into(), reply: Reply::Allow });
    direct.respond(thread, "q1", Reply::Decline).unwrap();
    assert_eq!(program.next().await, Command::Reply { request: "q1".into(), reply: Reply::Decline });

    program.says(Happening::Withdrawn("a2".into()));
    until(direct, thread, |now| now.thread.pending_request_count == Some(0)).await;
    assert!(direct.waiting().is_empty());
}

#[tokio::test]
async fn a_program_that_ends_fails_its_run_and_the_next_message_picks_up_the_conversation() {
    let mut setup = Setup::usual();
    let (started, program) = setup.busy().await;
    let thread = &started.thread_id;
    program.says(Happening::Asks(approval("a1")));
    program.says(Happening::Gone(Some("It crashed.".into())));
    let now = until(&setup.direct, thread, |now| now.thread.status == "failed").await;
    assert_eq!(now.thread.pending_request_count, Some(0));
    assert_eq!(said(&now).last(), Some(&line("assistant", &started.run_id, "It crashed.")));
    assert!(setup.direct.waiting().is_empty());

    let again = setup.send(thread, "Try again", Mode::Queue).await;
    let mut program = setup.program().await;
    assert!(program.opening.is_resuming);
    assert_eq!(program.next().await, say("Try again"));
    until(&setup.direct, thread, |now| now.thread.latest_run_id == again.run_id).await;
}

#[tokio::test]
async fn a_problem_the_agent_already_said_is_shown_once() {
    let mut setup = Setup::usual();
    let (started, program) = setup.busy().await;
    program.text("m1", "API Error: the limit is reached.");
    program.says(Happening::Finished(Ending::Failed("API Error: the limit is reached.".into())));
    let now = until(&setup.direct, &started.thread_id, |now| now.thread.status == "failed").await;
    let run = &started.run_id;
    assert_eq!(said(&now), [line("user", run, "Fix it"), line("assistant", run, "API Error: the limit is reached.")]);
}

#[tokio::test]
async fn words_the_agent_got_during_a_turn_get_their_own_turn_before_what_was_queued() {
    let mut setup = Setup::usual();
    let (started, mut program) = setup.busy().await;
    let thread = &started.thread_id;
    setup.send(thread, "Also this", Mode::Auto).await;
    assert_eq!(program.next().await, say("Also this"));
    let restarted = setup.send(thread, "Now", Mode::Restart).await;
    assert_eq!(program.next().await, Command::Interrupt);
    program.says(Happening::Finished(Ending::Interrupted));
    program.says(Happening::Began);
    program.text("m2", "About that too.");
    let leftover =
        until(&setup.direct, thread, |now| now.thread.status == "running" && now.thread.latest_run_id != started.run_id).await;
    assert_ne!(leftover.thread.latest_run_id, restarted.run_id);
    assert_eq!(program.commands.try_recv(), Err(TryRecvError::Empty));

    program.says(Happening::Finished(Ending::Completed));
    assert_eq!(program.next().await, say("Now"));
    until(&setup.direct, thread, |now| now.thread.latest_run_id == restarted.run_id).await;
}

#[tokio::test]
async fn interrupting_waits_until_the_turn_has_stopped() {
    let mut setup = Setup::usual();
    let (started, mut program) = setup.busy().await;
    let agent = async {
        assert_eq!(program.next().await, Command::Interrupt);
        tokio::time::sleep(Duration::from_millis(50)).await;
        program.says(Happening::Gone(None));
    };
    let (stopped, ()) = tokio::join!(setup.direct.interrupt(&started.thread_id), agent);
    stopped.unwrap();
    let now = setup.direct.show(&chat(&started.thread_id), 1).await.unwrap();
    assert_eq!(now.thread.status, "interrupted");
}

#[tokio::test]
async fn a_first_opening_that_failed_is_not_resumed() {
    let mut setup = Setup::usual();
    *setup.agent.failures.lock().unwrap() = vec![Error::new("It isn't signed in.")];
    let model = model("sonnet");
    let new = NewThread { folder: &setup.project, title: "Fix the app", model: &model, message: "Fix it" };
    let thread = setup.direct.launch(new).unwrap().thread_id;
    let now = until(&setup.direct, &thread, |now| now.thread.status == "failed").await;
    assert_eq!(now.messages.last().unwrap().text, "It isn't signed in.");

    setup.send(&thread, "Again", Mode::Queue).await;
    let mut program = setup.program().await;
    assert!(!program.opening.is_resuming);
    assert_eq!(program.next().await, say("Again"));
}

#[tokio::test]
async fn a_conversation_the_agent_no_longer_has_is_missing_for_the_message_that_needed_it() {
    let mut setup = Setup::usual();
    let (started, program) = setup.busy().await;
    program.says(Happening::Finished(Ending::Completed));
    program.says(Happening::Gone(Some("Closed.".into())));
    until(&setup.direct, &started.thread_id, |now| now.thread.status == "completed").await;
    *setup.agent.failures.lock().unwrap() = vec![Error::MissingThread("It no longer has this conversation.".into())];
    let sent = setup.direct.send(&chat(&started.thread_id), "Hello?", Mode::Queue, &[]).await;
    assert!(matches!(sent, Err(Error::MissingThread(_))), "{sent:?}");
}

#[tokio::test]
async fn an_idle_program_closes_unless_work_runs_in_the_background() {
    let mut setup = Setup::new(Limits { programs: 6, idle: Duration::from_millis(50) });
    let (started, mut program) = setup.busy().await;
    program.says(Happening::Background(1));
    program.says(Happening::Finished(Ending::Completed));
    until(&setup.direct, &started.thread_id, |now| now.thread.status == "completed").await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(program.commands.try_recv(), Err(TryRecvError::Empty));

    // What runs in the background may ask between turns, and then the user is waited for.
    program.says(Happening::Background(0));
    program.says(Happening::Asks(approval("a1")));
    let now = until(&setup.direct, &started.thread_id, |now| now.thread.pending_request_count == Some(1)).await;
    assert_eq!(now.thread.status, "completed");
    assert!(setup.direct.is_busy());
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(program.commands.try_recv(), Err(TryRecvError::Empty));

    setup.direct.respond(&started.thread_id, "a1", Reply::Decline).unwrap();
    assert_eq!(program.next().await, Command::Reply { request: "a1".into(), reply: Reply::Decline });
    assert!(program.is_closed().await);
    setup.send(&started.thread_id, "More", Mode::Queue).await;
    let mut program = setup.program().await;
    assert!(program.opening.is_resuming);
    assert_eq!(program.next().await, say("More"));
}

#[tokio::test]
async fn only_so_many_programs_are_open_at_once() {
    let mut setup = Setup::new(Limits { programs: 2, idle: Duration::from_secs(600) });
    let (first, mut idle) = setup.busy().await;
    idle.says(Happening::Finished(Ending::Completed));
    until(&setup.direct, &first.thread_id, |now| now.thread.status == "completed").await;
    let (_, mut busy) = setup.busy().await;

    // A third closes the one that has nothing to do.
    let (_, third) = setup.busy().await;
    assert!(idle.is_closed().await);

    // With every program busy, the next waits its turn.
    let waiting = setup.launch("Wait").await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let now = setup.direct.show(&chat(&waiting.thread_id), 1).await.unwrap();
    assert_eq!((now.thread.status.as_str(), &now.thread.latest_run_id), ("queued", &waiting.run_id));
    assert!(setup.programs.try_recv().is_err());

    busy.says(Happening::Finished(Ending::Completed));
    let mut program = setup.program().await;
    assert_eq!(program.opening.conversation, waiting.thread_id);
    assert_eq!(program.next().await, say("Wait"));
    assert!(busy.is_closed().await);
    drop(third);
}

#[tokio::test]
async fn quitting_ends_every_program() {
    let mut setup = Setup::usual();
    let (started, program) = setup.busy().await;
    setup.direct.close().await;
    assert!(program.happenings.is_closed());
    let now = setup.direct.show(&chat(&started.thread_id), 1).await.unwrap();
    assert_eq!(now.thread.status, "interrupted");
    assert!(!setup.direct.is_busy());
}

#[tokio::test]
async fn quitting_ends_a_program_that_is_still_opening() {
    let mut setup = Setup::usual();
    let started = setup.launch("Fix it").await;
    setup.direct.close().await;
    _ = setup.direct.send(&chat(&started.thread_id), "Anyone there?", Mode::Queue, &[]).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(setup.programs.try_recv().is_err());
}

#[tokio::test]
async fn threads_go_on_after_a_restart() {
    let mut setup = Setup::usual();
    let (started, program) = setup.busy().await;
    let thread = &started.thread_id;
    setup.direct.rename(thread, "Fix the login").unwrap();
    program.text("m1", "Looking.");
    program.says(Happening::Asks(question("q1")));
    until(&setup.direct, thread, |now| now.thread.pending_request_count == Some(1)).await;
    let broken = setup.folder.path().join("threads").join("broken.json");
    fs::write(&broken, "{").unwrap();

    let direct = setup.restarted();
    let now = direct.show(&chat(thread), 50).await.unwrap();
    assert_eq!(now.thread.status, "interrupted");
    assert_eq!(now.thread.title.as_deref(), Some("Fix the login"));
    assert_eq!(now.thread.pending_request_count, Some(0));
    let run = &started.run_id;
    assert_eq!(said(&now), [line("user", run, "Fix it"), line("assistant", run, "Looking.")]);
    assert_eq!(fs::read_to_string(&broken).unwrap(), "{");
    assert_eq!(direct.threads().len(), 1);

    direct.send(&chat(thread), "Go on", Mode::Queue, &[]).await.unwrap();
    let program = setup.program().await;
    assert!(program.opening.is_resuming);
    assert_eq!(program.opening.folder, setup.project);
}

#[tokio::test]
async fn bots_can_work_with_threads_but_never_approve() {
    let mut setup = Setup::usual();
    let model = model("sonnet");
    let bot_folder = setup.folder.path().join("bot");
    let new = NewThread { folder: &bot_folder, title: "Max", model: &model, message: "You are Max." };
    let bot = setup.direct.start(new).await.unwrap();
    let Role::Bot(tools) = setup.program().await.opening.role else { panic!("a bot got no tools") };
    let names: Vec<_> = tools.list().iter().map(|tool| tool["name"].as_str().unwrap().to_string()).collect();
    let all = ["t3_project_list", "t3_thread_list", "t3_thread_launch", "t3_thread_read"];
    let all = [&all[..], &["t3_thread_update", "t3_thread_interrupt", "t3_pending_request"]].concat();
    assert_eq!(names, all);
    let call = |name: &'static str, arguments: Value| {
        let tools = tools.clone();
        async move { tools.call(name, arguments).await.map(|text| serde_json::from_str::<Value>(&text).unwrap()) }
    };

    let project = setup.project.to_string_lossy().to_string();
    let projects = call("t3_project_list", json!({})).await.unwrap();
    assert_eq!(projects["projects"][0]["id"], project.as_str());
    let launch = |arguments| call("t3_thread_launch", arguments);
    let error = launch(json!({"projectId": "nowhere", "title": "X", "message": "Hi"})).await.unwrap_err();
    assert!(error.to_string().contains("no project nowhere"), "{error}");
    assert!(launch(json!({"projectId": project, "title": "X", "message": "Hi", "model": "gpt"})).await.is_err());

    let launched = launch(json!({"projectId": project, "title": "Login", "message": "Fix the login"})).await.unwrap();
    let mut program = setup.program().await;
    assert!(matches!(program.opening.role, Role::Work(Permission::Ask)));
    assert_eq!(program.opening.model, BrainModel { fast_option: None, ..model.clone() });
    assert_eq!(program.next().await, say("Fix the login"));
    let thread = launched["threadId"].as_str().unwrap();
    launch(json!({"projectId": "app", "title": "Other", "message": "Hi", "model": "opus"})).await.unwrap();
    assert_eq!(setup.program().await.opening.model, self::model("opus"));

    let listed = call("t3_thread_list", json!({})).await.unwrap();
    let ids: Vec<_> = listed["threads"].as_array().unwrap().iter().map(|thread| thread["threadId"].clone()).collect();
    assert!(ids.contains(&thread.into()) && !ids.contains(&bot.thread_id.clone().into()));
    assert!(call("t3_thread_read", json!({"threadId": bot.thread_id})).await.is_err());
    call("t3_thread_update", json!({"threadId": thread, "title": "Fix login"})).await.unwrap();
    let read = call("t3_thread_read", json!({"threadId": thread})).await.unwrap();
    assert_eq!((read["title"].as_str(), read["messages"][0]["text"].as_str()), (Some("Fix login"), Some("Fix the login")));

    program.says(Happening::Asks(approval("a1")));
    program.says(Happening::Asks(question("q1")));
    until(&setup.direct, thread, |now| now.thread.pending_request_count == Some(2)).await;
    let listed = call("t3_pending_request", json!({"action": "list"})).await.unwrap();
    assert_eq!(listed["requests"].as_array().unwrap().len(), 2);
    let respond = |request, answers| {
        call("t3_pending_request", json!({"action": "respond", "threadId": thread, "requestId": request, "answers": answers}))
    };
    let error = respond("a1", json!({})).await.unwrap_err();
    assert!(error.to_string().contains("Only the user can approve"), "{error}");
    let read = call("t3_pending_request", json!({"action": "read", "threadId": thread, "requestId": "q1"})).await.unwrap();
    assert_eq!(read["questions"][0]["options"], json!(["Blue", "Green"]));
    respond("q1", json!({"colour": "Blue"})).await.unwrap();
    assert_eq!(program.next().await, Command::Reply { request: "q1".into(), reply: answer("Blue") });
    assert_eq!(setup.direct.waiting().len(), 1);
}
