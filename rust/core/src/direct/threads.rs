use std::{
    collections::{BTreeSet, HashMap, VecDeque},
    fs, io,
    ops::{Deref, DerefMut},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, Weak},
    time::Duration,
};

use futures_util::future::{BoxFuture, FutureExt, join_all};
use jiff::Timestamp;
use serde::{Deserialize, Serialize, de::IgnoredAny};
use tokio::{
    sync::{
        mpsc::{UnboundedReceiver, UnboundedSender},
        watch,
    },
    task::JoinHandle,
    time::Instant,
};
use uuid::Uuid;

use super::{Agent, Ask, Command, Ending, Happening, Opening, Permission, Reply, Request, Role, Session, tools::BotTools};
use crate::{
    Error, Result,
    brain_model::BrainModel,
    chat_image::ChatImage,
    client::{Message, Question, Snapshot, Started, ThreadState},
    connection::Mode,
    orders::ThreadRef,
    overview,
    provider::{Capabilities, NewThread, Provider},
};

const QUEUED: &str = "queued";
const RUNNING: &str = "running";
const COMPLETED: &str = "completed";
const INTERRUPTED: &str = "interrupted";
const FAILED: &str = "failed";
/// How long words the agent got during a turn may take to start a turn of their own after it.
const LEFTOVER: Duration = Duration::from_secs(2);

/// How many programs may be open at once, and how long one may sit idle before it's closed. Each takes about 215 MB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub programs: usize,
    pub idle: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self { programs: 6, idle: Duration::from_secs(5 * 60) }
    }
}

/// Threads that T3Bot runs itself, each a conversation with an agent on this computer. They're kept on disk, so
/// they can go on after a restart. The programs end with T3Bot.
pub struct Direct {
    agent: Arc<dyn Agent>,
    folder: PathBuf,
    limits: Limits,
    me: Weak<Direct>,
    state: Mutex<State>,
    /// Held while a file is written, so the newest state is the one that stays.
    saving: Mutex<()>,
    changes: watch::Sender<u64>,
}

/// A request in a thread, for the user to see.
#[derive(Debug, Clone, PartialEq)]
pub struct Waiting {
    pub thread: String,
    pub title: String,
    pub request: Request,
}

#[derive(Default)]
struct State {
    threads: HashMap<String, Thread>,
    projects: Vec<PathBuf>,
    permission: Permission,
    /// Counts up, to keep things in the order they happened.
    counter: u64,
    /// What opens a program or follows one. Stopping these ends the programs.
    tasks: Vec<JoinHandle<()>>,
    /// T3Bot is quitting, so no program may open any more.
    is_closed: bool,
    /// What to save and whether to say so, once the lock is let go.
    unsaved: BTreeSet<String>,
    is_changed: bool,
}

struct Thread {
    saved: Saved,
    program: Program,
    /// What to tell the program once it's open.
    outbox: Vec<Command>,
    /// Messages that wait for the turn to end, each with its run.
    queue: VecDeque<(String, String, Vec<ChatImage>)>,
    /// Each with when it was asked.
    requests: Vec<(u64, Request)>,
    background: usize,
    is_stopping: bool,
    /// Whether it got words during the turn, which it may take up in a turn of their own once this one ends.
    has_said_more: bool,
    /// Whether what's queued waits for that turn.
    awaits_leftover: bool,
    /// Why the program couldn't be opened the last time.
    refusal: Option<Error>,
    /// When it began to need a program, so they take turns for one.
    since: u64,
}

