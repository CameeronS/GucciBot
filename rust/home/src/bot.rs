//! The bots and their conversations, as one thing the screens can watch and talk to.
//!
//! One thread of its own does all of it. Between two awaits nothing else runs there, and much of the code
//! leans on that.

mod answering;
mod archive;
mod bots;
#[cfg(feature = "direct")]
mod direct;
mod draft;
#[cfg(feature = "direct")]
mod fleet;
mod history;
mod icon;
mod listening;
#[cfg(feature = "direct")]
mod mail;
mod mouth;
mod news;
#[cfg(feature = "direct")]
mod notion;
mod ordering;
#[cfg(feature = "direct")]
mod permissions;
mod progress;
mod question;
mod rounds;
mod rules;
mod secrets;
mod senses;
mod settings;
mod shortcut;
mod skills;
mod sync;
mod trace;
// They need a stand-in for the `t3` command, which is a shell script.
#[cfg(all(test, unix))]
mod tests;

pub use skills::Connections;

use std::{
    cell::{Cell, Ref, RefCell, RefMut},
    collections::{BTreeMap, HashMap},
    mem,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use futures_util::FutureExt;
use guccibot_core::{
    Error, Result,
    brain::{self, Brain, Heard, Interruption},
    brain_model::BrainModel,
    chat_image::ChatImage,
    client::T3Client,
    connection::T3Connection,
    environments::Environment,
    label::{self, Label},
    notes::Note,
    orders::ThreadRef,
    overview::{Contact, Overview},
    pending::Pending,
    place::{self, COMPUTER},
    provider::Provider,
    question::Picked,
    roster::{FIRST_ID, ORIGINAL_NAME, Profile, Roster},
    rules::{Author, Change as RuleChange},
    sign_in::{self, T3Credential},
    sync::{Conversation, Ledger},
    vault::{Secret, SecretName},
    voices,
    watcher::{News, Watcher},
};
use jiff::Timestamp;
use serde_json::Value;
use tokio::{
    sync::{Notify, mpsc, oneshot},
    task::{AbortHandle, LocalSet, spawn_local},
    time::sleep,
};
use uuid::Uuid;

pub(crate) use self::settings::write_whole;
use self::{answering::Asked, bots::tidy, listening::Microphone, mouth::Mouth, ordering::Undelivered, settings::Settings};
pub use self::{senses::Senses, shortcut::joined};
use crate::{
    view::{Act, Activity, Alerts, AppIcon, Attention, Draft, Line, Model, Phase, Picture, View},
    voice::{Ears, Progress},
};

const DEFAULT_VOICE: &str = "Harper";
const NOT_READY: &str = "I'm still getting ready.";
const RAN_OUT: &str = "T3 Code's approval ran out or was taken back. Connect again.";
const NO_MICROPHONE: &str = "I'm not allowed to use the microphone.";

/// The shortest time between two views. The last change always gets there.
const FRAME: Duration = Duration::from_millis(33);

/// Something for the windows to react to.
#[derive(Debug, Clone)]
pub enum Change {
    /// What the screens should show from now on.
    View(Box<View>),
    /// How loud the microphone is, from 0 to 1, about ten times a second while it's open. None once it's closed.
    Level(Option<f32>),
    /// The user's words came through, and the answer may take a moment.
    Heard,
    /// A page to open in the user's browser.
    Open(String),
    /// Something the user was doing elsewhere is done, so the chat comes to the front.
    Front,
    #[cfg(feature = "direct")]
    Quit,
    /// A bot has something new while the user is away.
    Alert,
}

pub enum Attachment {
    File(PathBuf),
    Pasted { name: String, data: Vec<u8> },
}

#[derive(serde::Serialize)]
pub struct RoundSkill {
    name: String,
    description: String,
}

/// The ids of the bots saved in this folder, before any of them start.
pub fn saved_ids(support: &std::path::Path) -> Vec<String> {
    let roster = Settings::load(&support.join("settings.json")).bots;
    roster.iter().flat_map(|it| it.bots()).map(|bot| bot.id.clone()).collect()
}

/// The same bots however often it's cloned. Nothing here waits, so it's safe to call from any window.
#[derive(Clone)]
pub struct Bot {
    shown: Arc<Shown>,
    jobs: mpsc::UnboundedSender<Job>,
}

/// Something to do on the bots' own thread.
type Job = Box<dyn FnOnce(&Rc<Bots>) + Send>;

/// What any thread may look at.
struct Shown {
    view: Mutex<View>,
    /// The pictures in the messages and drafts, by id.
    images: Mutex<HashMap<String, ChatImage>>,
    /// The chosen icons by bot. A bot without one wears its own face.
    icons: Mutex<HashMap<String, Arc<[u8]>>>,
}

/// Where everything is. Tests have a place of their own.
pub struct Setup {
    pub support: PathBuf,
    pub home: PathBuf,
    pub t3_home: PathBuf,
    /// The `t3` command, or none to look for it.
    pub t3: Option<PathBuf>,
    #[cfg(feature = "direct")]
    /// The same for `claude`.
    pub claude: Option<PathBuf>,
    #[cfg(feature = "direct")]
    /// The same for `codex`.
    pub codex: Option<PathBuf>,
    #[cfg(feature = "direct")]
    pub antigravity: Option<PathBuf>,
    #[cfg(feature = "direct")]
    notion: crate::notion::Place,
    #[cfg(feature = "direct")]
    google: crate::mail::gmail::Google,
    #[cfg(feature = "direct")]
    microsoft: crate::mail::outlook::Microsoft,
    /// Where the sign-ins to mail are kept.
    #[cfg(feature = "direct")]
    pub drawers: crate::mail::Both<crate::mail::Drawer>,
    pub connect: fn(&Setup, &T3Credential) -> Option<T3Connection>,
    senses: Senses,
    hotkey: Hotkey,
    copy: Copies,
    launch_at_login: Option<LaunchAtLogin>,
    /// How long a second is. Tests don't have five minutes.
    second: Duration,
    /// How often to look at the other computers while nothing changes here.
    sync_every: Duration,
    /// Where the secrets for bots are kept.
    pub vault: crate::vault::BotVault,
}

/// Has the system tell the app about these keys from now on and no others, and returns whether it will.
pub type Hotkey = Arc<dyn Fn(Option<&str>) -> bool + Send + Sync>;

/// Puts this on the clipboard, or says why it couldn't.
pub type Copies = fn(String) -> std::result::Result<(), String>;

/// Whether the system opens the app when the user logs in. A device that can't has none of this.
pub struct LaunchAtLogin {
    pub is_on: fn() -> bool,
    pub set: fn(bool) -> std::result::Result<(), String>,
}

impl Setup {
    /// The user's own bots and accounts, on this device.
    pub fn real(senses: Senses, hotkey: Hotkey, copy: Copies, launch_at_login: Option<LaunchAtLogin>) -> Self {
        Self {
            support: place::support(),
            home: place::home(),
            t3_home: place::t3_home(),
            t3: None,
            #[cfg(feature = "direct")]
            claude: None,
            #[cfg(feature = "direct")]
            codex: None,
            #[cfg(feature = "direct")]
            antigravity: None,
            #[cfg(feature = "direct")]
            notion: crate::notion::Place::real(),
            #[cfg(feature = "direct")]
            google: crate::mail::gmail::Google::real(),
            #[cfg(feature = "direct")]
            microsoft: crate::mail::outlook::Microsoft::real(),
            #[cfg(feature = "direct")]
            drawers: mail::drawers(),
            connect: |_, credential| credential.connection(),
            senses,
            hotkey,
            copy,
            launch_at_login,
            second: Duration::from_secs(1),
            sync_every: sync::EVERY,
            vault: crate::vault::BotVault::system(),
        }
    }

    /// Starts from what the Swift app saved while there's nothing of this app's own.
    #[cfg(target_os = "macos")]
    pub fn take_over(&self, swift: impl FnOnce() -> Option<serde_json::Map<String, Value>>) {
        Settings::take_over(&self.settings(), swift);
    }

    fn settings(&self) -> PathBuf {
        self.support.join("settings.json")
    }

    fn sign_in(&self) -> PathBuf {
        self.support.join("t3-code-sign-in.json")
    }

    /// What the voice and the ears need, downloaded once.
    fn models(&self) -> PathBuf {
        self.support.join("models")
    }

    /// Where a bot thinks and keeps its files.
    fn folder(&self, bot: &str) -> PathBuf {
        if bot == FIRST_ID { self.support.join("brain") } else { self.support.join("bots").join(bot) }
    }

    /// Where there's a copy of what was said to a bot in T3 Code.
    #[cfg(feature = "direct")]
    fn chat(&self, bot: &str) -> PathBuf {
        self.support.join("chats").join(format!("{bot}.json"))
    }

    fn icon(&self, bot: &str) -> PathBuf {
        self.support.join(if bot == FIRST_ID { "icon.png".into() } else { format!("icon-{bot}.png") })
    }
}

impl Bot {
    /// Wakes the bots up. `tell` hears of every change, from any thread. The user sees `notice` first.
    pub fn start(setup: Setup, tell: impl Fn(Change) + Send + Sync + 'static, notice: Option<&str>) -> Self {
        let bot = Self::open(setup, tell);
        if let Some(notice) = notice.map(String::from) {
            bot.run(|bots| bots.change().view.problem = Some(notice));
        }
        bot
    }

    fn open(setup: Setup, tell: impl Fn(Change) + Send + 'static) -> Self {
        let saved = Settings::load(&setup.settings());
        let first = || Roster::new(Profile { id: FIRST_ID.into(), ..Profile::new(ORIGINAL_NAME, DEFAULT_VOICE) });
        let mut view = View::new(saved.bots.unwrap_or_else(first));
        let keys = saved.shortcut.and_then(|keys| Some((shortcut::labels(&keys)?, keys)));
        let (labels, shortcut) = keys.unwrap_or_else(|| (view.shortcut.clone(), shortcut::STANDARD.into()));
        view.shortcut = labels;
        if let Some(login) = &setup.launch_at_login {
            view.launch_at_login = (login.is_on)();
        }
        view.pause = saved.pause.unwrap_or_default();
        view.speed = saved.speed.unwrap_or_default();
        view.speaks_up = saved.speaks_up.unwrap_or(true);
        view.shows_in_tray = saved.shows_in_tray.unwrap_or(true);
        view.theme = saved.theme.unwrap_or_default();
        view.app_icon = saved.app_icon.unwrap_or_default();
        view.keeps_ready = saved.keeps_ready.unwrap_or(true);
        view.alerts = saved.alerts.unwrap_or_default();
        view.remember(saved.attention.unwrap_or_default());
        #[cfg(feature = "direct")]
        {
            view.agents.computer = saved.computer.unwrap_or_default();
        }
        view.replies = saved.replies.unwrap_or_default();
        view.question = saved.question.filter(|asking| view.roster.get(&asking.bot).is_some());
        let mut icons = HashMap::new();
        for bot in view.roster.bots() {
            if let Ok(icon) = std::fs::read(setup.icon(&bot.id)) {
                view.icons.push((bot.id.clone(), icon::mark(&icon).into()));
                icons.insert(bot.id.clone(), icon.into());
            }
        }

        let environments = saved.environments.unwrap_or_default();
        view.environments = environments.iter().map(Environment::summary).collect();
        view.connect_url = saved.connect_url.clone();
        let (jobs, mut inbox) = mpsc::unbounded_channel::<Job>();
        let bot = Self { shown: Arc::new(Shown::new(view.clone(), icons)), jobs };
        let (shown, later) = (bot.shown.clone(), bot.jobs.downgrade());
        let work = move || {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            let ledger = saved.sync.unwrap_or_default();
            let labels = saved.labels.unwrap_or_default();
            let mut state = State {
                shortcut,
                watches: saved.watches,
                labels,
                group: saved.group,
                ledger,
                environments,
                connect_url: saved.connect_url,
                skills: saved.skills.unwrap_or_default(),
                others_settings: saved.rest,
                ..State::new(view)
            };
            #[cfg(feature = "direct")]
            state.restore(saved.direct.unwrap_or_else(direct::Saved::undecided));
            #[cfg(feature = "direct")]
            state.restore_mail(saved.gmail.unwrap_or_default(), saved.outlook.unwrap_or_default(), &setup.microsoft);
            let current = state.view.roster.current().clone();
            state.view.lines = state.saved_lines(&setup, &current).unwrap_or_default();
            saved.news.into_iter().flatten().for_each(|news| state.news.add(news));
            let bots = Rc::new(Bots {
                microphone: Microphone::new(setup.senses.line.clone()),
                setup,
                tell: Box::new(tell),
                shown,
                later,
                changed: Notify::new(),
                sync_wanted: Notify::new(),
                state: RefCell::new(state),
                shelf: Default::default(),
                keys: Default::default(),
            });
            LocalSet::new().block_on(&runtime, async move {
                let publisher = bots.clone();
                spawn_local(async move {
                    while AssertUnwindSafe(publisher.publish()).catch_unwind().await.is_err() {
                        publisher.break_down();
                        sleep(FRAME).await;
                    }
                });
                bots.drop_old_name();
                bots.load();
                bots.schedule_rounds();
                #[cfg(feature = "direct")]
                bots.open_mail();
                while let Some(job) = inbox.recv().await {
                    if catch_unwind(AssertUnwindSafe(|| job(&bots))).is_err() {
                        bots.break_down();
                    }
                }
            });
        };
        thread::Builder::new().name("bots".into()).spawn(work).expect("a thread for the bots");
        bot
    }

    /// Only shows this, for trying out the screens.
    #[cfg(debug_assertions)]
    pub fn showing(view: View) -> Self {
        Self { shown: Arc::new(Shown::new(view, HashMap::new())), jobs: mpsc::unbounded_channel().0 }
    }

    #[cfg(debug_assertions)]
    pub fn restyled(&self, change: impl FnOnce(&mut View)) -> View {
        let mut view = self.shown.view.lock().unwrap();
        change(&mut view);
        view.clone()
    }

    pub fn view(&self) -> View {
        self.shown.view.lock().unwrap().clone()
    }

    pub fn act(&self, act: Act) {
        self.run(move |bots| bots.act(act));
    }

    /// Ends the bots' programs and then the app.
    #[cfg(feature = "direct")]
    pub fn quit(&self) {
        self.run(|bots| bots.quit());
    }

    pub fn attach(&self, files: Vec<Attachment>) {
        self.run(move |bots| bots.attach(files));
    }

    pub fn choose_icon(&self, bot: String, file: PathBuf) {
        self.run(move |bots| bots.choose_icon(bot, file));
    }

    pub fn add_bot_folder(&self, id: String, folder: PathBuf) {
        if let Some(path) = folder.to_str().map(str::to_owned) {
            self.run(move |bots| bots.add_bot_folder(&id, path));
        }
    }

    pub async fn notes(&self, id: String) -> std::result::Result<Vec<Note>, String> {
        let (send, receive) = oneshot::channel();
        self.run(move |bots| {
            let found = bots.now().view.roster.get(&id).is_some().then(|| bots.notes_of(&id));
            _ = send.send(found);
        });
        receive.await.ok().flatten().ok_or_else(|| "That bot is gone.".into())
    }

    /// Signs in to Gmail with the client in this file, which Google gave the user.
    #[cfg(feature = "direct")]
    pub fn connect_gmail(&self, client: PathBuf) {
        self.run(move |bots| bots.connect_gmail(client));
    }

    /// Save securely, with the value, or Cancel on a bot's card for a secret. Says why when it couldn't be saved.
    pub fn answer_secret(
        &self, bot: String, name: SecretName, value: Option<Secret>,
    ) -> impl Future<Output = std::result::Result<(), String>> + use<> {
        let (done, answered) = oneshot::channel();
        self.run(move |bots| bots.answer_secret(&bot, &name, value, done));
        async { answered.await.unwrap_or_else(|_| Err("GucciBot is quitting.".into())) }
    }

    /// Send, with what the user picked, or Cancel on a bot's card for a question. Says why when it wasn't taken.
    pub fn answer_question(
        &self, bot: String, picked: Option<Picked>,
    ) -> impl Future<Output = std::result::Result<(), String>> + use<> {
        let (done, answered) = oneshot::channel();
        self.run(move |bots| _ = done.send(bots.answer_question(&bot, picked)));
        async { answered.await.unwrap_or_else(|_| Err("GucciBot is quitting.".into())) }
    }

    /// A picture in a message or a draft, and its type.
    pub fn image(&self, id: &str) -> Option<(&'static str, Arc<[u8]>)> {
        self.shown.images.lock().unwrap().get(id).map(|image| (image.mime_type, image.data.clone()))
    }

    /// A bot's own icon, as a PNG.
    pub fn icon(&self, id: &str) -> Option<Arc<[u8]>> {
        self.shown.icons.lock().unwrap().get(id).cloned()
    }

    /// The picture for the Dock or taskbar.
    pub fn app_icon(&self, view: &View) -> Option<Arc<[u8]>> {
        match view.app_icon {
            AppIcon::Color(color) => Some(icon::app(color).into()),
            AppIcon::Bot => {
                let bot = view.roster.current();
                self.icon(&bot.id).or_else(|| icon::face(bot))
            }
        }
    }

    fn run(&self, job: impl FnOnce(&Rc<Bots>) + Send + 'static) {
        _ = self.jobs.send(Box::new(job));
    }
}

impl Shown {
    fn new(view: View, icons: HashMap<String, Arc<[u8]>>) -> Self {
        Self { view: Mutex::new(view), images: Mutex::default(), icons: Mutex::new(icons) }
    }
}

/// What a bot said to another, until the one who asked can tell the user.
#[derive(Clone, PartialEq)]
struct Answer {
    /// Tells it from another one with the same words.
    id: Uuid,
    to: String,
    from: String,
    text: String,
    heard: Heard,
}

impl Answer {
    fn new(to: &str, from: &str, text: String, heard: Heard) -> Self {
        Self { id: Uuid::new_v4(), to: to.into(), from: from.into(), text, heard }
    }
}

/// What the bot is doing for the user right now.
#[derive(Clone)]
struct Turn {
    following: Option<(guccibot_core::orders::ThreadRef, String)>,
    steer: Option<mpsc::UnboundedSender<brain::Steer>>,
    is_typing: bool,
    task: AbortHandle,
    is_stopped: Rc<Cell<bool>>,
}

struct State {
    pages: HashMap<String, history::Pages>,
    /// What the screens show. The draft in it is the current bot's.
    view: View,
    /// The other bots' unsent messages, and the threads they're for.
    drafts: HashMap<String, (Draft, Option<Contact>)>,
    shortcut: String,
    watches: Option<Value>,
    /// The last threads bots started, the newest at the end.
    labels: Vec<Label>,
    group: Option<String>,
    client: Option<T3Client>,
    /// Waits for the user to approve GucciBot in the browser.
    connecting: Option<AbortHandle>,
    #[cfg(feature = "direct")]
    direct: Option<Arc<guccibot_core::direct::threads::Direct>>,
    #[cfg(feature = "direct")]
    parked: direct::Parked,
    #[cfg(feature = "direct")]
    signing_in: BTreeMap<crate::view::Runner, direct::SigningIn>,
    /// Looks at what could run the bots. A new look stops it, so an older answer can't replace a newer one.
    #[cfg(feature = "direct")]
    checking: Option<AbortHandle>,
    /// What was said in T3 Code, by bot.
    #[cfg(feature = "direct")]
    kept: HashMap<String, Arc<guccibot_core::handoff::Kept>>,
    /// What the gate goes by. See `permissions`.
    #[cfg(feature = "direct")]
    policy: Arc<Mutex<permissions::Policy>>,
    #[cfg(feature = "direct")]
    mailboxes: crate::mail::Both<mail::Mailbox>,
    /// What other versions of GucciBot saved and this one knows nothing of.
    others_settings: serde_json::Map<String, Value>,
    skills: skills::Library,
    models: Vec<BrainModel>,
    /// The bots that have been talked to since the app started.
    brains: HashMap<String, Brain>,
    /// The current bot's, once the app has started.
    brain: Option<Brain>,
    /// Or why there's none. The same goes for the mouth.
    ears: Result<Arc<dyn Ears>>,
    mouth: Result<Rc<Mouth>>,
    looks: HashMap<String, String>,
    filed_until: Timestamp,
    /// The bot the user asked for, once the current one is done talking.
    put_through: Option<String>,
    overview: Option<Overview>,
    /// Along with the brain that looks at the threads for it.
    watcher: Option<(Watcher, Brain)>,
    round_speech: Vec<(String, String, String)>,
    news: Pending<News>,
    /// The bots that aren't told their news now.
    holds: HashMap<String, news::Hold>,
    /// What to say in a call about the news other bots got, with the bot.
    mentions: Vec<(String, String)>,
    answers: Pending<Answer>,
    /// The bots with an answer on its way, until their reply ends. With how often the bot had started over then.
    delivering: HashMap<String, Option<usize>>,
    /// Messages between bots since the user last spoke. Without a limit they could chat forever.
    exchanges: usize,
    /// Held while a bot hears something from another one.
    hearing: HashMap<String, Rc<tokio::sync::Mutex<()>>>,
    /// The bots with a turn that was going on already when their chat opened, until it ends. With how often the bot
    /// had started over then.
    followed: HashMap<String, Option<usize>>,
    /// The steps so far of the turns that no chat started, by bot.
    progress: HashMap<String, Vec<guccibot_core::activity::Step>>,
    /// What the bots are on all the user's computers, as far as this one knows.
    ledger: Ledger,
    /// Linked environments for cross-machine sync and remote execution.
    environments: Vec<Environment>,
    /// Optional Connect server for pairing codes.
    connect_url: Option<String>,
    /// Active SSE event listeners keyed by environment id.
    env_listeners: HashMap<String, AbortHandle>,
    keeps_in_sync: bool,
    /// The copies of icons the other computers get, by picture.
    small_pictures: HashMap<String, Vec<u8>>,
    /// What the other computers were last told via T3 Code, to tell it only once.
    told: Option<String>,
    /// What linked environments were last told, to tell it only once.
    told_remote: Option<String>,
    /// The threads of the bots this computer is home to, as last seen, so the others hear when one changes.
    conversations: BTreeMap<String, Conversation>,
    undelivered: Vec<Undelivered>,
    /// How often each bot started over, so what arrives late from an old conversation isn't told to the new one.
    restarts: HashMap<String, usize>,
    /// A bot gets one go at mending an order by itself each time the user asks for something, so it can't go
    /// round in circles. After that it hears what failed along with the user's next words.
    has_retried: bool,
    /// What the app has asked the user to say yes to.
    asked: Option<Asked>,
    waiting_for_answer: Option<AbortHandle>,
    turn: Option<Turn>,
    /// Listens for as long as a call goes on, alongside every reply.
    call: Option<AbortHandle>,
    interruption: Option<Interruption>,
    #[cfg(feature = "direct")]
    writing_notion: bool,
    #[cfg(feature = "direct")]
    notion_request: Option<notion::Request>,
    /// When the user last picked whom they talk to.
    last_passed_on: Timestamp,
    last_line: u64,
    /// How many chats were read to open them.
    recalls: usize,
    /// The last line that the user said rather than typed.
    spoken: Option<u64>,
}

impl State {
    fn new(view: View) -> Self {
        Self {
            view,
            pages: HashMap::new(),
            drafts: HashMap::new(),
            shortcut: String::new(),
            watches: None,
            labels: vec![],
            group: None,
            client: None,
            connecting: None,
            #[cfg(feature = "direct")]
            direct: None,
            #[cfg(feature = "direct")]
            parked: Default::default(),
            #[cfg(feature = "direct")]
            signing_in: BTreeMap::new(),
            #[cfg(feature = "direct")]
            checking: None,
            #[cfg(feature = "direct")]
            kept: HashMap::new(),
            #[cfg(feature = "direct")]
            policy: Arc::default(),
            #[cfg(feature = "direct")]
            mailboxes: Default::default(),
            others_settings: Default::default(),
            skills: Default::default(),
            models: vec![],
            brains: HashMap::new(),
            brain: None,
            ears: Err(Error::new(NOT_READY)),
            mouth: Err(Error::new(NOT_READY)),
            looks: HashMap::new(),
            filed_until: Timestamp::MIN,
            put_through: None,
            overview: None,
            watcher: None,
            round_speech: vec![],
            news: Pending::default(),
            holds: HashMap::new(),
            mentions: vec![],
            answers: Pending::default(),
            delivering: HashMap::new(),
            exchanges: 0,
            hearing: HashMap::new(),
            followed: HashMap::new(),
            progress: HashMap::new(),
            ledger: Ledger::default(),
            environments: vec![],
            connect_url: None,
            env_listeners: HashMap::new(),
            keeps_in_sync: false,
            small_pictures: HashMap::new(),
            told: None,
            told_remote: None,
            conversations: BTreeMap::new(),
            undelivered: vec![],
            restarts: HashMap::new(),
            has_retried: false,
            asked: None,
            waiting_for_answer: None,
            turn: None,
            call: None,
            interruption: None,
            #[cfg(feature = "direct")]
            writing_notion: false,
            #[cfg(feature = "direct")]
            notion_request: None,
            last_passed_on: Timestamp::MIN,
            last_line: 0,
            recalls: 0,
            spoken: None,
        }
    }

    fn current(&self) -> &str {
        &self.view.roster.current().id
    }

    /// Whether the bot the user talks to has a question open, so their next words are its answer.
    fn is_asking(&self) -> bool {
        self.view.question.as_ref().is_some_and(|asking| asking.bot == self.current())
    }

    fn connection(&self) -> Option<T3Connection> {
        self.client.as_ref()?.connection.clone()
    }

    /// Whether the bots' own conversations run outside T3 Code, and so on this computer only.
    fn is_direct(&self) -> bool {
        #[cfg(feature = "direct")]
        return self.view.agents.runner != crate::view::Runner::T3Code;
        #[cfg(not(feature = "direct"))]
        false
    }

    /// What runs the bots' threads, once the app has found it.
    fn provider(&self) -> Option<Arc<dyn Provider>> {
        #[cfg(feature = "direct")]
        if self.is_direct() {
            return Some(self.direct.clone()?);
        }
        Some(self.client.clone()?.into())
    }

    fn draft_of(&mut self, bot: &str) -> Option<&mut Draft> {
        if bot == self.current() { Some(&mut self.view.draft) } else { self.drafts.get_mut(bot).map(|(draft, _)| draft) }
    }

    fn all_drafts(&mut self) -> impl Iterator<Item = &mut Draft> {
        self.drafts.values_mut().map(|(draft, _)| draft).chain([&mut self.view.draft])
    }

    /// Returns the new line's id.
    fn add_line(&mut self, kind: brain::Kind, text: &str, images: Vec<Picture>) -> u64 {
        let line = self.new_line(kind, text, images);
        let id = line.id;
        self.view.lines.push(line);
        id
    }

    fn new_line(&mut self, kind: brain::Kind, text: &str, images: Vec<Picture>) -> Line {
        self.last_line += 1;
        let (id, image_count) = (self.last_line, images.len());
        Line { created_at: Some(Timestamp::now().to_string()), id, kind, text: text.into(), images, image_count }
    }

    /// Every name a label can have. A label stays the same when its bot gets another name or is deleted.
    fn labels_known(&self) -> Vec<&str> {
        let names = self.view.roster.bots().iter().map(|bot| &bot.name);
        names.chain(self.labels.iter().map(|label| &label.bot)).map(String::as_str).collect()
    }

    /// The threads the user could talk to, called what they're called without the label of the bot that started them.
    fn contacts(&self, overview: &Overview) -> Vec<Contact> {
        let bots = self.labels_known();
        let name = |contact: Contact| Contact { name: label::take_off(&contact.name, &bots), ..contact };
        overview.contacts().into_iter().map(name).collect()
    }

    /// The threads that lost their label, or have another bot's, as far as the overview knows.
    fn unlabelled(&self, overview: &Overview) -> Vec<Label> {
        let (bots, threads) = (self.labels_known(), overview.contacts());
        let is_off = |label: &&Label| {
            let title = threads.iter().find(|it| it.thread == label.thread).map(|it| &it.name);
            title.is_some_and(|title| label::put_on(title, &label.bot, &bots) != *title)
        };
        self.labels.iter().filter(is_off).cloned().collect()
    }

    fn choose_model(&mut self, id: String) {
        self.view.models = Self::offered(&self.models, &id);
        self.view.model = id;
    }

    /// The models for the user to choose from. Of the older ones only the one with this id.
    fn offered(models: &[BrainModel], id: &str) -> Vec<Model> {
        let shown = models.iter().filter(|model| !model.is_legacy || model.id() == id);
        shown.map(|it| Model { id: it.id(), name: it.name.clone(), provider: it.provider_name.clone() }).collect()
    }

    fn model_for(&self, bot: &Profile) -> Option<BrainModel> {
        Self::model_among(&self.models, bot.model.as_deref(), bot.reasoning.as_deref())
    }

    fn model_among(models: &[BrainModel], chosen: Option<&str>, reasoning: Option<&str>) -> Option<BrainModel> {
        let mut model = BrainModel::preferred(models, chosen)?.clone();
        if let Some(level) = reasoning {
            let key = match model.provider.as_str() {
                "codex" => Some("reasoningEffort"),
                "claudeAgent" => Some("effort"),
                "antigravity" => Some("thought_level"),
                _ => None,
            };
            if let Some(key) = key {
                model.fast_option = Some(format!("{key}={level}"));
            }
        }
        Some(model)
    }

    /// Has the mouth sound like the current bot from the next sentence on.
    fn tune(&self) {
        if let Ok(mouth) = &self.mouth {
            let bot = self.view.roster.current();
            mouth.set_voice(&bot.voice);
            mouth.set_speed(self.view.speed_of(bot));
        }
    }
}

/// Everything behind a `Bot`, on its own thread.
struct Bots {
    setup: Setup,
    tell: Box<dyn Fn(Change)>,
    shown: Arc<Shown>,
    /// Does something here from another thread. It's weak, so the thread ends along with the last `Bot`.
    later: mpsc::WeakUnboundedSender<Job>,
    changed: Notify,
    /// Something changed that the other computers should hear about.
    sync_wanted: Notify,
    state: RefCell<State>,
    microphone: Microphone,
    /// Held while changing how the bots look in T3 Code, so that happens one change after the other.
    shelf: tokio::sync::Mutex<()>,
    /// The same for changing the hotkey.
    keys: tokio::sync::Mutex<()>,
}

fn not_running() -> Error {
    Error::new(format!("T3 Code isn't running on this {COMPUTER}. Open it and try again."))
}

/// Runs heavy work without holding up anything else.
async fn elsewhere<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(work).await.unwrap_or_else(|stopped| resume_unwind(stopped.into_panic()))
}