enum Program {
    Closed,
    Opening,
    Open { commands: UnboundedSender<Command>, generation: u64, idle_since: Option<Instant> },
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    id: String,
    title: String,
    folder: PathBuf,
    model: Model,
    kind: Kind,
    created_at: String,
    updated_at: String,
    archived: bool,
    /// Whether the agent has a conversation to pick up.
    has_begun: bool,
    runs: Vec<Run>,
    messages: Vec<Said>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Kind {
    Bot,
    Work(Permission),
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Run {
    id: String,
    status: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Said {
    role: String,
    run: String,
    text: String,
    /// The agent's id for the message, which its pieces share.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    agent_id: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Model {
    provider: String,
    provider_name: String,
    slug: String,
    name: String,
    is_legacy: bool,
    fast_option: Option<String>,
}

impl From<&BrainModel> for Model {
    fn from(model: &BrainModel) -> Self {
        let BrainModel { provider, provider_name, slug, name, is_legacy, fast_option } = model.clone();
        Self { provider, provider_name, slug, name, is_legacy, fast_option }
    }
}

impl From<&Model> for BrainModel {
    fn from(model: &Model) -> Self {
        let Model { provider, provider_name, slug, name, is_legacy, fast_option } = model.clone();
        Self { provider, provider_name, slug, name, is_legacy, fast_option }
    }
}

impl Thread {
    fn new(saved: Saved) -> Self {
        Self {
            saved,
            program: Program::Closed,
            outbox: vec![],
            queue: VecDeque::new(),
            requests: vec![],
            background: 0,
            is_stopping: false,
            has_said_more: false,
            awaits_leftover: false,
            refusal: None,
            since: 0,
        }
    }

    /// The run that has begun and not ended yet.
    fn active(&mut self) -> Option<&mut Run> {
        self.saved.runs.last_mut().filter(|run| [QUEUED, RUNNING].contains(&run.status.as_str()))
    }

    fn active_id(&mut self) -> Option<String> {
        self.active().map(|run| run.id.clone())
    }

    /// Whether its program could be closed without cutting anything off.
    fn is_quiet(&mut self) -> bool {
        self.active().is_none() && self.background == 0 && self.requests.is_empty() && self.outbox.is_empty()
    }

    fn idle_since(&self) -> Option<Instant> {
        match self.program {
            Program::Open { idle_since, .. } => idle_since,
            _ => None,
        }
    }

    fn is_work(&self) -> bool {
        matches!(self.saved.kind, Kind::Work(_))
    }

    fn touch(&mut self) {
        self.saved.updated_at = Timestamp::now().to_string();
    }

    fn snapshot(&self, messages: usize) -> Snapshot {
        let runs = &self.saved.runs;
        let thread = ThreadState {
            status: runs.last().map_or("idle", |run| &run.status).into(),
            latest_run_id: runs.last().map(|run| run.id.clone()),
            title: Some(self.saved.title.clone()),
            archived: Some(self.saved.archived),
            created_at: Some(self.saved.created_at.clone()),
            pending_request_count: Some(self.requests.len() as i64),
            pending_background_tasks: Some(vec![IgnoredAny; self.background]),
        };
        let all = &self.saved.messages;
        let messages = all[all.len().saturating_sub(messages)..]
            .iter()
            .map(|said| Message { role: said.role.clone(), run_id: Some(said.run.clone()), text: said.text.clone() })
            .collect();
        Snapshot { thread, messages }
    }
}

/// The state, locked. Letting go of it saves what changed and says so.
struct Locked<'a> {
    direct: &'a Direct,
    state: Option<MutexGuard<'a, State>>,
}

impl Deref for Locked<'_> {
    type Target = State;
    fn deref(&self) -> &State {
        self.state.as_ref().unwrap()
    }
}

impl DerefMut for Locked<'_> {
    fn deref_mut(&mut self) -> &mut State {
        self.state.as_mut().unwrap()
    }
}

impl Drop for Locked<'_> {
    fn drop(&mut self) {
        let mut state = self.state.take().unwrap();
        let unsaved = std::mem::take(&mut state.unsaved);
        let is_changed = std::mem::take(&mut state.is_changed);
        drop(state);
        for thread in unsaved {
            self.direct.save(&thread);
        }
        if is_changed {
            self.direct.changes.send_modify(|count| *count += 1);
        }
    }
}

impl State {
    fn thread(&mut self, id: &str) -> Result<&mut Thread> {
        self.threads.get_mut(id).ok_or_else(|| missing(id))
    }

    /// Saves the thread and says it changed.
    fn changed(&mut self, id: &str) {
        self.unsaved.insert(id.into());
        self.is_changed = true;
    }

    fn next(&mut self) -> u64 {
        self.counter += 1;
        self.counter
    }

    fn keep(&mut self, task: JoinHandle<()>) {
        self.tasks.retain(|task| !task.is_finished());
        self.tasks.push(task);
    }
}

impl Direct {
    /// `folder` is where the threads are kept.
    pub fn new(agent: Arc<dyn Agent>, folder: &Path) -> Arc<Self> {
        Self::with_limits(agent, folder, Limits::default())
    }

    pub fn with_limits(agent: Arc<dyn Agent>, folder: &Path, limits: Limits) -> Arc<Self> {
        let state = State { threads: load(folder), ..State::default() };
        Arc::new_cyclic(|me| Self {
            agent,
            folder: folder.into(),
            limits,
            me: me.clone(),
            state: Mutex::new(state),
            saving: Mutex::new(()),
            changes: watch::channel(0).0,
        })
    }

    /// Where new threads may work, and what they may do there without asking. Only the user adds a folder.
    pub fn allow(&self, projects: Vec<PathBuf>, permission: Permission) {
        let mut state = self.lock();
        state.projects = projects;
        state.permission = permission;
        state.is_changed = true;
    }

    /// Starts a thread that works in one of the allowed projects. `Provider::start` starts a bot's own. Its program
    /// takes seconds to open with everything the user has set up for it, so whether it could shows in the thread.
    pub fn launch(&self, new: NewThread<'_>) -> Result<Started> {
        let mut state = self.lock();
        if !state.projects.iter().any(|project| is_same(project, new.folder)) {
            let folder = new.folder.display();
            return Err(Error::new(format!("{folder} isn't one of the projects threads may work in. The user can add it.")));
        }
        let kind = Kind::Work(state.permission);
        Ok(self.create(&mut state, new, kind))
    }

    /// The threads in the user's projects, as the overview lists them. Bots' own conversations aren't among them.
    pub fn threads(&self) -> Vec<overview::Thread> {
        let state = self.lock();
        let mut all: Vec<_> = state
            .threads
            .values()
            .filter(|thread| thread.is_work() && !thread.saved.archived)
            .map(|thread| overview::Thread {
                thread_id: thread.saved.id.clone(),
                project_id: thread.saved.folder.to_string_lossy().into(),
                title: thread.saved.title.clone(),
                status: thread.snapshot(0).thread.status,
                waiting_for_input: Some(!thread.requests.is_empty()),
                pending_background_tasks: Some(vec![IgnoredAny; thread.background]),
                updated_at: thread.saved.updated_at.clone(),
            })
            .collect();
        all.sort_by(|one, other| other.updated_at.cmp(&one.updated_at));
        all
    }

    pub fn projects(&self) -> Vec<overview::Project> {
        let state = self.lock();
        let project = |folder: &PathBuf| overview::Project {
            id: folder.to_string_lossy().into(),
            title: folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy().into(),
            workspace_root: Some(folder.to_string_lossy().into()),
        };
        state.projects.iter().map(project).collect()
    }

    pub fn rename(&self, thread: &str, title: &str) -> Result<()> {
        let mut state = self.lock();
        state.thread(thread)?.saved.title = title.into();
        state.changed(thread);
        Ok(())
    }

    /// Every open request, in bots' own conversations too, the oldest first.
    pub fn waiting(&self) -> Vec<Waiting> {
        let state = self.lock();
        let mut all: Vec<_> = state
            .threads
            .values()
            .flat_map(|thread| {
                thread.requests.iter().map(|(asked, request)| {
                    let title = thread.saved.title.clone();
                    (*asked, Waiting { thread: thread.saved.id.clone(), title, request: request.clone() })
                })
            })
            .collect();
        all.sort_by_key(|(asked, _)| *asked);
        all.into_iter().map(|(_, waiting)| waiting).collect()
    }

    /// An error means it's no longer open, or that the reply doesn't fit what was asked.
    pub fn respond(&self, thread: &str, request: &str, reply: Reply) -> Result<()> {
        let mut state = self.lock();
        let found = state.thread(thread)?;
        let index = found.requests.iter().position(|(_, open)| open.id == request);
        let index = index.ok_or_else(|| Error::new("That request is no longer open."))?;
        fits(&found.requests[index].1.ask, &reply)?;
        let Program::Open { commands, .. } = &found.program else {
            return Err(Error::new("That request is no longer open."));
        };
        _ = commands.send(Command::Reply { request: request.into(), reply });
        found.requests.remove(index);
        state.changed(thread);
        self.settle(&mut state, thread);
        Ok(())
    }