impl Bots {
    /// For looking. Never keep this, or what `change` gives, across an await.
    fn now(&self) -> Ref<'_, State> {
        self.state.borrow()
    }

    /// For changing something, which the screens then hear about.
    fn change(&self) -> RefMut<'_, State> {
        self.changed.notify_one();
        self.state.borrow_mut()
    }

    /// Marks a bot as having this for the user, and catches their eye when it's new and alerts are on.
    fn notice(&self, bot: &str, what: Attention) {
        let (is_new, alerts) = {
            let view = &mut self.change().view;
            (view.notice(bot, what), view.alerts)
        };
        if !is_new {
            return;
        }
        // It stays until they open the bot, even across a restart.
        self.save();
        if alerts == Alerts::On {
            (self.tell)(Change::Alert);
        }
    }

    async fn publish(&self) {
        loop {
            self.changed.notified().await;
            let view = {
                let mut state = self.state.borrow_mut();
                let drafts = state.drafts.values().map(|(draft, _)| draft).chain([&state.view.draft]);
                let glanced = state.view.glance.iter().flat_map(|glance| &glance.lines).flatten();
                let unsent = drafts.flat_map(|draft| {
                    let queued = draft.queued.iter().chain(&draft.pending).map(|message| &message.images);
                    std::iter::once(&draft.images).chain(queued)
                });
                let pictures = state.view.lines.iter().chain(glanced).map(|line| &line.images).chain(unsent);
                let used: Vec<_> = pictures.flatten().map(|picture| picture.id.as_str()).collect();
                self.shown.images.lock().unwrap().retain(|id, _| used.contains(&id.as_str()));
                let mut view = state.view.clone();
                for id in state.hearing.keys().chain(state.followed.keys()).filter(|id| state.is_followed(id)) {
                    view.activity.entry(id.clone()).or_insert(Activity::Working);
                }
                if state.turn.as_ref().is_some_and(|turn| turn.is_typing && !turn.is_stopped.get()) {
                    let activity = view.activity.entry(state.current().into()).or_insert(Activity::Typing);
                    *activity = (*activity).max(Activity::Typing);
                }
                if let Some(asked) = &state.asked {
                    view.activity.insert(asked.speaker().into(), Activity::Waiting);
                }
                state.show_reports(&self.setup, &mut view);
                view.earlier = state.earlier();
                view.remote_bots =
                    view.roster.bots().iter().filter(|b| state.ledger.home(&b.id).is_some()).map(|b| b.id.clone()).collect();
                view
            };
            let before = mem::replace(&mut *self.shown.view.lock().unwrap(), view.clone());
            if view == before {
                continue;
            }
            trace::changes(&before, &view);
            (self.tell)(Change::View(Box::new(view)));
            sleep(FRAME).await;
        }
    }

    // MARK: Tasks

    fn spawn(self: &Rc<Self>, work: impl Future<Output = ()> + 'static) -> AbortHandle {
        let this = self.clone();
        let task = async move {
            if AssertUnwindSafe(work).catch_unwind().await.is_err() {
                this.break_down();
            }
        };
        spawn_local(task).abort_handle()
    }

    /// Does this to the end, even when whoever waits for it is stopped.
    async fn see_through<T: 'static>(self: &Rc<Self>, work: impl Future<Output = T> + 'static) -> T {
        let (done, result) = oneshot::channel();
        self.spawn(async move { _ = done.send(work.await) });
        match result.await {
            Ok(result) => result,
            // It broke down, and the user has been told.
            Err(_) => std::future::pending().await,
        }
    }

    /// Has the bot do this until it's done or the user cuts in.
    fn start_turn(self: &Rc<Self>, work: impl AsyncFnOnce(&Rc<Self>) -> Result<()> + 'static) {
        let this = self.clone();
        let task = self.spawn(async move {
            if let Err(error) = work(&this).await {
                this.fail(error);
            }
        });
        self.change().turn = Some(Turn { following: None, steer: None, is_typing: false, task, is_stopped: Rc::default() });
    }

    fn stop_turn(&self) {
        #[cfg(feature = "direct")]
        self.dropped_notion();
        if let Some(turn) = &self.now().turn {
            turn.is_stopped.set(true);
            turn.task.abort();
        }
    }

    /// Something panicked, so what's left can't be trusted. Say so, and let them start over.
    fn break_down(&self) {
        self.stop_turn();
        self.leave_call();
        self.set_asked(None);
        let state = &mut *self.change();
        if let Ok(mouth) = &state.mouth {
            mouth.stop();
        }
        state.brain = None;
        state.holds.clear();
        state.delivering.clear();
        state.view.can_steer = false;
        for draft in state.all_drafts() {
            (draft.is_sending, draft.is_importing, draft.dictation) = (false, false, None);
            draft.pause_queue();
        }
        (state.view.is_hands_free, state.view.is_muted, state.view.glance) = (false, false, None);
        state.view.phase = Phase::Broken("Something went wrong inside GucciBot. Try again to start over.".into());
    }

    fn fail(self: &Rc<Self>, error: Error) {
        let current = self.now().current().to_string();
        let error = self.explain(&current, error);
        self.change().view.problem = Some(error.to_string());
        if self.now().view.is_hands_free {
            match &error {
                Error::Unreachable(words) | Error::Closed(words) => self.say_aloud(words),
                _ => self.say_aloud("Sorry, something went wrong."),
            }
        }
        // Stay out of hands-free, or a lasting fault would repeat itself out loud.
        self.change().view.phase = Phase::Thinking;
        self.set_hands_free(false);
        self.settle();
    }

    // MARK: Starting

    fn load(self: &Rc<Self>) {
        #[cfg(feature = "direct")]
        self.stop_signing_in();
        self.change().view.phase = Phase::Loading("Starting up…".into());
        let this = self.clone();
        self.spawn(async move {
            if let Err(error) = this.wake_up().await {
                this.change().view.phase = Phase::Broken(error.to_string());
            }
        });
    }

    async fn wake_up(self: &Rc<Self>) -> Result<()> {
        let found = T3Client::new(self.setup.t3.clone());
        let mut client = found.clone().unwrap_or_else(|_| T3Client::absent());
        let saved = T3Credential::saved(&self.setup.sign_in());
        let has_expired = saved.as_ref().is_some_and(T3Credential::has_expired);
        client.connection = saved.as_ref().filter(|_| !has_expired).and_then(|it| (self.setup.connect)(&self.setup, it));
        if saved.is_some() && client.connection.is_none() {
            let why = if has_expired { RAN_OUT.into() } else { not_running().to_string() };
            self.change().view.connection_problem = Some(why);
            if !has_expired {
                self.connect_once_it_runs();
            }
        }
        self.change().client = Some(client.clone());
        #[cfg(feature = "direct")]
        {
            self.change().view.agents.has_t3_code = client.is_installed();
            self.gather(client.clone());
            if self.now().view.agents.is_undecided {
                self.offer_providers();
                return Ok(());
            }
        }
        let models = if self.now().is_direct() {
            #[cfg(not(feature = "direct"))]
            unreachable!();
            #[cfg(feature = "direct")]
            self.reach_agent().await?
        } else {
            found?;
            BrainModel::available(&self.setup.t3_home.join("caches"))
        };
        let (current, model) = {
            let state = &mut *self.change();
            (state.models, state.brains) = (models, HashMap::new());
            state.holds.retain(|_, hold| *hold == news::Hold::Telling);
            let current = state.view.roster.current().clone();
            let Some(model) = state.model_for(&current).map(|model| model.id()) else {
                return Err(Error::new("I can't find a provider that's ready in T3 Code. Set one up there, then try again."));
            };
            (current, model)
        };
        {
            let state = &mut *self.change();
            state.choose_model(model);
            state.view.voices = voices::all().map(String::from).collect();
            state.view.voices.sort();
        }
        self.load_voice().await;
        self.load_ears().await;
        self.change().view.phase = Phase::Loading("Waking up the brain…".into());
        // Whose home is where comes from the ledger, so it has to be up to date first.
        self.observe();
        let brain = self.brain_of(&current)?;
        #[cfg(feature = "direct")]
        self.catch_up(&current.id).await;
        // A bot whose home can't be reached now stays, and the user can talk to the others meanwhile.
        let away = match self.wake(&current.id, &brain).await {
            Err(error @ (Error::Unreachable(_) | Error::Closed(_))) => Some(self.explain(&current.id, error)),
            woken => woken.map(|()| None)?,
        };
        // It's gone by now if the approval ran out.
        let connection = self.now().connection();
        if let Some(connection) = connection {
            self.watch(connection);
        }
        // Before `get_ready`, whose message to wake the bot would start a turn of its own.
        let (lines, turn) = tokio::join!(self.history(&current.id, &brain), brain.running());
        {
            let state = &mut *self.change();
            if let Some(lines) = lines {
                state.view.show_lines(&current.id, lines);
            }
            state.brain = Some(brain.clone());
            let missing = [state.mouth.as_ref().err(), state.ears.as_ref().err().filter(|_| state.view.has_microphone)];
            let missing: Vec<_> = missing.into_iter().flatten().map(Error::to_string).collect();
            if !missing.is_empty() {
                state.view.problem = Some(format!("{} You can still type to me.", missing.join(" ")));
            }
            if let Some(away) = away {
                state.view.problem = Some(away.to_string());
            }
        }
        self.start_hotkey().await;
        self.keep_ready();
        self.change().view.phase = Phase::Ready;
        if let Some(turn) = turn {
            self.follow(&current.id, &brain, turn);
        }
        self.get_ready();
        self.shelve_all();
        self.watch_threads(brain);
        self.keep_in_sync();
        // There may be news from before a restart.
        self.speak_up_when_quiet();
        Ok(())
    }

    async fn load_voice(&self) {
        if self.now().mouth.is_ok() {
            return;
        }
        self.change().view.phase = Phase::Loading("Getting the voice ready…".into());
        let (load, models) = (self.setup.senses.load_voice.clone(), self.setup.models());
        let voice = elsewhere(move || load(&models)).await.map_err(Error::new);
        let state = &mut *self.change();
        let chosen = &state.view.roster.current().voice;
        let senses = &self.setup.senses;
        let stream = senses.elevenlabs.clone().map(crate::voice::elevenlabs::Stream::new);
        state.mouth = voice.map(|voice| Rc::new(Mouth::new(voice, senses.line.clone(), chosen, stream)));
        state.tune();
    }

    async fn load_ears(&self) {
        let may_listen = (self.setup.senses.may_listen)().await;
        self.change().view.has_microphone = may_listen;
        if !may_listen {
            self.change().ears = Err(Error::new(NO_MICROPHONE));
        }
        if !may_listen || self.now().ears.is_ok() {
            return;
        }
        self.change().view.phase = Phase::Loading("Getting speech recognition ready…".into());
        let (load, models, later) = (self.setup.senses.load_ears.clone(), self.setup.models(), self.later.clone());
        let progress = move |Progress { part, bytes }| {
            let show = move |bots: &Rc<Bots>| {
                // One that comes late must not bring this back.
                if part < 1.0 && bots.now().ears.is_err() && matches!(bots.now().view.phase, Phase::Loading(_)) {
                    let percent = (part * 100.0) as u32;
                    // Short enough for one line in the smallest window, with the size kept together.
                    let what = match bytes {
                        Some(it) => format!("Getting speech recognition… {percent}% of {}\u{a0}MB", (it as f64 / 1e6).round()),
                        None => format!("Getting speech recognition ready… {percent}%"),
                    };
                    bots.change().view.phase = Phase::Loading(what);
                }
            };
            if let Some(later) = later.upgrade() {
                _ = later.send(Box::new(show));
            }
        };
        let ears = elsewhere(move || load(&models, &progress)).await.map_err(Error::new);
        self.change().ears = ears;
    }

    fn display(&self, history: Vec<brain::Line>) -> Vec<Line> {
        let mut lines = vec![];
        for brain::Line { created_at, mut kind, text, input, image_count } in history {
            if let brain::Kind::SentThread(id) = &mut kind
                && let Some(contact) = self.now().view.contacts.iter().find(|c| c.thread.id == *id)
            {
                id.clone_from(&contact.name);
            }
            let images =
                input.images().iter().map(|image| self.known(image).unwrap_or_else(|| self.keep(image.clone()))).collect();
            let id = {
                let mut state = self.state.borrow_mut();
                state.last_line += 1;
                state.last_line
            };
            lines.push(Line { created_at, id, kind, text, images, image_count });
        }
        lines
    }

    /// The picture the page has of this image already.
    fn known(&self, image: &ChatImage) -> Option<Picture> {
        let images = self.shown.images.lock().unwrap();
        images.iter().find(|(_, shown)| *shown == image).map(|(id, _)| Picture { id: id.clone(), name: image.name.clone() })
    }

    /// Lets the page show this picture for as long as a message or draft has it.
    fn keep(&self, image: ChatImage) -> Picture {
        let picture = Picture { id: Uuid::new_v4().to_string(), name: image.name.clone() };
        self.shown.images.lock().unwrap().insert(picture.id.clone(), image);
        picture
    }

    fn save(&self) {
        if let Err(error) = self.try_save() {
            log::warn!("GucciBot couldn't save its settings: {error}");
        }
    }

    fn try_save(&self) -> std::io::Result<()> {
        self.observe();
        let settings = {
            let state = self.now();
            #[cfg(feature = "direct")]
            let (roster, direct) = state.saved();
            #[cfg(not(feature = "direct"))]
            let roster = state.view.roster.clone();
            Settings {
                bots: Some(roster),
                skills: Some(state.skills.clone()),
                pause: Some(state.view.pause),
                speed: Some(state.view.speed),
                speaks_up: Some(state.view.speaks_up),
                shows_in_tray: Some(state.view.shows_in_tray),
                theme: Some(state.view.theme),
                app_icon: Some(state.view.app_icon),
                keeps_ready: Some(state.view.keeps_ready),
                alerts: Some(state.view.alerts),
                attention: Some(state.view.attention.clone()),
                shortcut: Some(state.shortcut.clone()),
                watches: state.watches.clone(),
                news: Some(state.news.waiting().to_vec()),
                question: state.view.question.clone(),
                replies: Some(state.view.replies.clone()),
                labels: Some(state.labels.clone()),
                group: state.group.clone(),
                sync: Some(state.ledger.clone()),
                environments: Some(state.environments.clone()),
                connect_url: state.connect_url.clone(),
                #[cfg(feature = "direct")]
                direct: Some(direct),
                #[cfg(feature = "direct")]
                computer: Some(state.view.agents.computer),
                #[cfg(feature = "direct")]
                gmail: Some(state.mailboxes.gmail.saved()),
                #[cfg(feature = "direct")]
                outlook: Some(state.mailboxes.outlook.saved()),
                rest: state.others_settings.clone(),
            }
        };
        // Whatever changed, the gate goes by it from now on.
        #[cfg(feature = "direct")]
        self.refresh_policy();
        settings.save(&self.setup.settings())
    }

    // MARK: Connection

    /// Asks the user, in the browser, to let GucciBot talk to T3 Code directly.
    fn connect(self: &Rc<Self>) {
        if self.now().view.is_connecting {
            return;
        }
        if self.now().brain.is_none() {
            self.change().view.connection_problem = Some("GucciBot isn't ready yet. Try again once it has started.".into());
            return;
        }
        let this = self.clone();
        let task = self.spawn(async move {
            let result = this.sign_in().await;
            let state = &mut *this.change();
            (state.connecting, state.view.is_connecting) = (None, false);
            if let Err(error) = result {
                state.view.connection_problem = Some(error.to_string());
            }
        });
        let state = &mut *self.change();
        state.connecting = Some(task);
        (state.view.is_connecting, state.view.connection_problem) = (true, None);
    }

    /// The user gave up on the browser.
    fn cancel_connect(&self) {
        let state = &mut *self.change();
        if let Some(task) = state.connecting.take() {
            task.abort();
            state.view.is_connecting = false;
        }
    }

    /// Goes on with the saved sign-in, if there's one and T3 Code is running.
    fn connect_with_saved(self: &Rc<Self>) -> bool {
        let saved = T3Credential::load(&self.setup.sign_in());
        let Some(connection) = saved.and_then(|it| (self.setup.connect)(&self.setup, &it)) else { return false };
        self.begin(connection);
        true
    }

    /// T3 Code can start later than GucciBot, such as when both open at login.
    fn connect_once_it_runs(self: &Rc<Self>) {
        let this = self.clone();
        self.spawn(async move {
            loop {
                sleep(this.setup.second * 5).await;
                let is_done = this.now().connection().is_some() || T3Credential::load(&this.setup.sign_in()).is_none();
                if is_done || !this.now().view.is_connecting && this.now().brain.is_some() && this.connect_with_saved() {
                    return;
                }
            }
        });
    }

    async fn sign_in(self: &Rc<Self>) -> Result<()> {
        if self.now().connection().is_none() && self.connect_with_saved() {
            return Ok(());
        }
        let server = sign_in::local_server(&self.setup.t3_home).ok_or_else(not_running)?;
        let credential = sign_in::run(&server, |page| (self.tell)(Change::Open(page.to_string()))).await?;
        credential.save(&self.setup.sign_in())?;
        let connection = (self.setup.connect)(&self.setup, &credential).ok_or_else(not_running)?;
        self.begin(connection);
        self.change().view.problem = None;
        (self.tell)(Change::Front);
        Ok(())
    }

    fn begin(self: &Rc<Self>, connection: T3Connection) {
        self.use_connection(Some(connection.clone()));
        self.watch(connection);
        self.shelve_all();
        self.sync_wanted.notify_one();
        self.get_ready();
    }

    fn watch(&self, connection: T3Connection) {
        let state = &mut *self.change();
        state.overview = Some(Overview::new(connection));
        (state.view.is_connected, state.view.connection_problem) = (true, None);
    }

    /// T3 Code doesn't accept the sign-in any more.
    fn sign_out(&self) {
        // Several bots can find out, also after the user disconnected.
        if self.now().connection().is_none() {
            return;
        }
        _ = std::fs::remove_file(self.setup.sign_in());
        self.drop_connection();
        self.change().view.connection_problem = Some(RAN_OUT.into());
    }

    /// The user doesn't want the direct connection any more. Bots in T3 Code go on through the `t3` command.
    fn disconnect_t3(&self) {
        self.cancel_connect();
        let removed = std::fs::remove_file(self.setup.sign_in());
        if removed.is_err_and(|error| error.kind() != std::io::ErrorKind::NotFound) {
            // It would connect again by itself at the next start.
            self.change().view.connection_problem = Some("I couldn't remove the T3 Code sign-in. Try again.".into());
            return;
        }
        self.drop_connection();
        self.change().view.connection_problem = None;
    }

    fn drop_connection(&self) {
        {
            let state = &mut *self.change();
            (state.overview, state.view.is_connected) = (None, false);
            state.view.local_projects.clear();
        }
        self.use_connection(None);
    }

    fn use_connection(&self, connection: Option<T3Connection>) {
        let state = &mut *self.change();
        if let Some(client) = &mut state.client {
            client.connection = connection.clone();
        }
        #[cfg(feature = "direct")]
        if let Some(direct) = &state.direct {
            direct.use_connection(connection.clone());
        }
        for brain in state.brains.values().chain(state.watcher.as_ref().map(|(_, brain)| brain)) {
            brain.use_connection(connection.clone());
        }
    }

    /// Uses the time before the user's next words to wake the brain and look at every machine.
    fn get_ready(self: &Rc<Self>) {
        let (overview, brain) = (self.now().overview.clone(), self.now().brain.clone());
        if let Some(overview) = overview {
            let this = self.clone();
            self.spawn(async move {
                overview.refresh();
                // What's known first, then what this look found.
                this.show_contacts(&overview);
                overview.report(Duration::from_secs(6)).await;
                this.show_contacts(&overview);
                let unlabelled = this.now().unlabelled(&overview);
                this.label(unlabelled);
            });
        }
        if !self.now().is_direct()
            && let Some(brain) = brain
        {
            self.spawn(async move { brain.wake_if_asleep().await });
        }
    }

    /// Shows the threads as far as the overview knows them.
    fn show_contacts(&self, overview: &Overview) {
        let contacts = self.now().contacts(overview);
        let view = &mut self.change().view;
        view.contacts = contacts;
        view.local_projects = overview.local_project_names();
        // Pick up a new nickname.
        let thread = view.contact.as_ref().map(|contact| &contact.thread);
        if let Some(now) = view.contacts.iter().find(|it| Some(&it.thread) == thread) {
            view.contact = Some(now.clone());
        }
    }

    async fn wake(self: &Rc<Self>, id: &str, brain: &Brain) -> Result<()> {
        let (this, id, brain) = (self.clone(), id.to_string(), brain.clone());
        self.see_through(async move {
            // It may have been deleted while its chat was opening.
            if this.now().view.roster.get(&id).is_none() {
                return Ok(());
            }
            let thread = match brain.prepare().await {
                // The approval ran out or was taken back. Carry on the slower way.
                Err(Error::SignedOut) => {
                    this.sign_out();
                    brain.prepare().await?
                }
                thread => thread?,
            };
            // The bot may have moved to its home computer's thread meanwhile, and this is the brain from before.
            if this.now().brains.get(&id).is_some_and(|known| known.is_same(&brain)) {
                this.edit(&id, |bot| {
                    (bot.thread, bot.taught, bot.told_rules) = (Some(thread), brain.taught(), brain.told_rules());
                });
                this.shelve(&id);
                return Ok(());
            }
            // It started here just as the bot moved to its home computer, so it's a second conversation.
            let has_moved = this.now().view.roster.get(&id).is_some_and(|bot| bot.home.is_some());
            let connection = this.now().connection();
            if let Some(connection) = connection.filter(|_| has_moved && !brain.is_elsewhere()) {
                _ = connection.organize(&thread, "archive").await;
            }
            Ok(())
        })
        .await
    }

    // MARK: Acting

    fn act(self: &Rc<Self>, act: Act) {
        trace::act(&act);
        let current = self.now().current().to_string();
        match act {
            Act::Type { bot, text } => {
                if self.now().view.draft.text.is_empty() {
                    self.get_ready();
                }
                // Windows that open later still get it, but nobody hears of it.
                if bot == current {
                    self.shown.view.lock().unwrap().draft.text = text.clone();
                }
                if let Some(draft) = self.state.borrow_mut().draft_of(&bot) {
                    draft.text = text;
                }
            }
            Act::ReplyToProvider { bot, request, picked } => {
                if bot == current {
                    self.reply_to_provider(&request, picked);
                }
            }
            Act::Submit { bot } => {
                if bot == current {
                    self.submit(false);
                }
            }
            Act::Steer { bot, id } => {
                if bot == current {
                    match id {
                        Some(id) => self.steer(&id),
                        None => self.submit(true),
                    }
                }
            }
            Act::EditQueued { id } => self.edit_queued(&id),
            Act::RemoveQueued { id } => {
                self.change().view.draft.remove_queued(&id);
            }
            Act::ResumeQueue { bot } => {
                if bot == current {
                    self.resume_queue();
                }
            }
            Act::RemoveImage { id } => self.change().view.draft.images.retain(|image| image.id != id),
            Act::DismissDraftProblem => self.change().view.draft.problem = None,
            Act::Stop => self.stop(),
            Act::Talk => self.talk(),
            Act::SendRecording => self.send_recording(),
            Act::CancelRecording => self.cancel_recording(),
            Act::StartDictation => self.start_dictation(),
            Act::FinishDictation => self.finish_dictation(),
            Act::CancelDictation => self.cancel_dictation(),
            Act::StartCall => self.set_hands_free(true),
            Act::HangUp => self.hang_up(),
            Act::ToggleMute => self.toggle_mute(),
            Act::TalkTo { thread } => self.talk_to(thread),
            Act::LoadEarlier { id } => self.load_earlier(id),
            Act::SwitchTo { id } => self.open_chat(&id),
            Act::PutThrough { id } => self.switch_to(&id),
            Act::Make { name, job, voice, appearance } => {
                let voice = Some(voice.as_str()).filter(|voice| !voice.is_empty());
                match self.make(&name, &job, voice, appearance) {
                    Some(id) => self.open_chat(&id),
                    None => self.say_taken(&name),
                }
            }
            Act::ExportBundle { id } => self.copy_bundle(&id),
            Act::Delete { id } => self.delete(&id),
            Act::Rename { id, name } => self.rename(&id, &name),
            Act::SetTag { id, tag } => self.edit(&id, |bot| bot.tag = tag),
            Act::ChangeJob { id, job } => self.change_job(&id, &job),
            // The user's own changes, so nobody has to say yes to them.
            Act::LaunchAtLogin { enabled } => {
                if let Some(login) = &self.setup.launch_at_login {
                    let result = (login.set)(enabled);
                    let view = &mut self.change().view;
                    view.launch_at_login = (login.is_on)();
                    if let Err(error) = result {
                        view.problem = Some(error);
                    }
                }
            }
            Act::SaveRound { id, round, name, source, threads, minutes, schedule, consent, vault, access, run_in } => self
                .save_round(
                    &id,
                    round,
                    &name,
                    source,
                    minutes,
                    schedule,
                    run_in,
                    consent.as_deref().map(|runner| (runner, threads, vault, access)),
                ),
            Act::RunRound { id, round } => self.run_round(&id, &round),
            Act::RemoveRound { id, round } => self.remove_round(&id, &round),
            Act::SwitchRound { id, round, paused } => self.switch_round(&id, &round, paused),
            Act::AddRule { id, text } => {
                if let Some(text) = rules::typed(&text)
                    && self.change_rules(&id, &RuleChange::Add { text }, Author::User)
                {
                    self.tell_rules(&id);
                }
            }
            Act::EditRule { id, rule, text } => {
                if let Some(text) = rules::typed(&text)
                    && self.change_rules(&id, &RuleChange::Edit { rule, text }, Author::User)
                {
                    self.tell_rules(&id);
                }
            }
            Act::RemoveRule { id, rule } => {
                if self.change_rules(&id, &RuleChange::Remove { rule }, Author::User) {
                    self.tell_rules(&id);
                }
            }
            Act::SwitchRule { id, rule, is_on } => {
                if self.change_rules(&id, &RuleChange::Switch { rule, is_on }, Author::User) {
                    self.tell_rules(&id);
                }
            }
            Act::SetRuleKind { id, rule, kind } => {
                if self.change_rules(&id, &RuleChange::Kind { rule, kind }, Author::User) {
                    self.tell_rules(&id);
                }
            }
            Act::CopyRules { id, rules, to } => self.copy_rules(&id, &rules, &to),
            Act::AnswerProposal { yes } => self.answer_proposal(yes),
            Act::TeamUp { bots, with } => self.regroup(|roster| bots.iter().for_each(|bot| roster.team_up(bot, &with))),
            Act::Place { bots, group, before } => self.regroup(|roster| roster.place(&bots, group.as_deref(), before.as_deref())),
            Act::MakeGroup { bot } => self.regroup(|roster| roster.make_group(bot.as_deref())),
            Act::RenameGroup { id, name } => {
                let name = tidy(&name);
                self.regroup(|roster| {
                    if let Some(group) = roster.group_mut(&id).filter(|_| !name.is_empty()) {
                        group.name = name;
                    }
                });
            }
            Act::SetTeam { id, on } => self.regroup(|roster| {
                if let Some(group) = roster.group_mut(&id) {
                    group.is_team = on;
                }
            }),
            Act::RemoveGroup { id } => self.regroup(|roster| roster.remove_group(&id)),
            Act::ChooseAppearance { id, appearance } => {
                self.edit(&id, |bot| bot.choose_appearance(appearance));
                self.shelve(&id);
            }
            Act::UseOriginalIcon => self.set_icon(None, &current),
            Act::ChooseModel { id } => self.choose_model(id),
            Act::ChooseReasoning { reasoning } => self.choose_reasoning(reasoning),
            Act::AddBotFolder { id, folder } => self.add_bot_folder(&id, folder),
            Act::RemoveBotFolder { id, folder } => self.remove_bot_folder(&id, &folder),
            Act::RemoveNote { bot, note } => self.remove_note(&bot, &note),
            Act::ChooseVoice { name } => self.choose_voice(name),
            Act::PreviewVoice => self.preview_voice(),
            Act::PauseHotkey => self.pause_hotkey(),
            Act::ChooseShortcut { keys } => self.choose_shortcut(keys),
            Act::ChoosePause { pause } => {
                self.change().view.pause = pause;
                self.save();
            }
            Act::ChooseSpeed { speed } => {
                self.change().view.speed = speed;
                self.save();
                // A bot with a speed of its own sounds no different.
                let is_own = self.now().view.roster.current().speed.is_some();
                if is_own { self.now().tune() } else { self.try_out_speed() }
            }
            Act::ChooseBotSpeed { speed } => {
                self.edit(&current, |bot| bot.speed = speed);
                self.try_out_speed();
            }
            Act::ChooseTheme { theme } => {
                self.change().view.theme = theme;
                self.save();
            }
            Act::ChooseAppIcon { icon } => {
                self.change().view.app_icon = icon;
                self.save();
            }
            Act::ChooseAlerts { alerts } => {
                self.change().view.choose_alerts(alerts);
                self.save();
            }
            Act::Look { on } => {
                if self.change().view.look(on) {
                    self.save();
                }
            }
            Act::SpeakUp { on } => {
                self.change().view.speaks_up = on;
                self.save();
            }
            Act::ShowInTray { on } => {
                self.change().view.shows_in_tray = on;
                self.save();
            }
            Act::KeepReady { on } => {
                self.change().view.keeps_ready = on;
                self.keep_ready();
                self.save();
            }
            Act::Connect => self.connect(),
            Act::CancelConnect => self.cancel_connect(),
            Act::DisconnectT3 => self.disconnect_t3(),
            Act::RetryEnvironment { id } => self.retry_environment(&id),
            Act::UnlinkEnvironment { id } => self.unlink_environment(&id),
            Act::SetBotHome { bot, environment } => self.set_bot_home(&bot, environment),
            Act::SetConnectUrl { url } => self.set_connect_url(url),
            #[cfg(feature = "direct")]
            Act::RunWith { runner } => self.run_with(runner),
            #[cfg(feature = "direct")]
            Act::CheckAgents => {
                let is_choosing = self.now().view.phase == Phase::Choosing;
                if is_choosing { self.offer_providers() } else { self.act(Act::TryAgain) }
            }
            #[cfg(feature = "direct")]
            Act::StartWith { runner, model } => self.start_with(runner, model),
            #[cfg(feature = "direct")]
            Act::SignIn { runner } => self.sign_in_to(runner),
            #[cfg(feature = "direct")]
            Act::CancelSignIn { runner } => self.cancel_sign_in(runner),
            #[cfg(feature = "direct")]
            Act::GiveCode { runner, code } => self.give_code(runner, &code),
            #[cfg(feature = "direct")]
            Act::Decide { thread, request, answer } => self.decide(&thread, &request, answer),
            #[cfg(feature = "direct")]
            Act::ChooseBotComputer { id, computer } => self.edit(&id, |bot| bot.computer = computer),
            #[cfg(feature = "direct")]
            Act::ChooseComputer { computer } => {
                self.change().view.agents.computer = computer;
                self.save();
            }
            #[cfg(feature = "direct")]
            Act::ConnectOutlook { client, access } => self.connect_outlook(client.as_deref(), access),
            #[cfg(feature = "direct")]
            Act::ReconnectMail { service } => self.reconnect_mail(service),
            #[cfg(feature = "direct")]
            Act::CancelMail { service } => self.cancel_mail(service),
            #[cfg(feature = "direct")]
            Act::DisconnectMail { service } => self.disconnect_mail(service),
            #[cfg(feature = "direct")]
            Act::ChooseMailAccess { service, access } => self.choose_mail_access(service, access),
            #[cfg(feature = "direct")]
            Act::LetBotUseMail { service, bot, on } => self.let_bot_use_mail(service, bot, on),
            #[cfg(feature = "direct")]
            Act::WatchMail { service, what } => self.watch_mail(service, what),
            #[cfg(feature = "direct")]
            Act::UnwatchMail { service, what } => self.unwatch_mail(service, &what),
            #[cfg(feature = "direct")]
            Act::DecideNotion { id, approve } => self.decide_notion(&id, approve),
            #[cfg(feature = "direct")]
            Act::ChooseNotionPage { id, page } => self.choose_notion_page(&id, &page),
            #[cfg(feature = "direct")]
            Act::SendMail { id } => self.send_mail(&id),
            #[cfg(feature = "direct")]
            Act::AddEvent { id } => self.add_event(&id),
            #[cfg(feature = "direct")]
            Act::DismissMail { id } => self.dismiss_mail(&id),
            #[cfg(feature = "direct")]
            Act::DismissNewMail => self.change().view.mail.news.clear(),
            #[cfg(all(test, unix))]
            Act::NewConversation => self.new_conversation(),
            Act::NewChat { bot, thread } => self.change_chat(&bot, &thread, archive::Change::New),
            Act::DeleteHistory { bot, thread, archived } => {
                self.change_chat(&bot, &thread, if archived { archive::Change::DeleteArchive } else { archive::Change::Delete });
            }
            Act::AutoChats { bot, on } => self.auto_chats(&bot, on),
            Act::DismissProblem => self.change().view.problem = None,
            Act::TryAgain => {
                if matches!(self.now().view.phase, Phase::Broken(_)) {
                    self.load();
                }
            }
        }
    }

    /// Sends what the user says next to this thread, or back to the bot without one.
    fn talk_to(&self, thread: Option<ThreadRef>) {
        let state = &mut *self.change();
        state.last_passed_on = Timestamp::now();
        let view = &mut state.view;
        view.contact = view.contacts.iter().chain(&view.contact).find(|it| Some(&it.thread) == thread.as_ref()).cloned();
    }

    fn choose_voice(self: &Rc<Self>, name: String) {
        let bot = self.now().view.roster.current().clone();
        if name == bot.voice || !self.now().view.voices.contains(&name) {
            return;
        }
        self.edit(&bot.id, |bot| bot.voice = name.clone());
        let Ok(mouth) = self.now().mouth.clone() else { return };
        if self.now().brain.is_none() || !self.now().view.is_open() {
            return self.now().tune();
        }
        self.interrupt();
        self.change().view.phase = Phase::Speaking;
        self.start_turn(async move |this| {
            this.now().tune();
            mouth.preview_local(&name);
            mouth.finish().await;
            this.settle();
            Ok(())
        });
    }

    /// Lets the user hear the current bot at its new speed, in the voice it really speaks with.
    fn try_out_speed(self: &Rc<Self>) {
        let Ok(mouth) = self.now().mouth.clone() else { return };
        if self.now().brain.is_none() || !self.now().view.is_open() {
            return self.now().tune();
        }
        self.interrupt();
        self.change().view.phase = Phase::Speaking;
        self.start_turn(async move |this| {
            this.now().tune();
            if !mouth.preview_elevenlabs() {
                mouth.preview_local(&this.now().view.roster.current().voice);
            }
            mouth.finish().await;
            this.settle();
            Ok(())
        });
    }

    fn preview_voice(self: &Rc<Self>) {
        if self.now().view.phase != Phase::Ready || self.now().asked.is_some() {
            return;
        }
        let Ok(mouth) = self.now().mouth.clone() else {
            self.change().view.problem = Some("The voice isn’t ready. Try restarting GucciBot.".into());
            return;
        };
        if !mouth.preview_elevenlabs() {
            return;
        }
        self.change().view.phase = Phase::Speaking;
        self.start_turn(async move |this| {
            mouth.finish().await;
            this.settle();
            Ok(())
        });
    }

    fn choose_model(self: &Rc<Self>, id: String) {
        let found = {
            let state = self.now();
            let current = state.view.roster.current().clone();
            let mut model = state.models.iter().find(|model| model.id() == id && id != state.view.model).cloned();
            if let (Some(model), Some(level)) = (&mut model, current.reasoning.as_deref()) {
                let key = match model.provider.as_str() {
                    "codex" => Some("reasoningEffort"),
                    "claudeAgent" => Some("effort"),
                    "antigravity" => Some("thought_level"),
                    _ => None,
                };
                if let Some(key) = key {
                    model.fast_option = Some(format!("{key}={level}"));
                }
            }
            model.zip(state.brain.clone())
        };
        let Some((model, brain)) = found else { return };
        let current = self.now().current().to_string();
        if let Some(home) = self.away(&current) {
            let name = self.now().view.roster.current().name.clone();
            self.change().view.problem =
                Some(format!("{name} thinks with the brain chosen on {home}, where its conversation is."));
            return;
        }
        let previous = self.now().view.model.clone();
        let bot = self.now().current().to_string();
        self.change().choose_model(id.clone());
        let this = self.clone();
        self.spawn(async move {
            if brain.use_model(model).await.is_ok() {
                this.edit(&bot, |bot| bot.model = Some(id));
                this.change().view.problem = None;
                return;
            }
            let state = &mut *this.change();
            if state.current() == bot {
                state.choose_model(previous);
            }
            state.view.problem = Some("I couldn't switch brains. If it's busy, try again when it's done.".into());
        });
    }

    fn choose_reasoning(self: &Rc<Self>, reasoning: Option<String>) {
        let reasoning = reasoning
            .map(|value| value.trim().to_ascii_lowercase())
            .filter(|value| matches!(value.as_str(), "low" | "medium" | "high" | "xhigh"));
        let current = self.now().current().to_string();
        if let Some(home) = self.away(&current) {
            let name = self.now().view.roster.current().name.clone();
            self.change().view.problem =
                Some(format!("{name} thinks with the brain chosen on {home}, where its conversation is."));
            return;
        }
        self.edit(&current, |bot| bot.reasoning = reasoning.clone());
        let next = {
            let state = self.now();
            let bot = state.view.roster.current();
            state.model_for(bot).zip(state.brain.clone())
        };
        let Some((model, brain)) = next else { return };
        let this = self.clone();
        self.spawn(async move {
            if brain.use_model(model).await.is_ok() {
                this.change().view.problem = None;
            }
        });
    }

    fn add_bot_folder(&self, id: &str, folder: String) {
        let trimmed = folder.trim();
        let path = Path::new(trimmed);
        if !path.is_absolute() || trimmed.contains(char::is_control) {
            self.change().view.problem = Some("Choose an absolute folder path.".into());
            return;
        }
        let normalized = path.to_string_lossy().into_owned();
        let mut limit_reached = false;
        self.edit(id, |bot| {
            if bot.folders.contains(&normalized) {
                return;
            }
            if bot.folders.len() >= guccibot_core::roster::MAX_BOT_FOLDERS {
                limit_reached = true;
                return;
            }
            bot.folders.push(normalized);
        });
        if limit_reached {
            self.change().view.problem =
                Some(format!("A bot can have at most {} attached folders.", guccibot_core::roster::MAX_BOT_FOLDERS));
        }
    }

    fn remove_bot_folder(&self, id: &str, folder: &str) {
        self.edit(id, |bot| bot.folders.retain(|existing| existing != folder));
    }
}