    /// Stops what the thread is doing, and returns once it has.
    pub async fn interrupt(&self, thread: &str) -> Result<()> {
        let mut changes = self.changes.subscribe();
        let run = {
            let mut state = self.lock();
            let Some(run) = state.thread(thread)?.active_id() else { return Ok(()) };
            if !self.stop(&mut state, thread) {
                self.go_on(&mut state, thread);
            }
            run
        };
        loop {
            let is_over = {
                let state = self.state.lock().unwrap();
                let runs = state.threads.get(thread).map(|thread| &thread.saved.runs);
                runs.into_iter().flatten().any(|other| other.id == run && ![QUEUED, RUNNING].contains(&other.status.as_str()))
            };
            if is_over || changes.changed().await.is_err() {
                return Ok(());
            }
        }
    }

    /// Whether quitting now would cut something off.
    pub fn is_busy(&self) -> bool {
        let mut state = self.lock();
        state.threads.values_mut().any(|thread| {
            thread.active().is_some() || !thread.queue.is_empty() || thread.background > 0 || !thread.requests.is_empty()
        })
    }

    /// Changes whenever a thread's status, title or requests do.
    pub fn changes(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    /// Ends every program, for quitting.
    pub async fn close(&self) {
        let tasks = {
            let mut state = self.lock();
            state.is_closed = true;
            let ids: Vec<_> = state.threads.keys().cloned().collect();
            for id in ids {
                let thread = state.threads.get_mut(&id).unwrap();
                thread.program = Program::Closed;
                thread.outbox.clear();
                thread.queue.clear();
                thread.requests.clear();
                thread.background = 0;
                end(thread, INTERRUPTED, None);
                state.changed(&id);
            }
            std::mem::take(&mut state.tasks)
        };
        // Without anyone to listen, a program ends at once.
        tasks.iter().for_each(JoinHandle::abort);
        join_all(tasks).await;
    }

    /// For the bots' tools: the model a bot thinks with, and whether a thread is one of the user's.
    pub(super) fn model(&self, thread: &str) -> Option<BrainModel> {
        self.state.lock().unwrap().threads.get(thread).map(|thread| (&thread.saved.model).into())
    }

    pub(super) fn is_work(&self, thread: &str) -> bool {
        self.state.lock().unwrap().threads.get(thread).is_some_and(Thread::is_work)
    }

    pub(super) fn agent(&self) -> &dyn Agent {
        &*self.agent
    }

    fn lock(&self) -> Locked<'_> {
        Locked { direct: self, state: Some(self.state.lock().unwrap()) }
    }

    /// Waits while the program a run needs opens, so the message that needed it hears why it couldn't.
    async fn opened(&self, started: &Started, mut changes: watch::Receiver<u64>) -> Result<()> {
        loop {
            {
                let state = self.state.lock().unwrap();
                let thread = state.threads.get(&started.thread_id).ok_or_else(|| missing(&started.thread_id))?;
                if !matches!(thread.program, Program::Opening) {
                    let runs = &thread.saved.runs;
                    let is_failed = runs.iter().any(|run| Some(&run.id) == started.run_id.as_ref() && run.status == FAILED);
                    return match &thread.refusal {
                        Some(error) if is_failed => Err(error.clone()),
                        _ => Ok(()),
                    };
                }
            }
            if changes.changed().await.is_err() {
                return Ok(());
            }
        }
    }

    fn create(&self, state: &mut State, new: NewThread<'_>, kind: Kind) -> Started {
        let id = Uuid::new_v4().to_string();
        let now = Timestamp::now().to_string();
        let saved = Saved {
            id: id.clone(),
            title: new.title.into(),
            folder: new.folder.into(),
            model: new.model.into(),
            kind,
            created_at: now.clone(),
            updated_at: now,
            archived: false,
            has_begun: false,
            runs: vec![],
            messages: vec![],
        };
        state.threads.insert(id.clone(), Thread::new(saved));
        let run = Uuid::new_v4().to_string();
        self.begin(state, &id, run.clone(), new.message.into(), vec![]);
        Started { thread_id: id, run_id: Some(run) }
    }

    /// Makes a new run of the message, which the program gets once it's open.
    fn begin(&self, state: &mut State, id: &str, run: String, text: String, images: Vec<ChatImage>) {
        let since = state.next();
        let thread = state.threads.get_mut(id).unwrap();
        thread.saved.runs.push(Run { id: run.clone(), status: QUEUED.into() });
        thread.saved.messages.push(Said { role: "user".into(), run, text: text.clone(), agent_id: None });
        thread.outbox.push(Command::Say { text, images });
        thread.has_said_more = false;
        thread.since = since;
        thread.touch();
        state.changed(id);
        self.deliver(state, id);
    }

    /// Hands the program what waits for it, or gets one open.
    fn deliver(&self, state: &mut State, id: &str) {
        let thread = state.threads.get_mut(id).unwrap();
        match &thread.program {
            Program::Open { commands, .. } => {
                for command in thread.outbox.drain(..) {
                    _ = commands.send(command);
                }
                if let Some(run) = thread.saved.runs.last_mut().filter(|run| run.status == QUEUED) {
                    run.status = RUNNING.into();
                    state.changed(id);
                }
                self.settle(state, id);
            }
            Program::Opening => {}
            Program::Closed => self.open_programs(state),
        }
    }

    /// Opens programs for the threads that wait for one, the longest waiting first, as far as the limit allows.
    fn open_programs(&self, state: &mut State) {
        while !state.is_closed {
            let waiting =
                state.threads.values().filter(|thread| matches!(thread.program, Program::Closed) && !thread.outbox.is_empty());
            let Some(id) = waiting.min_by_key(|thread| thread.since).map(|thread| thread.saved.id.clone()) else { return };
            let open = state.threads.values().filter(|thread| !matches!(thread.program, Program::Closed)).count();
            if open >= self.limits.programs {
                let idle = state.threads.values().filter_map(|thread| Some((thread.idle_since()?, thread.saved.id.clone())));
                let Some((_, idle)) = idle.min() else { return };
                state.threads.get_mut(&idle).unwrap().program = Program::Closed;
            }
            let thread = state.threads.get_mut(&id).unwrap();
            thread.program = Program::Opening;
            let saved = &thread.saved;
            let role = match saved.kind {
                Kind::Bot => Role::Bot(Arc::new(BotTools::new(self.me.clone(), saved.id.clone()))),
                Kind::Work(permission) => Role::Work(permission),
            };
            let opening = Opening {
                conversation: id.clone(),
                is_resuming: saved.has_begun,
                folder: saved.folder.clone(),
                model: (&saved.model).into(),
                role,
            };
            let this = self.me.upgrade().unwrap();
            state.keep(tokio::spawn(this.open(id, opening)));
        }
    }

    async fn open(self: Arc<Self>, id: String, opening: Opening) {
        let opened = self.agent.open(opening).await;
        let mut state = self.lock();
        if state.is_closed {
            return;
        }
        let generation = state.next();
        let thread = state.threads.get_mut(&id).unwrap();
        match opened {
            Ok(Session { commands, happenings }) => {
                thread.program = Program::Open { commands, generation, idle_since: None };
                thread.refusal = None;
                let this = self.clone();
                state.keep(tokio::spawn(this.pump(id.clone(), generation, happenings)));
                self.deliver(&mut state, &id);
            }
            Err(error) => {
                thread.program = Program::Closed;
                thread.outbox.clear();
                end(thread, FAILED, Some(error.to_string()));
                thread.refusal = Some(error);
                state.changed(&id);
                self.go_on(&mut state, &id);
                self.open_programs(&mut state);
            }
        }
    }

    /// Follows what the program does until it's gone. Once it's no longer the thread's, it's only let finish.
    async fn pump(self: Arc<Self>, id: String, generation: u64, mut happenings: UnboundedReceiver<Happening>) {
        let mut is_gone = false;
        while let Some(happening) = happenings.recv().await {
            is_gone = matches!(happening, Happening::Gone(_));
            self.happen(&id, generation, happening);
        }
        if !is_gone {
            self.happen(&id, generation, Happening::Gone(Some("The agent stopped without saying why.".into())));
        }
    }

    fn happen(&self, id: &str, generation: u64, happening: Happening) {
        let mut state = self.lock();
        let thread = state.threads.get_mut(id).unwrap();
        if !matches!(thread.program, Program::Open { generation: current, .. } if current == generation) {
            return;
        }
        match happening {
            Happening::Began => {
                thread.saved.has_begun = true;
                match thread.active() {
                    Some(run) => run.status = RUNNING.into(),
                    None => self.began_by_itself(&mut state, id),
                }
                state.changed(id);
            }
            Happening::Text { message, piece } => {
                if thread.active().is_none() {
                    self.began_by_itself(&mut state, id);
                }
                let thread = state.threads.get_mut(id).unwrap();
                let run = thread.active_id().unwrap();
                let messages = &mut thread.saved.messages;
                let same = messages.iter_mut().rfind(|said| said.run == run && said.agent_id.as_ref() == Some(&message));
                match same {
                    Some(said) => said.text += &piece,
                    None => messages.push(Said { role: "assistant".into(), run, text: piece, agent_id: Some(message) }),
                }
            }
            // Work in the background may ask between turns, so this begins none.
            Happening::Asks(request) => {
                let asked = state.next();
                state.threads.get_mut(id).unwrap().requests.push((asked, request));
                state.changed(id);
            }
            Happening::Withdrawn(request) => {
                thread.requests.retain(|(_, open)| open.id != request);
                state.changed(id);
            }
            Happening::Background(count) => {
                thread.background = count;
                state.changed(id);
            }
            Happening::Finished(ending) => {
                let (status, problem) = match ending {
                    Ending::Completed => (COMPLETED, None),
                    Ending::Interrupted => (INTERRUPTED, None),
                    Ending::Failed(problem) => (FAILED, Some(problem)),
                };
                end(thread, status, problem);
                if std::mem::take(&mut thread.has_said_more) {
                    thread.awaits_leftover = true;
                    self.await_leftover(id);
                }
                state.changed(id);
                self.go_on(&mut state, id);
            }
            Happening::Gone(reason) => {
                thread.program = Program::Closed;
                thread.requests.clear();
                (thread.background, thread.has_said_more, thread.awaits_leftover) = (0, false, false);
                match thread.is_stopping {
                    true => end(thread, INTERRUPTED, None),
                    false => end(thread, FAILED, Some(reason.unwrap_or_else(|| "The agent stopped.".into()))),
                }
                state.changed(id);
                self.go_on(&mut state, id);
                self.open_programs(&mut state);
            }
        }
        self.settle(&mut state, id);
    }

    /// Something in the background is done, or the agent took up a message after its turn.
    fn began_by_itself(&self, state: &mut State, id: &str) {
        let since = state.next();
        let thread = state.threads.get_mut(id).unwrap();
        thread.saved.runs.push(Run { id: Uuid::new_v4().to_string(), status: RUNNING.into() });
        thread.awaits_leftover = false;
        thread.since = since;
        thread.touch();
        state.changed(id);
    }

    /// Words the agent got during the turn begin a turn of their own right after it, unless it took them up
    /// already. What's queued goes after that turn, or after a moment without one.
    fn await_leftover(&self, id: &str) {
        let (this, id) = (self.me.clone(), id.to_string());
        tokio::spawn(async move {
            tokio::time::sleep(LEFTOVER).await;
            let Some(this) = this.upgrade() else { return };
            let mut state = this.lock();
            if std::mem::take(&mut state.threads.get_mut(&id).unwrap().awaits_leftover) {
                this.go_on(&mut state, &id);
            }
        });
    }

    /// Starts the next message that waited for the turn to end.
    fn go_on(&self, state: &mut State, id: &str) {
        let thread = state.threads.get_mut(id).unwrap();
        if thread.active().is_some() || thread.awaits_leftover {
            return;
        }
        if let Some((run, text, images)) = thread.queue.pop_front() {
            self.begin(state, id, run, text, images);
        }
    }

    /// Stops the active run. Whether it's still going until the program says it stopped.
    fn stop(&self, state: &mut State, id: &str) -> bool {
        let thread = state.threads.get_mut(id).unwrap();
        let is_said = thread.active().is_some_and(|run| run.status == RUNNING);
        if let (Program::Open { commands, .. }, true) = (&thread.program, is_said) {
            _ = commands.send(Command::Interrupt);
            thread.is_stopping = true;
            return true;
        }
        thread.outbox.clear();
        end(thread, INTERRUPTED, None);
        state.changed(id);
        self.settle(state, id);
        false
    }

    /// Closes the program once it has been idle a while, unless something comes up first.
    fn settle(&self, state: &mut State, id: &str) {
        let thread = state.threads.get_mut(id).unwrap();
        let is_quiet = thread.is_quiet();
        let Program::Open { generation, idle_since, .. } = &mut thread.program else { return };
        match (is_quiet, *idle_since) {
            (true, None) => {
                let (since, generation, id) = (Instant::now(), *generation, id.to_string());
                *idle_since = Some(since);
                let (this, idle) = (self.me.clone(), self.limits.idle);
                tokio::spawn(async move {
                    tokio::time::sleep(idle).await;
                    let Some(this) = this.upgrade() else { return };
                    let mut state = this.lock();
                    let thread = state.threads.get_mut(&id).unwrap();
                    if matches!(thread.program, Program::Open { generation: now, idle_since: Some(at), .. } if now == generation && at == since)
                    {
                        thread.program = Program::Closed;
                    }
                });
                // A thread may be waiting for its place.
                self.open_programs(state);
            }
            (false, Some(_)) => *idle_since = None,
            _ => {}
        }
    }

    /// Makes a run of the message, or keeps it for after the turn, as `mode` says.
    fn accept(&self, id: &str, message: &str, mode: Mode, images: Vec<ChatImage>) -> Result<Started> {
        let (mut state, run) = (self.lock(), Uuid::new_v4().to_string());
        let started = |run: String| -> Result<Started> { Ok(Started { thread_id: id.into(), run_id: Some(run) }) };
        let Some(active) = state.thread(id)?.active_id() else {
            self.begin(&mut state, id, run.clone(), message.into(), images);
            return started(run);
        };
        match mode {
            Mode::Queue => state.thread(id)?.queue.push_back((run.clone(), message.into(), images)),
            // It goes before what was queued, once the turn has stopped.
            Mode::Restart => match self.stop(&mut state, id) {
                true => state.thread(id)?.queue.push_front((run.clone(), message.into(), images)),
                false => self.begin(&mut state, id, run.clone(), message.into(), images),
            },
            Mode::Auto => {
                let thread = state.thread(id)?;
                let said = Said { role: "user".into(), run: active.clone(), text: message.into(), agent_id: None };
                thread.saved.messages.push(said);
                thread.outbox.push(Command::Say { text: message.into(), images });
                thread.has_said_more = true;
                state.changed(id);
                self.deliver(&mut state, id);
                return started(active);
            }
        }
        started(run)
    }

    fn save(&self, id: &str) {
        let _saving = self.saving.lock().unwrap();
        let data = self.state.lock().unwrap().threads.get(id).map(|thread| serde_json::to_vec_pretty(&thread.saved));
        let Some(Ok(data)) = data else { return };
        if let Err(error) = write_whole(&self.folder.join(format!("{id}.json")), &data) {
            eprintln!("T3Bot couldn't save a thread: {error}");
        }
    }
}

impl Provider for Direct {
    fn can(&self) -> Capabilities {
        Capabilities { archives: true, other_computers: false, is_quick: true, images: true, asks_here: true }
    }

    fn start<'a>(&'a self, new: NewThread<'a>) -> BoxFuture<'a, Result<Started>> {
        async move {
            let changes = self.changes.subscribe();
            let started = self.create(&mut self.lock(), new, Kind::Bot);
            self.opened(&started, changes).await?;
            Ok(started)
        }
        .boxed()
    }

    fn send<'a>(
        &'a self, thread: &'a ThreadRef, message: &'a str, mode: Mode, images: &'a [ChatImage],
    ) -> BoxFuture<'a, Result<Started>> {
        async move {
            let changes = self.changes.subscribe();
            let started = self.accept(here(thread)?, message, mode, images.to_vec())?;
            self.opened(&started, changes).await?;
            Ok(started)
        }
        .boxed()
    }

    fn show<'a>(&'a self, thread: &'a ThreadRef, messages: usize) -> BoxFuture<'a, Result<Snapshot>> {
        async move {
            let mut state = self.lock();
            let found = state.thread(here(thread)?)?;
            match &found.refusal {
                // What was said is still here, but a bot can't go on without the agent's side of it.
                Some(gone @ Error::MissingThread(_)) if !found.is_work() => Err(gone.clone()),
                _ => Ok(found.snapshot(messages)),
            }
        }
        .boxed()
    }

    fn questions<'a>(&'a self, thread: &'a ThreadRef) -> BoxFuture<'a, Result<Vec<Question>>> {
        async move {
            let mut state = self.lock();
            let requests = &state.thread(here(thread)?)?.requests;
            let questions = requests.iter().filter_map(|(_, request)| match &request.ask {
                Ask::Questions(asked) => Some(Question { request: request.id.clone(), asked: asked.clone() }),
                Ask::Approval { .. } => None,
            });
            Ok(questions.collect())
        }
        .boxed()
    }

    fn configure<'a>(&'a self, thread: &'a ThreadRef, model: &'a BrainModel) -> BoxFuture<'a, Result<()>> {
        async move {
            let (mut state, id) = (self.lock(), here(thread)?);
            let found = state.thread(id)?;
            found.saved.model = model.into();
            if let Program::Open { commands, .. } = &found.program {
                _ = commands.send(Command::Use(model.clone()));
            }
            state.changed(id);
            Ok(())
        }
        .boxed()
    }

    fn archive<'a>(&'a self, thread: &'a ThreadRef, is_archived: bool) -> BoxFuture<'a, Result<()>> {
        async move {
            let (mut state, id) = (self.lock(), here(thread)?);
            state.thread(id)?.saved.archived = is_archived;
            state.changed(id);
            Ok(())
        }
        .boxed()
    }
}

/// Ends the active run, if there is one. The agent may have said the problem already, and it's shown once.
fn end(thread: &mut Thread, status: &str, problem: Option<String>) {
    let Some(run) = thread.active() else { return };
    run.status = status.into();
    let run = run.id.clone();
    if let Some(problem) = problem.filter(|problem| !problem.trim().is_empty()) {
        let messages = &mut thread.saved.messages;
        if !messages.iter().any(|said| said.run == run && said.role == "assistant" && said.text.contains(problem.trim())) {
            messages.push(Said { role: "assistant".into(), run, text: problem, agent_id: None });
        }
    }
    thread.is_stopping = false;
    thread.touch();
}

/// Answers only for questions, allowing only for approvals, and declining for either.
fn fits(ask: &Ask, reply: &Reply) -> Result<()> {
    match (ask, reply) {
        (_, Reply::Decline) | (Ask::Approval { .. }, Reply::Allow) => Ok(()),
        (Ask::Questions(_), Reply::Allow) => Err(Error::new("It asks questions, so answer them or decline.")),
        (Ask::Approval { .. }, Reply::Answers(_)) => Err(Error::new("It asks for approval, not answers.")),
        (Ask::Questions(asked), Reply::Answers(answers)) => {
            let ids: Vec<_> = asked.iter().map(|asked| asked.id.as_str()).collect();
            if let Some(unknown) = answers.keys().find(|id| !ids.contains(&id.as_str())) {
                return Err(Error::new(format!("There's no question {unknown}. The questions are {}.", ids.join(", "))));
            }
            if let Some(left) = ids.iter().find(|id| answers.get(**id).is_none_or(Vec::is_empty)) {
                return Err(Error::new(format!("Question {left} has no answer yet. Answer every question.")));
            }
            Ok(())
        }
    }
}

/// Only threads on this computer are run directly.
fn here(thread: &ThreadRef) -> Result<&str> {
    match thread.environment {
        Some(_) => Err(Error::new("Threads run on this computer only.")),
        None => Ok(&thread.id),
    }
}

fn missing(id: &str) -> Error {
    Error::MissingThread(format!("Thread {id} is no longer available."))
}

fn is_same(one: &Path, other: &Path) -> bool {
    one == other || fs::canonicalize(one).ok().is_some_and(|one| fs::canonicalize(other).ok() == Some(one))
}

/// Every thread in the folder. A file that can't be read is left alone. What was going on when T3Bot ended
/// was cut off.
fn load(folder: &Path) -> HashMap<String, Thread> {
    let files = fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    let files = files.filter(|file| file.extension().is_some_and(|kind| kind == "json"));
    let found = files.filter_map(|file| serde_json::from_slice::<Saved>(&fs::read(file).ok()?).ok());
    found
        .map(|saved| {
            let mut thread = Thread::new(saved);
            end(&mut thread, INTERRUPTED, None);
            (thread.saved.id.clone(), thread)
        })
        .collect()
}

/// Moved into place at once, so nobody ever finds half a file.
fn write_whole(file: &Path, data: &[u8]) -> io::Result<()> {
    fs::create_dir_all(file.parent().unwrap_or(file))?;
    let new = file.with_extension(format!("{}.tmp", Uuid::new_v4()));
    fs::write(&new, data).and_then(|()| fs::rename(&new, file)).inspect_err(|_| _ = fs::remove_file(&new))
}
