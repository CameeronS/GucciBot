//! What the screens show and what the user can do on them. The screens only draw a `View` and send `Act`s
//! back, so everything the app knows lives in Rust.

use std::{collections::BTreeMap, mem};

#[cfg(feature = "direct")]
use crate::mail::{Access, Appointment, Both, Heading, Service};
#[cfg(feature = "direct")]
use guccibot_core::direct::{antigravity, claude, codex, known_as};
#[cfg(feature = "direct")]
use guccibot_core::permissions::Computer;
use guccibot_core::{
    environments::EnvironmentSummary,
    orders::ThreadRef,
    overview::Contact,
    question::Question,
    replies::{Replies, Written},
    roster::{Appearance, Profile, Roster, Tag},
    rules::{Kind as RuleKind, Rule},
    speed::Speed,
    vault::SecretName,
};
use jiff::ZonedDateTime;
use serde::{Deserialize, Serialize, Serializer, ser::SerializeStruct};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "is", content = "what", rename_all = "camelCase")]
pub enum Phase {
    /// The app isn't ready, or the bot is starting over.
    Loading(String),
    /// A new install, until the user has chosen what runs the bots.
    #[cfg_attr(not(feature = "direct"), allow(dead_code))]
    Choosing,
    /// Reading the current bot's chat. Everything else goes on as usual.
    Opening,
    Ready,
    /// Recording, or in a call and waiting for someone to talk.
    Listening,
    /// Taking down words for the draft.
    Dictating,
    Transcribing,
    Thinking,
    Speaking,
    Broken(String),
}

/// What the bot's face does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Mood {
    Asleep,
    Awake,
    Listening,
    Thinking,
    Speaking,
}

/// How long a silence means "I'm done talking" in a call.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Pause {
    Short,
    #[default]
    Normal,
    Long,
}

/// Light or dark for the chat and Settings. The call bar is always dark.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

/// What GucciBot looks like in the Dock and the taskbar while it's open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AppIcon {
    /// Its own icon, in one of the bots' colors.
    Color(usize),
    /// The current bot's face or picture.
    Bot,
}

impl Default for AppIcon {
    fn default() -> Self {
        Self::Color(0)
    }
}

/// Why a bot wants the user to come and look, from least to most pressing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Attention {
    Message,
    Finished,
    Question,
}

/// What a bot is doing now, in increasing order of priority when several things overlap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Activity {
    Working,
    Round,
    Typing,
    Speaking,
    Waiting,
}

/// How bots let the user know they have something for them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Alerts {
    /// Markers, a flash of the taskbar or Dock while the chat is in the background, and the bot mentions it.
    #[default]
    On,
    /// Only the markers.
    Quiet,
    Off,
}

/// A picture the page gets from `guccibot://image/ID`, so it isn't sent along with every change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Picture {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub created_at: Option<String>,
    /// Stays the same while the line grows.
    pub id: u64,
    pub kind: guccibot_core::brain::Kind,
    pub text: String,
    pub images: Vec<Picture>,
    /// Can be more than `images`, for messages from before the app started.
    pub image_count: usize,
}

/// Another bot's chat, open in the window during a call. The call itself stays with the current bot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Glance {
    pub bot: String,
    /// None until T3 Code has said what's in it.
    pub lines: Option<Vec<Line>>,
}

/// What the user submitted while a reply was still in progress.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Queued {
    pub id: String,
    pub text: String,
    pub images: Vec<Picture>,
    #[serde(serialize_with = "serialize_contact")]
    pub contact: Option<Contact>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Steering {
    Requested(String),
    Sending(String),
}

impl Steering {
    pub fn id(&self) -> &str {
        match self {
            Self::Requested(id) | Self::Sending(id) => id,
        }
    }
}

/// A bot's unsent messages. They survive switching bots and failed sends.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    /// Only for showing. The page owns the text while the user types, and takes this one over when `revision`
    /// changes or another bot's draft appears. Then their typing never jumps back.
    pub text: String,
    /// Goes up each time the app itself changes the text.
    pub revision: u64,
    /// The words so far while dictating, shown after the text until the user accepts them.
    pub dictation: Option<String>,
    pub images: Vec<Picture>,
    pub problem: Option<String>,
    pub is_sending: bool,
    pub is_importing: bool,
    pub queued: Vec<Queued>,
    pub is_paused: bool,
    pub steering: Option<Steering>,
    /// Held until the thread accepts it, so a failed send can put it back.
    #[serde(skip)]
    pub pending: Option<Queued>,
}

/// A rule or skill waiting for the user’s approval.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Proposed {
    pub bot: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill: Option<String>,
    pub question: String,
}

/// A secret a bot asked for, while its card waits for the user to type it. The value never comes here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SecretAsked {
    pub bot: String,
    pub name: SecretName,
    pub why: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProviderQuestion {
    pub bot: String,
    pub request: String,
    #[serde(skip)]
    pub id: String,
    #[serde(flatten)]
    pub question: Question,
}

/// The question a bot asked, while its card waits for the user's answer. It's kept over a restart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asking {
    pub bot: String,
    #[serde(flatten)]
    pub question: Question,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub provider: String,
}

/// What runs the bots' own conversations.
#[cfg(feature = "direct")]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Runner {
    #[default]
    T3Code,
    Claude,
    Codex,
    Antigravity,
}

#[cfg(feature = "direct")]
impl Runner {
    /// What the user knows it by.
    pub fn name(self) -> &'static str {
        match self {
            Self::T3Code => guccibot_core::handoff::T3_CODE,
            Self::Claude => known_as(claude::PROVIDER),
            Self::Codex => known_as(codex::PROVIDER),
            Self::Antigravity => known_as(antigravity::PROVIDER),
        }
    }

    /// The one with this name that runs on this computer, as a round saves it.
    pub fn local(name: &str) -> Option<Self> {
        [Self::Claude, Self::Codex, Self::Antigravity].into_iter().find(|runner| runner.name() == name)
    }
}

/// Running the bots' own conversations outside T3 Code.
#[cfg(feature = "direct")]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Agents {
    /// The user's choice.
    pub runner: Runner,
    /// They haven't chosen yet, so the runner means nothing.
    pub is_undecided: bool,
    /// What they can choose from at the first start. Later only the runner, while they have to sign in to it.
    pub providers: Vec<Provider>,
    /// Whether the `t3` command is there.
    pub has_t3_code: bool,
    pub switch_blocked: bool,
    /// Such as "Claude Code 2.1.352". Nothing while looking, or when there's a problem.
    pub found: Option<String>,
    /// Why they can't run that way, in words the user can act on.
    pub problem: Option<String>,
    /// What bots wait for the user to allow, the oldest first.
    pub approvals: Vec<Approval>,
    /// What bots may do on this computer without asking.
    pub computer: Computer,
}

#[cfg(feature = "direct")]
impl Agents {
    pub fn standing(&self, runner: Runner) -> Option<&Standing> {
        self.providers.iter().find(|it| it.runner == runner).map(|it| &it.standing)
    }

    pub fn stand(&mut self, runner: Runner, standing: Standing) {
        self.providers.retain(|it| it.runner != runner);
        self.providers.push(Provider { runner, standing });
        self.providers.sort_by_key(|it| (it.runner == Runner::T3Code, it.runner));
    }
}

/// Something that could run the bots.
#[cfg(feature = "direct")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Provider {
    pub runner: Runner,
    #[serde(flatten)]
    pub standing: Standing,
}

#[cfg(feature = "direct")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "is", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Standing {
    Checking,
    Missing,
    SignedOut {
        /// Why the last sign-in didn't work.
        problem: Option<String>,
    },
    SigningIn {
        /// For when the browser didn't open. None until the agent has said it. It never goes in the journal.
        page: Option<String>,
        /// Whether the page can give the user a code for the agent.
        takes_code: bool,
    },
    Ready {
        /// Such as "Claude Code 2.1.352".
        name: String,
        models: Vec<Model>,
        /// The id of the one to start with, unless the user picks another.
        model: String,
    },
    Trouble {
        problem: String,
    },
}

#[cfg(feature = "direct")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Approval {
    pub thread: String,
    /// The bot's name.
    pub title: String,
    pub request: String,
    /// The agent's name for it, such as "Bash".
    pub tool: String,
    /// The whole command, file or other input.
    pub input: String,
    pub about: Option<String>,
    /// Why it's asked, when GucciBot's check or a rule says.
    pub note: Option<String>,
    /// What Always allow would let the bot do from now on, such as Run commands that start with “git status”. None
    /// when it can only be allowed once.
    pub always: Option<String>,
}

/// The user's answer to a bot that asks.
#[cfg(feature = "direct")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Answer {
    Once,
    /// Saves a rule that lets it do the same without asking.
    Always,
    /// It doesn't try anything like it again until the user writes to it.
    Deny,
}

/// The user's mail and calendar, as far as the screens go. Bots never see any of this.
#[cfg(feature = "direct")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Mail {
    #[serde(flatten)]
    pub plugins: Both<MailPlugin>,
    /// What came for the user's watches since they last looked, the newest first.
    pub news: Vec<NewMail>,
    /// What bots looked up or wrote, the oldest first.
    pub cards: Vec<Card>,
}

#[cfg(feature = "direct")]
impl Default for Mail {
    fn default() -> Self {
        // Only Outlook has a choice.
        let gmail = MailPlugin { access: Access::Write, ..Default::default() };
        Self { plugins: Both { gmail, outlook: MailPlugin::default() }, news: vec![], cards: vec![] }
    }
}

/// One service, as Plugins shows it.
#[cfg(feature = "direct")]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MailPlugin {
    pub account: MailAccount,
    /// Whose sign-in there is, also while it needs another or is getting one.
    pub email: Option<String>,
    pub access: Access,
    /// Whether the app knows as which client to sign in, so the user needn't give it.
    pub is_set_up: bool,
    /// Whose or which new mail the user wants to hear about.
    pub watches: Vec<Watched>,
    /// The bots that may not use it.
    pub withheld: Vec<String>,
}

#[cfg(feature = "direct")]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(tag = "is", content = "what", rename_all = "camelCase")]
pub enum MailAccount {
    #[default]
    Off,
    /// The user is in the browser.
    Connecting,
    /// The address.
    Connected(String),
    Broken(String),
}

#[cfg(feature = "direct")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NewMail {
    pub service: Service,
    #[serde(flatten)]
    pub heading: Heading,
}

/// Only these, so what's typed can't turn into another search.
#[cfg(feature = "direct")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Watched {
    /// An address, or a domain for everyone there.
    From(String),
    Important,
    Primary,
    Updates,
    Promotions,
    Social,
    Forums,
}

#[cfg(feature = "direct")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Card {
    pub id: String,
    /// The bot that wanted it, whose chat it's in.
    pub bot: String,
    pub service: Service,
    pub note: Note,
}

/// Anything in here can be a stranger's words, so the page shows it as plain text.
#[cfg(feature = "direct")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "is", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Note {
    Looking {
        /// The search, or the days.
        search: String,
        what: Looked,
    },
    Answer {
        text: String,
        letters: Vec<Heading>,
        events: Vec<Appointment>,
    },
    Failed {
        why: String,
    },
    /// Exactly what goes out when the user clicks Send.
    Draft {
        to: Vec<String>,
        subject: String,
        body: String,
        stage: Stage,
    },
    /// Exactly what's added when the user clicks Add. The times are as in an [`Appointment`].
    Event {
        title: String,
        start: String,
        end: String,
        is_all_day: bool,
        place: String,
        guests: Vec<String>,
        notes: String,
        stage: Stage,
    },
}

/// Where the app looks.
#[cfg(feature = "direct")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Looked {
    Mail,
    Calendar,
}

#[cfg(feature = "direct")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "is", content = "what", rename_all = "camelCase")]
pub enum Stage {
    Ready,
    Sending,
    Sent,
    /// The service never said, so it may have arrived.
    Unsure,
    /// It wasn't sent or added, so the user can try again.
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub earlier: Option<Earlier>,
    pub phase: Phase,
    /// The current bot's conversation.
    pub lines: Vec<Line>,
    /// What the window shows in place of that, if anything.
    pub glance: Option<Glance>,
    pub problem: Option<String>,
    pub roster: Roster,
    /// The bots with an icon of their own, each with a number that changes along with the picture. The page
    /// gets it from `guccibot://icon/ID?NUMBER`.
    pub icons: Vec<(String, u64)>,
    pub draft: Draft,
    /// The thread the user's words go to, or none when they're talking to the bot itself.
    pub contact: Option<Contact>,
    pub contacts: Vec<Contact>,
    pub local_projects: Vec<String>,
    /// The ones to choose from. Older models are left out, unless one is in use.
    pub models: Vec<Model>,
    pub model: String,
    pub voices: Vec<String>,
    /// The hold-to-talk keys the way this computer writes them, such as ⌃ ⌥ Space or Ctrl Alt Space.
    pub shortcut: Vec<String>,
    pub has_microphone: bool,
    /// Whether the system tells GucciBot about the hold-to-talk keys.
    pub has_hotkey: bool,
    pub is_hands_free: bool,
    pub is_muted: bool,
    pub is_hearing_speech: bool,
    /// The recording goes on without holding the hotkey, until it's pressed again.
    pub is_locked: bool,
    /// Whether the microphone stays open between recordings, so they start at once.
    pub keeps_ready: bool,
    pub can_steer: bool,
    /// What the chat's own turn is doing now.
    pub current_step: Option<&'static str>,
    /// The same for turns that aren't part of the chat phase, by bot.
    pub steps: BTreeMap<String, &'static str>,
    /// Whether T3 Code has approved a direct connection, which makes everything quicker.
    pub is_connected: bool,
    pub is_connecting: bool,
    /// Why there's no direct connection, when that isn't what the user wanted.
    pub connection_problem: Option<String>,
    pub pause: Pause,
    /// How fast bots talk that have no speed of their own.
    pub speed: Speed,
    pub launch_at_login: bool,
    pub round_history: Vec<RoundReport>,
    pub running_rounds: std::collections::HashSet<String>,
    pub round_activity: BTreeMap<String, Vec<guccibot_core::activity::Step>>,
    pub remote_bots: Vec<String>,
    /// Linked environments, with secrets omitted.
    pub environments: Vec<EnvironmentSummary>,
    /// Optional Connect directory Worker URL for 6-character pairing.
    pub connect_url: Option<String>,
    pub speaks_up: bool,
    pub shows_in_tray: bool,
    pub theme: Theme,
    pub app_icon: AppIcon,
    #[cfg(feature = "direct")]
    pub agents: Agents,
    #[cfg(feature = "direct")]
    pub notion: Option<crate::notion::Proposal>,
    #[cfg(feature = "direct")]
    pub mail: Mail,
    /// The most pressing thing each bot has that the user hasn't seen, by bot.
    pub attention: BTreeMap<String, Attention>,
    /// Live work and requests that aren't part of the chat phase.
    pub activity: BTreeMap<String, Activity>,
    pub alerts: Alerts,
    /// How many replies each bot wrote, by bot.
    pub replies: BTreeMap<String, Replies>,
    pub proposed: Option<Proposed>,
    pub secret: Option<SecretAsked>,
    pub question: Option<Asking>,
    pub provider_question: Option<ProviderQuestion>,
    /// Whether the chat window is in front, so the user sees what the current bot says. The page doesn't need it.
    pub is_looking: bool,
}

/// The lines of a chat that was read again, where the ones the page has already keep their ids. With new ones it would
/// build the whole chat anew.
fn kept(before: Vec<Line>, mut now: Vec<Line>) -> Vec<Line> {
    let mut before = &before[..];
    for line in &mut now {
        let is_same = |old: &Line| (&old.kind, &old.text, &old.images) == (&line.kind, &line.text, &line.images);
        if let Some(at) = before.iter().position(is_same) {
            line.id = before[at].id;
            before = &before[at + 1..];
        }
    }
    now
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Earlier {
    Ready,
    Loading,
    Failed,
}

impl View {
    pub fn lines_for(&mut self, id: &str) -> Option<&mut Vec<Line>> {
        match &mut self.glance {
            Some(glance) if glance.bot == id => glance.lines.as_mut(),
            _ if self.roster.current().id == id => Some(&mut self.lines),
            _ => None,
        }
    }

    pub fn new(roster: Roster) -> Self {
        Self {
            phase: Phase::Loading("Starting up…".into()),
            earlier: None,
            lines: vec![],
            glance: None,
            problem: None,
            roster,
            icons: vec![],
            draft: Draft::default(),
            contact: None,
            contacts: vec![],
            local_projects: vec![],
            models: vec![],
            model: String::new(),
            voices: vec![],
            shortcut: if cfg!(target_os = "macos") { ["⌃", "⌥", "Space"] } else { ["Ctrl", "Alt", "Space"] }
                .map(String::from)
                .to_vec(),
            has_microphone: true,
            has_hotkey: true,
            is_hands_free: false,
            is_muted: false,
            is_hearing_speech: false,
            is_locked: false,
            keeps_ready: true,
            can_steer: false,
            current_step: None,
            steps: BTreeMap::new(),
            is_connected: false,
            is_connecting: false,
            connection_problem: None,
            pause: Pause::default(),
            speed: Speed::NORMAL,
            launch_at_login: false,
            remote_bots: vec![],
            environments: vec![],
            connect_url: None,
            round_history: Vec::new(),
            running_rounds: Default::default(),
            round_activity: BTreeMap::new(),
            speaks_up: true,
            shows_in_tray: true,
            theme: Theme::default(),
            app_icon: AppIcon::default(),
            #[cfg(feature = "direct")]
            agents: Agents::default(),
            #[cfg(feature = "direct")]
            notion: None,
            #[cfg(feature = "direct")]
            mail: Mail::default(),
            attention: BTreeMap::new(),
            activity: BTreeMap::new(),
            alerts: Alerts::default(),
            replies: BTreeMap::new(),
            proposed: None,
            secret: None,
            question: None,
            provider_question: None,
            is_looking: false,
        }
    }

    /// The bot whose chat the window shows. During a call the user can be talking to another one.
    pub fn shown(&self) -> &Profile {
        let glanced = self.glance.as_ref().and_then(|glance| self.roster.get(&glance.bot));
        glanced.unwrap_or(self.roster.current())
    }

    fn activity_of(&self, bot: &Profile) -> Option<Activity> {
        let has_round = bot.rounds.iter().any(|round| self.running_rounds.contains(&round.id));
        self.turn_of(bot).max(has_round.then_some(Activity::Round))
    }

    /// The same without its rounds, which the chat shows one by one.
    fn turn_of(&self, bot: &Profile) -> Option<Activity> {
        let mut activity = self.activity.get(&bot.id).copied();
        if self.secret.as_ref().is_some_and(|request| request.bot == bot.id)
            || self.provider_question.as_ref().is_some_and(|asking| asking.bot == bot.id)
            || self.question.as_ref().is_some_and(|asking| asking.bot == bot.id)
            || self.proposed.as_ref().is_some_and(|proposal| proposal.bot == bot.id)
        {
            return Some(Activity::Waiting);
        }
        if bot.id == self.roster.current().id {
            activity = activity.max(match self.phase {
                Phase::Thinking => Some(Activity::Working),
                Phase::Speaking => Some(Activity::Speaking),
                _ => None,
            });
        }
        activity
    }

    /// What the bot's turn is doing now, in a few words.
    fn step_of(&self, bot: &Profile) -> Option<&'static str> {
        let is_own = self.phase == Phase::Thinking && bot.id == self.roster.current().id;
        if is_own { self.current_step } else { self.steps.get(&bot.id).copied() }
    }

    /// Whether the current bot works on something that didn't start in its chat, while the user could type or talk.
    fn is_busy_elsewhere(&self) -> bool {
        *self.seen_phase() == Phase::Ready
            && matches!(self.turn_of(self.roster.current()), Some(Activity::Working | Activity::Typing))
    }

    /// Whether the window shows this bot's chat without a turn of the chat's own in it.
    pub fn shows_at_rest(&self, bot: &str) -> bool {
        match &self.glance {
            Some(glance) if glance.bot == bot => true,
            _ => self.roster.current().id == bot && matches!(self.phase, Phase::Opening | Phase::Ready | Phase::Listening),
        }
    }

    fn is_waiting(&self, bot: &Profile) -> bool {
        if self.activity_of(bot) == Some(Activity::Waiting) {
            return true;
        }
        #[cfg(feature = "direct")]
        if self.agents.approvals.iter().any(|approval| approval.title == bot.name) {
            return true;
        }
        false
    }

    /// Puts a bot's conversation in the window, unless the user has moved on to another one.
    pub fn show_lines(&mut self, bot: &str, lines: Vec<Line>) {
        match &mut self.glance {
            Some(glance) if glance.bot == bot => {
                let before = glance.lines.take().unwrap_or_default();
                glance.lines = Some(kept(before, lines));
            }
            _ if self.roster.current().id == bot => self.lines = kept(mem::take(&mut self.lines), lines),
            _ => {}
        }
    }

    /// How fast this bot talks: at its own speed, or everyone's.
    pub fn speed_of(&self, bot: &Profile) -> Speed {
        bot.speed.unwrap_or(self.speed)
    }

    /// Marks a bot as having this for the user, unless they're looking at it or talking to it already. Returns
    /// whether that's more pressing than what it had.
    pub fn notice(&mut self, bot: &str, what: Attention) -> bool {
        let is_seen = self.is_looking && (bot == self.shown().id || bot == self.roster.current().id);
        if self.alerts == Alerts::Off || is_seen || self.roster.get(bot).is_none() {
            return false;
        }
        if self.attention.get(bot).is_some_and(|before| *before >= what) {
            return false;
        }
        self.attention.insert(bot.into(), what);
        true
    }

    /// The user has seen what this bot has for them. Returns whether it had anything.
    pub fn read(&mut self, bot: &str) -> bool {
        self.attention.remove(bot).is_some()
    }

    /// The chat window came to the front, or left it. Returns whether that read anything.
    pub fn look(&mut self, on: bool) -> bool {
        self.is_looking = on;
        let shown = self.shown().id.clone();
        on && self.read(&shown)
    }

    /// Takes back what was saved before a restart, for the bots that are still there.
    pub fn remember(&mut self, mut saved: BTreeMap<String, Attention>) {
        if self.alerts == Alerts::Off {
            return;
        }
        saved.retain(|bot, _| self.roster.get(bot).is_some());
        self.attention = saved;
    }

    pub fn choose_alerts(&mut self, alerts: Alerts) {
        self.alerts = alerts;
        if alerts == Alerts::Off {
            self.attention.clear();
        }
    }

    /// A line for each bot but this one with something the user hasn't seen, for the bot they're talking to.
    pub fn waiting(&self, except: &str) -> Vec<String> {
        if self.alerts != Alerts::On {
            return vec![];
        }
        let line = |bot: &Profile| {
            let what = match self.attention.get(&bot.id)? {
                Attention::Message => "has a new message for the user",
                Attention::Finished => "finished something the user hasn't seen",
                Attention::Question => "has a question for the user",
            };
            Some(format!("{} {what}.", bot.name))
        };
        self.roster.bots().iter().filter(|bot| bot.id != except).filter_map(line).collect()
    }

    pub fn is_usable(&self) -> bool {
        !matches!(self.phase, Phase::Loading(_) | Phase::Choosing | Phase::Broken(_))
    }

    /// Whether the current bot's chat is there too.
    pub fn is_open(&self) -> bool {
        self.is_usable() && self.phase != Phase::Opening
    }

    pub fn is_dictating(&self) -> bool {
        matches!(self.phase, Phase::Dictating | Phase::Transcribing)
    }

    /// For the bot, with the hotkey. A call only listens.
    pub fn is_recording(&self) -> bool {
        self.phase == Phase::Listening && !self.is_hands_free
    }

    pub fn can_dictate(&self) -> bool {
        self.phase == Phase::Ready && self.has_microphone && !self.is_hands_free && !self.draft.is_sending
    }

    pub fn can_submit(&self) -> bool {
        self.phase == Phase::Ready || self.phase == Phase::Listening && self.is_hands_free && !self.is_hearing_speech
    }

    pub fn can_queue(&self) -> bool {
        matches!(self.phase, Phase::Opening | Phase::Thinking | Phase::Speaking)
            && !self.draft.is_sending
            && self.glance.is_none()
    }

    /// The phase as the user should see it. While a chat opens that's what comes next, so nothing changes twice.
    pub fn seen_phase(&self) -> &Phase {
        match &self.phase {
            Phase::Opening if self.is_hands_free => &Phase::Listening,
            Phase::Opening => &Phase::Ready,
            phase => phase,
        }
    }

    pub fn status(&self) -> String {
        match self.seen_phase() {
            Phase::Loading(what) | Phase::Broken(what) => return what.clone(),
            _ if self.is_busy_elsewhere() => self.step_of(self.roster.current()).unwrap_or("Working…"),
            Phase::Ready if self.has_microphone && self.has_hotkey => {
                return format!("Hold {} to talk", crate::bot::joined(&self.shortcut));
            }
            Phase::Choosing => "Choose a provider",
            Phase::Opening | Phase::Ready => "Ready to chat",
            Phase::Dictating => "Dictating…",
            Phase::Transcribing => "Transcribing…",
            Phase::Listening if self.is_muted => "Microphone muted",
            Phase::Listening if self.is_hearing_speech => "Hearing you…",
            Phase::Listening if self.is_locked => "Recording…",
            Phase::Listening => "Listening…",
            Phase::Thinking if self.draft.is_sending => "Sending…",
            Phase::Thinking if self.activity_of(self.roster.current()) == Some(Activity::Waiting) => "Needs you",
            Phase::Thinking => self.current_step.unwrap_or("Working…"),
            Phase::Speaking => "Speaking…",
        }
        .into()
    }

    pub fn mood(&self) -> Mood {
        match self.seen_phase() {
            Phase::Loading(_) | Phase::Choosing | Phase::Broken(_) => Mood::Asleep,
            _ if self.is_busy_elsewhere() => Mood::Thinking,
            Phase::Opening | Phase::Ready => Mood::Awake,
            Phase::Listening if self.is_muted => Mood::Awake,
            Phase::Dictating | Phase::Listening => Mood::Listening,
            Phase::Transcribing | Phase::Thinking => Mood::Thinking,
            Phase::Speaking => Mood::Speaking,
        }
    }
}

/// A custom picture takes precedence until the user removes it.
#[derive(Debug, PartialEq, Eq)]
pub enum Icon {
    Picture(u64),
    Face(Appearance),
}

impl Icon {
    pub fn for_bot(bot: &Profile, picture: Option<u64>) -> Self {
        picture.map_or_else(|| Self::Face(bot.appearance()), Self::Picture)
    }
}

/// What the page knows about a bot.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct RoundReport {
    pub when: String,
    pub task: String,
    pub result: String,
}

#[derive(Serialize)]
struct Bot<'a> {
    thread: Option<&'a str>,
    #[serde(rename = "autoChats")]
    auto_chats: bool,
    #[serde(rename = "archivedChats")]
    archived_chats: &'a [guccibot_core::roster::ArchivedChat],
    computer: Option<guccibot_core::permissions::Computer>,
    folders: &'a [String],
    id: &'a str,
    name: &'a str,
    tag: &'a Tag,
    job: &'a str,
    voice: &'a str,
    /// None follows everyone's speed.
    speed: Option<Speed>,
    reasoning: Option<&'a str>,
    #[serde(flatten)]
    appearance: Appearance,
    icon: Option<u64>,
    attention: Option<Attention>,
    activity: Option<Activity>,
    turn: Option<Activity>,
    step: Option<&'static str>,
    /// None for one on its own, also when its group is gone.
    group: Option<&'a str>,
    rounds: &'a [guccibot_core::rounds::Round],
    home: Option<&'a str>,
    away: bool,
    /// Each with its kind, also when that goes by its words.
    rules: Vec<Rule>,
    replies: Written,
}

#[derive(Serialize)]
struct Person<'a> {
    thread: &'a ThreadRef,
    name: &'a str,
    machine: &'a str,
}

impl<'a> From<&'a Contact> for Person<'a> {
    fn from(contact: &'a Contact) -> Self {
        Self { thread: &contact.thread, name: &contact.name, machine: &contact.machine }
    }
}

fn serialize_contact<S: Serializer>(contact: &Option<Contact>, to: S) -> Result<S::Ok, S::Error> {
    contact.as_ref().map(Person::from).serialize(to)
}

impl Serialize for View {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        let today = ZonedDateTime::now().date();
        let bot = |bot: &'_ Profile| self.icons.iter().find(|(id, _)| *id == bot.id).map(|(_, version)| *version);
        let bots: Vec<_> = self
            .roster
            .bots()
            .iter()
            .map(|it| Bot {
                id: &it.id,
                thread: it.thread.as_deref(),
                auto_chats: it.auto_chats,
                archived_chats: &it.archived_chats,
                name: &it.name,
                tag: &it.tag,
                job: &it.job,
                voice: &it.voice,
                speed: it.speed,
                reasoning: it.reasoning.as_deref(),
                appearance: it.appearance(),
                icon: bot(it),
                attention: self.attention.get(&it.id).copied(),
                activity: self.activity_of(it),
                turn: self.turn_of(it),
                step: self.step_of(it),
                group: self.roster.group_of(&it.id).map(|group| group.id.as_str()),
                rules: it.rules.iter().map(|rule| Rule { kind: Some(rule.kind()), ..rule.clone() }).collect(),
                computer: it.computer,
                folders: &it.folders,
                rounds: &it.rounds,
                home: it.home.as_deref(),
                away: it.home.is_some() || self.remote_bots.contains(&it.id),
                replies: self.replies.get(&it.id).map(|it| it.written(today)).unwrap_or_default(),
            })
            .collect();
        let waiting: Vec<&str> = self.roster.bots().iter().filter(|it| self.is_waiting(it)).map(|it| it.id.as_str()).collect();
        let mut view = to.serialize_struct("View", if cfg!(feature = "direct") { 55 } else { 52 })?;
        view.serialize_field("phase", &self.phase)?;
        view.serialize_field("status", &self.status())?;
        view.serialize_field("mood", &self.mood())?;
        view.serialize_field("isUsable", &self.is_usable())?;
        view.serialize_field("isDictating", &self.is_dictating())?;
        view.serialize_field("isRecording", &self.is_recording())?;
        view.serialize_field("canDictate", &self.can_dictate())?;
        view.serialize_field("canSteer", &(self.can_steer && self.draft.steering.is_none()))?;
        view.serialize_field("canSubmit", &(self.can_submit() || self.can_queue()))?;
        view.serialize_field("earlier", &self.earlier)?;
        view.serialize_field("lines", &self.lines)?;
        view.serialize_field("glance", &self.glance)?;
        view.serialize_field("problem", &self.problem)?;
        view.serialize_field("roundHistory", &self.round_history)?;
        view.serialize_field("runningRounds", &self.running_rounds)?;
        view.serialize_field("roundActivity", &self.round_activity)?;
        view.serialize_field("waiting", &waiting)?;
        view.serialize_field("bots", &bots)?;
        view.serialize_field("groups", self.roster.groups())?;
        view.serialize_field("current", &self.roster.current().id)?;
        view.serialize_field("draft", &self.draft)?;
        view.serialize_field("contact", &self.contact.as_ref().map(Person::from))?;
        view.serialize_field("localProjects", &self.local_projects)?;
        view.serialize_field("contacts", &self.contacts.iter().map(Person::from).collect::<Vec<_>>())?;
        view.serialize_field("models", &self.models)?;
        view.serialize_field("model", &self.model)?;
        view.serialize_field("voices", &self.voices)?;
        view.serialize_field("shortcut", &self.shortcut)?;
        view.serialize_field("hasMicrophone", &self.has_microphone)?;
        view.serialize_field("hasHotkey", &self.has_hotkey)?;
        view.serialize_field("isHandsFree", &self.is_hands_free)?;
        view.serialize_field("isMuted", &self.is_muted)?;
        view.serialize_field("isHearingSpeech", &self.is_hearing_speech)?;
        view.serialize_field("isLocked", &self.is_locked)?;
        view.serialize_field("keepsReady", &self.keeps_ready)?;
        view.serialize_field("isConnected", &self.is_connected)?;
        view.serialize_field("isConnecting", &self.is_connecting)?;
        view.serialize_field("connectionProblem", &self.connection_problem)?;
        view.serialize_field("pause", &self.pause)?;
        view.serialize_field("speed", &self.speed)?;
        view.serialize_field("canLaunchAtLogin", &cfg!(any(windows, target_os = "macos")))?;
        view.serialize_field("launchAtLogin", &self.launch_at_login)?;
        view.serialize_field("speaksUp", &self.speaks_up)?;
        view.serialize_field("showsInTray", &self.shows_in_tray)?;
        view.serialize_field("theme", &self.theme)?;
        view.serialize_field("appIcon", &self.app_icon)?;
        #[cfg(feature = "direct")]
        view.serialize_field("agents", &self.agents)?;
        #[cfg(feature = "direct")]
        view.serialize_field("notion", &self.notion)?;
        #[cfg(feature = "direct")]
        view.serialize_field("mail", &self.mail)?;
        view.serialize_field("alerts", &self.alerts)?;
        view.serialize_field("proposed", &self.proposed)?;
        view.serialize_field("secret", &self.secret)?;
        view.serialize_field("providerQuestion", &self.provider_question)?;
        view.serialize_field("question", &self.question)?;
        view.serialize_field("environments", &self.environments)?;
        view.serialize_field("connectUrl", &self.connect_url)?;
        view.end()
    }
}

/// Something the user did. The page sends it as `{"do": "switchTo", "id": "…"}`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum Act {
    LoadEarlier {
        id: String,
    },
    LaunchAtLogin {
        enabled: bool,
    },
    SaveRound {
        #[serde(default)]
        access: guccibot_core::rounds::RoundAccess,
        #[serde(default, rename = "runIn", alias = "run_in")]
        run_in: guccibot_core::rounds::RunPlace,
        id: String,
        round: Option<String>,
        name: String,
        source: guccibot_core::rounds::Source,
        #[serde(default)]
        threads: guccibot_core::rounds::Threads,
        #[serde(default)]
        vault: Option<guccibot_core::vault::Grant>,
        consent: Option<String>,
        minutes: u32,
        #[serde(default)]
        schedule: Option<guccibot_core::rounds::Schedule>,
    },
    RunRound {
        id: String,
        round: String,
    },
    RemoveRound {
        id: String,
        round: String,
    },
    SwitchRound {
        id: String,
        round: String,
        paused: bool,
    },
    /// The user typed. Nothing comes back for this, so a slow answer can't undo their next key.
    Type {
        /// The bot they were writing to, which may no longer be the current one.
        bot: String,
        text: String,
    },
    ReplyToProvider {
        bot: String,
        request: String,
        picked: Option<guccibot_core::question::Picked>,
    },
    Submit {
        bot: String,
    },
    Steer {
        bot: String,
        id: Option<String>,
    },
    EditQueued {
        id: String,
    },
    RemoveQueued {
        id: String,
    },
    ResumeQueue {
        bot: String,
    },
    RemoveImage {
        id: String,
    },
    DismissDraftProblem,
    /// Stops the reply.
    Stop,
    /// Starts a recording, as holding the hotkey does.
    Talk,
    SendRecording,
    CancelRecording,
    StartDictation,
    FinishDictation,
    CancelDictation,
    StartCall,
    HangUp,
    ToggleMute,
    /// Sends what the user says next to this thread, or back to the bot without one.
    TalkTo {
        thread: Option<ThreadRef>,
    },
    /// Opens a bot's chat. During a call the user goes on talking to the bot on the line.
    SwitchTo {
        id: String,
    },
    /// Has the user talk to this bot from now on, and takes a call along.
    PutThrough {
        id: String,
    },
    /// Makes a bot and opens its chat. An empty voice means any.
    Make {
        name: String,
        job: String,
        voice: String,
        appearance: Option<Appearance>,
    },
    ExportBundle {
        id: String,
    },
    ChooseAppearance {
        id: String,
        appearance: Appearance,
    },
    Delete {
        id: String,
    },
    Rename {
        id: String,
        name: String,
    },
    SetTag {
        id: String,
        tag: Tag,
    },
    /// Puts bots on another one's team, or makes them a team with it.
    TeamUp {
        bots: Vec<String>,
        with: String,
    },
    /// Puts bots, in this order, in a group or team, or on their own without one: just before `before`, or last
    /// there without it.
    Place {
        bots: Vec<String>,
        group: Option<String>,
        before: Option<String>,
    },
    /// Makes a group, with this bot in it if there is one.
    MakeGroup {
        bot: Option<String>,
    },
    RenameGroup {
        id: String,
        name: String,
    },
    /// Makes a group a team, or a team an ordinary group.
    SetTeam {
        id: String,
        on: bool,
    },
    /// Its bots stay, on their own.
    RemoveGroup {
        id: String,
    },
    ChangeJob {
        id: String,
        job: String,
    },
    /// The user's own change to a bot's rules. `rule` is the rule's id.
    AddRule {
        id: String,
        text: String,
    },
    EditRule {
        id: String,
        rule: String,
        text: String,
    },
    RemoveRule {
        id: String,
        rule: String,
    },
    SwitchRule {
        id: String,
        rule: String,
        #[serde(rename = "isOn")]
        is_on: bool,
    },
    SetRuleKind {
        id: String,
        rule: String,
        kind: RuleKind,
    },
    /// Copies these of a bot's rules to the bots in `to`.
    CopyRules {
        id: String,
        rules: Vec<String>,
        to: Vec<String>,
    },
    /// Approve or Decline for the change to its rules a bot proposed.
    AnswerProposal {
        yes: bool,
    },
    UseOriginalIcon,
    ChooseModel {
        id: String,
    },
    ChooseReasoning {
        reasoning: Option<String>,
    },
    AddBotFolder {
        id: String,
        folder: String,
    },
    RemoveBotFolder {
        id: String,
        folder: String,
    },
    RemoveNote {
        bot: String,
        note: String,
    },
    ChooseVoice {
        name: String,
    },
    PreviewVoice,
    /// Lets go of the hotkey while the user presses a new one.
    PauseHotkey,
    /// The new hotkey such as "Control+Alt+Space", or none to keep the old one.
    ChooseShortcut {
        keys: Option<String>,
    },
    ChoosePause {
        pause: Pause,
    },
    /// How fast bots talk that have no speed of their own.
    ChooseSpeed {
        speed: Speed,
    },
    /// How fast the current bot talks, or none to follow everyone's speed.
    ChooseBotSpeed {
        speed: Option<Speed>,
    },
    ChooseTheme {
        theme: Theme,
    },
    ChooseAppIcon {
        icon: AppIcon,
    },
    /// Off also forgets what the bots had for the user.
    ChooseAlerts {
        alerts: Alerts,
    },
    /// The chat window came to the front, or left it. In front, the user sees the current bot's news.
    Look {
        on: bool,
    },
    SpeakUp {
        on: bool,
    },
    ShowInTray {
        on: bool,
    },
    /// Whether the microphone stays open between recordings.
    KeepReady {
        on: bool,
    },
    Connect,
    /// The user gave up on T3 Code's page in the browser.
    CancelConnect,
    /// Forgets the T3 Code sign-in on this computer.
    DisconnectT3,
    /// Tries a linked computer again right now.
    RetryEnvironment {
        id: String,
    },
    UnlinkEnvironment {
        id: String,
    },
    SetBotHome {
        bot: String,
        environment: Option<String>,
    },
    SetConnectUrl {
        #[serde(default)]
        url: Option<String>,
    },
    #[cfg(feature = "direct")]
    RunWith {
        runner: Runner,
    },
    /// Looks again whether they can run that way, or at the first start what could run them.
    #[cfg(feature = "direct")]
    CheckAgents,
    /// What the user chose at the first start, and the model for the bot they start with.
    #[cfg(feature = "direct")]
    StartWith {
        runner: Runner,
        model: String,
    },
    #[cfg(feature = "direct")]
    SignIn {
        runner: Runner,
    },
    #[cfg(feature = "direct")]
    CancelSignIn {
        runner: Runner,
    },
    /// The code from the sign-in page.
    #[cfg(feature = "direct")]
    GiveCode {
        runner: Runner,
        code: String,
    },
    /// The user's answer to what a bot asks for.
    #[cfg(feature = "direct")]
    Decide {
        thread: String,
        request: String,
        answer: Answer,
    },
    #[cfg(feature = "direct")]
    ChooseBotComputer {
        id: String,
        computer: Option<Computer>,
    },
    #[cfg(feature = "direct")]
    ChooseComputer {
        computer: Computer,
    },
    /// Signs in to Outlook in the browser. Without a client it's as the one the app knows.
    #[cfg(feature = "direct")]
    ConnectOutlook {
        client: Option<String>,
        access: Access,
    },
    /// Signs in again, as the client the app knows.
    #[cfg(feature = "direct")]
    ReconnectMail {
        service: Service,
    },
    /// The user gave up on signing in in the browser.
    #[cfg(feature = "direct")]
    CancelMail {
        service: Service,
    },
    /// Signs out, here and at the service where it can be told.
    #[cfg(feature = "direct")]
    DisconnectMail {
        service: Service,
    },
    #[cfg(feature = "direct")]
    ChooseMailAccess {
        service: Service,
        access: Access,
    },
    #[cfg(feature = "direct")]
    LetBotUseMail {
        service: Service,
        bot: String,
        on: bool,
    },
    /// Says so when there's new mail like this, from now on.
    #[cfg(feature = "direct")]
    WatchMail {
        service: Service,
        what: Watched,
    },
    #[cfg(feature = "direct")]
    UnwatchMail {
        service: Service,
        what: Watched,
    },
    #[cfg(feature = "direct")]
    DecideNotion {
        id: String,
        approve: bool,
    },
    /// Sends the draft on this card, just as it is.
    #[cfg(feature = "direct")]
    SendMail {
        id: String,
    },
    /// Adds the event on this card, just as it is.
    #[cfg(feature = "direct")]
    AddEvent {
        id: String,
    },
    /// Closes a card. A draft on it is thrown away.
    #[cfg(feature = "direct")]
    DismissMail {
        id: String,
    },
    #[cfg(feature = "direct")]
    DismissNewMail,
    #[cfg(all(test, unix))]
    #[serde(skip)]
    NewConversation,
    NewChat {
        bot: String,
        thread: String,
    },
    DeleteHistory {
        bot: String,
        thread: String,
        #[serde(default)]
        archived: bool,
    },
    AutoChats {
        bot: String,
        on: bool,
    },
    DismissProblem,
    /// Starts over after the app couldn't start.
    TryAgain,
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    #[test]
    fn the_window_cannot_replace_the_bots_chat() {
        assert!(serde_json::from_value::<Act>(json!({"do":"newConversation"})).is_err());
    }

    #[test]
    fn save_round_accepts_a_clock_schedule_or_the_previous_interval_format() {
        use guccibot_core::rounds::{Schedule, Weekday};
        let mut action = json!({"do":"saveRound","id":"first","name":"Limits","source":"usage","minutes":10080});
        assert!(matches!(serde_json::from_value(action.clone()), Ok(Act::SaveRound { schedule: None, .. })));
        action["schedule"] = json!({"kind":"weekly","weekday":"Monday","hour":17,"minute":5});
        let expected = Schedule::Weekly { weekday: Weekday::Monday, hour: 17, minute: 5 };
        assert!(matches!(serde_json::from_value(action.clone()), Ok(Act::SaveRound { schedule: Some(s), .. }) if s == expected));
        action["schedule"]["weekday"] = json!("Funday");
        assert!(serde_json::from_value::<Act>(action.clone()).is_err());
        action["schedule"] = Value::Null;
        assert!(matches!(serde_json::from_value(action), Ok(Act::SaveRound { schedule: None, .. })));
    }

    #[test]
    fn faces_in_settings_actions_and_views() {
        let saved = json!({"id":"first", "name":"Max", "job":"", "voice":"Alfie", "color":4});
        let mut bot: Profile = serde_json::from_value(saved.clone()).unwrap();
        assert_eq!(json!(bot), saved);
        assert_eq!(bot.appearance(), Appearance { shape: 10, color: 4 });

        let mut make = json!({"do":"make", "name":"Max", "job":"", "voice":""});
        assert!(matches!(serde_json::from_value(make.clone()), Ok(Act::Make { appearance: None, .. })));
        make["appearance"] = json!({"shape":3, "color":9});
        let Act::Make { appearance: Some(chosen), .. } = serde_json::from_value(make).unwrap() else { panic!() };
        let change = json!({"do":"chooseAppearance", "id":"first", "appearance":{"shape":3, "color":9}});
        let Act::ChooseAppearance { appearance, .. } = serde_json::from_value(change).unwrap() else { panic!() };
        assert_eq!(appearance, chosen);
        bot.choose_appearance(appearance);
        let restored = serde_json::from_value(json!(bot)).unwrap();
        let view = json!(View::new(Roster::new(restored)));
        assert_eq!(view["bots"][0]["shape"], 3);
        assert_eq!(view["bots"][0]["color"], 9);
        assert_eq!(Icon::for_bot(&bot, Some(99)), Icon::Picture(99));
        assert_eq!(Icon::for_bot(&bot, None), Icon::Face(appearance));
    }

    #[test]
    fn the_page_sees_each_bots_rules_and_changes_them() {
        let read = |act: Value| serde_json::from_value::<Act>(act).unwrap();
        let (id, rule) = (String::from("max"), String::from("r1"));
        let text = String::from("Be brief");
        assert_eq!(
            read(json!({"do":"addRule", "id":"max", "text":"Be brief"})),
            Act::AddRule { id: id.clone(), text: text.clone() }
        );
        assert_eq!(
            read(json!({"do":"editRule", "id":"max", "rule":"r1", "text":"Be brief"})),
            Act::EditRule { id: id.clone(), rule: rule.clone(), text }
        );
        assert_eq!(
            read(json!({"do":"removeRule", "id":"max", "rule":"r1"})),
            Act::RemoveRule { id: id.clone(), rule: rule.clone() }
        );
        assert_eq!(
            read(json!({"do":"switchRule", "id":"max", "rule":"r1", "isOn":false})),
            Act::SwitchRule { id: id.clone(), rule: rule.clone(), is_on: false }
        );
        assert_eq!(
            read(json!({"do":"setRuleKind", "id":"max", "rule":"r1", "kind":"askFirst"})),
            Act::SetRuleKind { id, rule, kind: RuleKind::AskFirst }
        );
        assert_eq!(
            read(json!({"do":"copyRules", "id":"max", "rules":["r1", "r2"], "to":["w"]})),
            Act::CopyRules { id: "max".into(), rules: vec!["r1".into(), "r2".into()], to: vec!["w".into()] }
        );
        assert_eq!(read(json!({"do":"answerProposal", "yes":true})), Act::AnswerProposal { yes: true });

        let mut view = three().3;
        let added_by = guccibot_core::rules::Author::Bot("Potato".into());
        let rule = Rule {
            id: "r1".into(),
            text: "Never push to main".into(),
            is_on: false,
            added_by,
            added_at: 5,
            allows: None,
            kind: None,
        };
        let asks = Rule { id: "r2".into(), text: "Ask before releasing".into(), is_on: true, ..rule.clone() };
        view.roster.current_mut().rules = vec![rule, asks];
        view.proposed = Some(Proposed { skill: None, bot: view.roster.current().id.clone(), question: "Should I?".into() });
        let shown = json!(view);
        let expected = json!([{"id": "r1", "text": "Never push to main", "isOn": false,
            "addedBy": {"type": "bot", "name": "Potato"}, "addedAt": 5, "kind": "remember"},
            {"id": "r2", "text": "Ask before releasing", "isOn": true,
            "addedBy": {"type": "bot", "name": "Potato"}, "addedAt": 5, "kind": "askFirst"}]);
        assert_eq!((&shown["bots"][0]["rules"], &shown["bots"][1]["rules"]), (&expected, &json!([])));
        assert_eq!(shown["proposed"]["question"], "Should I?");
    }

    #[cfg(feature = "direct")]
    #[test]
    fn the_page_answers_a_bot_and_chooses_for_this_computer() {
        let read = |act: Value| serde_json::from_value::<Act>(act);
        let decide = |answer| Act::Decide { thread: "t".into(), request: "r".into(), answer };
        assert_eq!(read(json!({"do":"decide", "thread":"t", "request":"r", "answer":"always"})).unwrap(), decide(Answer::Always));
        assert_eq!(read(json!({"do":"decide", "thread":"t", "request":"r", "answer":"deny"})).unwrap(), decide(Answer::Deny));
        assert!(read(json!({"do":"decide", "thread":"t", "request":"r", "allows":true})).is_err());
        let choose = json!({"do":"chooseComputer", "computer":"neverAllow"});
        assert_eq!(read(choose).unwrap(), Act::ChooseComputer { computer: Computer::NeverAllow });
        assert_eq!(json!(three().3)["agents"]["computer"], "askEveryTime");
    }

    #[cfg(feature = "direct")]
    #[test]
    fn the_page_connects_mail_and_sees_each_service() {
        let read = |act: Value| serde_json::from_value::<Act>(act).unwrap();
        let connect = json!({"do": "connectOutlook", "client": null, "access": "read"});
        assert_eq!(read(connect), Act::ConnectOutlook { client: None, access: Access::Read });
        let (service, bot) = (Service::Outlook, String::from("chef"));
        for (act, expected) in [
            (json!({"do": "reconnectMail", "service": "gmail"}), Act::ReconnectMail { service: Service::Gmail }),
            (json!({"do": "cancelMail", "service": "outlook"}), Act::CancelMail { service }),
            (json!({"do": "disconnectMail", "service": "outlook"}), Act::DisconnectMail { service }),
            (
                json!({"do": "chooseMailAccess", "service": "outlook", "access": "write"}),
                Act::ChooseMailAccess { service, access: Access::Write },
            ),
            (
                json!({"do": "letBotUseMail", "service": "outlook", "bot": "chef", "on": false}),
                Act::LetBotUseMail { service, bot: bot.clone(), on: false },
            ),
            (
                json!({"do": "watchMail", "service": "outlook", "what": {"from": "a@x.com"}}),
                Act::WatchMail { service, what: Watched::From("a@x.com".into()) },
            ),
            (
                json!({"do": "unwatchMail", "service": "gmail", "what": "social"}),
                Act::UnwatchMail { service: Service::Gmail, what: Watched::Social },
            ),
            (json!({"do": "addEvent", "id": "1"}), Act::AddEvent { id: "1".into() }),
        ] {
            assert_eq!(read(act), expected);
        }

        let mut view = three().3;
        view.mail.plugins.outlook = MailPlugin {
            account: MailAccount::Broken("Signed out.".into()),
            email: Some("me@example.com".into()),
            is_set_up: true,
            watches: vec![Watched::Important],
            withheld: vec![bot.clone()],
            ..Default::default()
        };
        let heading = Heading { id: "1".into(), from: "Ann".into(), subject: "Hi".into(), at: 5 };
        view.mail.news = vec![NewMail { service, heading }];
        let event = Note::Event {
            title: "Trip".into(),
            start: "2026-12-24".into(),
            end: "2026-12-26".into(),
            is_all_day: true,
            place: String::new(),
            guests: vec![],
            notes: String::new(),
            stage: Stage::Ready,
        };
        let looking = Note::Looking { search: "2026-12-24".into(), what: Looked::Calendar };
        let card = |id: &str, note| Card { id: id.into(), bot: bot.clone(), service, note };
        view.mail.cards = vec![card("2", looking), card("3", event)];
        let expected = json!({
            "gmail": {"account": {"is": "off"}, "email": null, "access": "write", "isSetUp": false, "watches": [], "withheld": []},
            "outlook": {"account": {"is": "broken", "what": "Signed out."}, "email": "me@example.com", "access": "read",
                "isSetUp": true, "watches": ["important"], "withheld": ["chef"]},
            "news": [{"service": "outlook", "id": "1", "from": "Ann", "subject": "Hi", "at": 5}],
            "cards": [
                {"id": "2", "bot": "chef", "service": "outlook",
                    "note": {"is": "looking", "search": "2026-12-24", "what": "calendar"}},
                {"id": "3", "bot": "chef", "service": "outlook",
                    "note": {"is": "event", "title": "Trip", "start": "2026-12-24", "end": "2026-12-26", "isAllDay": true,
                        "place": "", "guests": [], "notes": "", "stage": {"is": "ready"}}},
            ],
        });
        assert_eq!(json!(view)["mail"], expected);
    }

    #[test]
    fn the_page_chooses_a_theme_and_starts_with_the_systems() {
        let choose = json!({"do":"chooseTheme", "theme":"light"});
        assert_eq!(serde_json::from_value::<Act>(choose).unwrap(), Act::ChooseTheme { theme: Theme::Light });
        let view = json!(View::new(Roster::new(Profile::new("Max", "Alfie"))));
        assert_eq!(view["theme"], "system");
    }

    #[test]
    fn the_page_chooses_speeds_as_numbers() {
        let choose = json!({"do":"chooseSpeed", "speed":1.15});
        assert_eq!(serde_json::from_value::<Act>(choose).unwrap(), Act::ChooseSpeed { speed: Speed::try_from(1.15).unwrap() });
        let follow = json!({"do":"chooseBotSpeed", "speed":null});
        assert_eq!(serde_json::from_value::<Act>(follow).unwrap(), Act::ChooseBotSpeed { speed: None });
        assert!(serde_json::from_value::<Act>(json!({"do":"chooseSpeed", "speed":4})).is_err());
        let mut view = View::new(Roster::new(Profile { speed: Speed::try_from(0.7).ok(), ..Profile::new("Max", "Alfie") }));
        view.speed = Speed::try_from(1.3).unwrap();
        let shown = json!(view);
        assert_eq!((&shown["speed"], &shown["bots"][0]["speed"]), (&json!(1.3), &json!(0.7)));
        assert_eq!(view.speed_of(view.roster.current()), Speed::try_from(0.7).unwrap());
    }

    #[test]
    fn the_page_groups_bots_and_sees_who_is_where() {
        let read = |act: Value| serde_json::from_value::<Act>(act).unwrap();
        let (bots, with, id) = (vec![String::from("chef"), String::from("max")], String::from("coach"), String::from("kitchen"));
        let team_up = json!({"do":"teamUp", "bots":["chef", "max"], "with":"coach"});
        assert_eq!(read(team_up), Act::TeamUp { bots: bots.clone(), with: with.clone() });
        let place = |group: Option<String>, before: Option<String>| Act::Place { bots: bots.clone(), group, before };
        let into = json!({"do":"place", "bots":["chef", "max"], "group":"kitchen", "before":"coach"});
        assert_eq!(read(into), place(Some(id.clone()), Some(with)));
        assert_eq!(read(json!({"do":"place", "bots":["chef", "max"], "group":null, "before":null})), place(None, None));
        assert_eq!(read(json!({"do":"makeGroup", "bot":null})), Act::MakeGroup { bot: None });
        let name = String::from("Kitchen");
        assert_eq!(
            read(json!({"do":"renameGroup", "id":"kitchen", "name":"Kitchen"})),
            Act::RenameGroup { id: id.clone(), name }
        );
        assert_eq!(read(json!({"do":"setTeam", "id":"kitchen", "on":true})), Act::SetTeam { id: id.clone(), on: true });
        assert_eq!(read(json!({"do":"removeGroup", "id":"kitchen"})), Act::RemoveGroup { id });

        let (_, chef, coach, mut view) = three();
        view.roster.team_up(&coach, &chef);
        view.roster.current_mut().group = Some("gone".into());
        let (team, shown) = (view.roster.groups()[0].id.clone(), json!(view));
        assert_eq!(shown["groups"], json!([{"id": team, "name": "Chef & Coach", "isTeam": true}]));
        let groups: Vec<_> = shown["bots"].as_array().unwrap().iter().map(|bot| &bot["group"]).collect();
        assert_eq!(groups, [&Value::Null, &json!(team), &json!(team)]);
    }

    /// Max, whom the user talks to, with Chef and Coach.
    fn three() -> (String, String, String, View) {
        let mut roster = Roster::new(Profile::new("Max", "Alfie"));
        let chef = roster.add("Chef", "", None, &[]).id.clone();
        let coach = roster.add("Coach", "", None, &[]).id.clone();
        let view = View::new(roster);
        (view.roster.current().id.clone(), chef, coach, view)
    }

    fn line(id: u64, text: &str, images: &[&str]) -> Line {
        let images: Vec<_> = images.iter().map(|id| Picture { id: (*id).into(), name: "a.png".into() }).collect();
        let (kind, image_count) = (guccibot_core::brain::Kind::User, images.len());
        Line { created_at: None, id, kind, text: text.into(), images, image_count }
    }

    #[test]
    fn a_chat_that_is_read_again_keeps_the_messages_the_page_has() {
        let (max, chef, _, mut view) = three();
        let again = || vec![line(7, "Yes", &[]), line(8, "", &["dog"]), line(9, "Yes", &[]), line(10, "Bye", &[])];
        let shown = |lines: &[Line]| lines.iter().map(|it| it.id).collect::<Vec<_>>();
        let before = [line(1, "", &["cat"]), line(2, "Yes", &[]), line(3, "", &["dog"]), line(4, "Yes", &[])];
        let kept = [2, 3, 4, 10];
        view.show_lines(&max, before.to_vec());
        view.show_lines(&max, again());
        assert_eq!(shown(&view.lines), kept);

        view.glance = Some(Glance { bot: chef.clone(), lines: None });
        view.show_lines(&chef, before.to_vec());
        view.show_lines(&chef, again());
        assert_eq!(shown(view.glance.unwrap().lines.as_ref().unwrap()), kept);
    }

    /// What the page shows for each bot, in order.
    fn marks(view: &View) -> Vec<Value> {
        json!(view)["bots"].as_array().unwrap().iter().map(|bot| bot["attention"].clone()).collect()
    }

    #[test]
    fn activity_follows_the_bot_even_while_another_chat_is_open() {
        use guccibot_core::rounds::{Round, Source};

        let (max, chef, coach, mut view) = three();
        let activity = |view: &View| {
            let shown = json!(view);
            [0, 1, 2].map(|i| shown["bots"][i].get("activity").unwrap().clone())
        };
        view.phase = Phase::Thinking;
        view.glance = Some(Glance { bot: chef.clone(), lines: None });
        view.notice(&coach, Attention::Question);
        let round = Round::new("Watch", Source::Watched, 15, 0).unwrap();
        view.running_rounds.insert(round.id.clone());
        view.roster.get_mut(&chef).unwrap().rounds.push(round);
        assert_eq!(activity(&view), [json!("working"), json!("round"), Value::Null]);

        view.activity.insert(max, Activity::Typing);
        assert_eq!(activity(&view)[0], "typing");
        view.phase = Phase::Speaking;
        view.proposed = Some(Proposed { skill: None, bot: chef, question: "Add the rule?".into() });
        assert_eq!(activity(&view), [json!("speaking"), json!("waiting"), Value::Null]);

        view.phase = Phase::Listening;
        view.activity.clear();
        view.proposed = None;
        view.running_rounds.clear();
        assert_eq!(activity(&view), [Value::Null, Value::Null, Value::Null]);
        assert_eq!(marks(&view)[2], "question");
    }

    #[test]
    fn a_chat_at_rest_says_what_its_bot_does_elsewhere() {
        let (max, chef, _, mut view) = three();
        let bot = |view: &View, i: usize| {
            let bot = &json!(view)["bots"][i];
            [bot["activity"].clone(), bot["turn"].clone(), bot["step"].clone()]
        };
        view.phase = Phase::Ready;
        for id in [&max, &chef] {
            view.activity.insert(id.clone(), Activity::Working);
            view.steps.insert(id.clone(), "Reading files");
        }
        let expected = [json!("working"), json!("working"), json!("Reading files")];
        assert_eq!((bot(&view, 0), bot(&view, 1)), (expected.clone(), expected));
        assert_eq!((view.mood(), view.status()), (Mood::Thinking, "Reading files".into()));

        // The chat's own turn goes first, and a call still says that it listens.
        (view.phase, view.current_step) = (Phase::Thinking, Some("Editing files"));
        assert_eq!((bot(&view, 0)[2].clone(), bot(&view, 1)[2].clone()), (json!("Editing files"), json!("Reading files")));
        (view.phase, view.is_hands_free) = (Phase::Listening, true);
        assert_eq!((view.mood(), view.status()), (Mood::Listening, "Listening…".into()));

        (view.phase, view.is_hands_free) = (Phase::Ready, false);
        view.activity.clear();
        view.steps.clear();
        assert_eq!((view.mood(), bot(&view, 0)), (Mood::Awake, [Value::Null, Value::Null, Value::Null]));
    }

    #[test]
    fn a_bot_shows_its_most_pressing_news_until_the_user_reads_it() {
        let (_, chef, _, mut view) = three();
        assert!(view.notice(&chef, Attention::Message));
        assert!(view.notice(&chef, Attention::Question));
        assert!(!view.notice(&chef, Attention::Finished), "a question is more pressing");
        assert!(!view.notice("gone", Attention::Message));
        assert_eq!(marks(&view), [Value::Null, json!("question"), Value::Null]);
        view.read(&chef);
        assert_eq!(marks(&view), vec![Value::Null; 3]);
    }

    #[test]
    fn the_current_bot_is_marked_only_while_the_user_looks_away() {
        let (max, chef, _, mut view) = three();
        view.look(true);
        assert!(!view.notice(&max, Attention::Finished));
        assert!(view.notice(&chef, Attention::Finished));
        view.look(false);
        assert!(view.notice(&max, Attention::Finished));
        assert_eq!(marks(&view), [json!("finished"), json!("finished"), Value::Null]);
        // Coming back reads only the bot they see.
        view.look(true);
        assert_eq!(marks(&view), [Value::Null, json!("finished"), Value::Null]);
    }

    #[test]
    fn during_a_call_the_window_reads_the_chat_it_shows() {
        let (max, chef, coach, mut view) = three();
        view.notice(&max, Attention::Finished);
        view.notice(&chef, Attention::Finished);
        view.glance = Some(Glance { bot: chef.clone(), lines: None });
        assert!(view.look(true));
        assert_eq!(marks(&view), [json!("finished"), Value::Null, Value::Null]);
        // They see one and hear the other.
        assert!(!view.notice(&chef, Attention::Question) && !view.notice(&max, Attention::Question));
        assert!(view.notice(&coach, Attention::Message));
        let shown = json!(view);
        assert_eq!((&shown["current"], &shown["glance"]), (&json!(max), &json!({"bot": chef, "lines": null})));
        let put_through = json!({"do":"putThrough", "id":"chef"});
        assert_eq!(serde_json::from_value::<Act>(put_through).unwrap(), Act::PutThrough { id: "chef".into() });
    }

    #[test]
    fn with_alerts_off_nothing_is_marked_and_what_was_is_forgotten() {
        let (_, chef, coach, mut view) = three();
        view.notice(&chef, Attention::Question);
        view.choose_alerts(Alerts::Off);
        assert!(!view.notice(&coach, Attention::Message));
        assert_eq!((marks(&view), json!(view)["alerts"].clone()), (vec![Value::Null; 3], json!("off")));
        view.choose_alerts(Alerts::Quiet);
        assert!(view.notice(&coach, Attention::Message));
    }

    #[test]
    fn the_bot_hears_what_the_others_have_only_while_alerts_are_on() {
        let (max, chef, coach, mut view) = three();
        view.notice(&max, Attention::Message);
        view.notice(&chef, Attention::Question);
        view.notice(&coach, Attention::Finished);
        let (question, finished) = ("Chef has a question for the user.", "Coach finished something the user hasn't seen.");
        assert_eq!(view.waiting(&max), [question, finished]);
        assert_eq!(view.waiting(&chef), ["Max has a new message for the user.", finished]);
        view.choose_alerts(Alerts::Quiet);
        assert!(view.waiting(&max).is_empty());
    }

    #[test]
    fn the_page_chooses_alerts_and_says_when_the_chat_is_in_front() {
        let choose = json!({"do":"chooseAlerts", "alerts":"quiet"});
        assert_eq!(serde_json::from_value::<Act>(choose).unwrap(), Act::ChooseAlerts { alerts: Alerts::Quiet });
        assert_eq!(serde_json::from_value::<Act>(json!({"do":"look", "on":true})).unwrap(), Act::Look { on: true });
        assert_eq!(json!(three().3)["alerts"], "on");
    }

    #[test]
    fn waiting_lists_bots_with_pending_prompts() {
        let (max, chef, _, mut view) = three();
        assert_eq!(json!(view)["waiting"], json!([]));
        view.secret =
            Some(SecretAsked { bot: chef.clone(), name: SecretName::parse("API_KEY").unwrap(), why: "Needed for round".into() });
        assert_eq!(json!(view)["waiting"], json!([chef]));
        view.activity.insert(max.clone(), Activity::Waiting);
        assert_eq!(json!(view)["waiting"], json!([max, chef]));
        #[cfg(feature = "direct")]
        {
            view.secret = None;
            view.activity.clear();
            view.agents.approvals.push(Approval {
                thread: "t1".into(),
                title: "Chef".into(),
                request: "r1".into(),
                tool: "Bash".into(),
                input: "echo hi".into(),
                about: None,
                note: None,
                always: None,
            });
            assert_eq!(json!(view)["waiting"], json!([chef]));
        }
    }

    #[test]
    fn environments_and_bot_home_actions_round_trip() {
        let read = |act: Value| serde_json::from_value::<Act>(act).unwrap();
        assert_eq!(read(json!({"do": "retryEnvironment", "id": "env-1"})), Act::RetryEnvironment { id: "env-1".into() });
        assert_eq!(read(json!({"do": "unlinkEnvironment", "id": "env-1"})), Act::UnlinkEnvironment { id: "env-1".into() });
        assert_eq!(
            read(json!({"do": "setBotHome", "bot": "first", "environment": "env-1"})),
            Act::SetBotHome { bot: "first".into(), environment: Some("env-1".into()) }
        );
        assert_eq!(
            read(json!({"do": "setBotHome", "bot": "first", "environment": null})),
            Act::SetBotHome { bot: "first".into(), environment: None }
        );

        let mut view = three().3;
        view.roster.current_mut().home = Some("env-1".into());
        view.environments.push(EnvironmentSummary {
            id: "env-1".into(),
            name: "Mac Studio".into(),
            url: "http://127.0.0.1:4242".into(),
            runners: vec!["claude".into()],
            online: true,
            last_seen: 100,
            latency_ms: Some(12),
            trouble: None,
        });
        let shown = json!(view);
        assert_eq!(shown["bots"][0]["home"], "env-1");
        assert_eq!(shown["environments"][0]["name"], "Mac Studio");
        assert_eq!(shown["environments"][0]["latencyMs"], 12);
        assert_eq!(shown["environments"][0].get("trouble"), Some(&Value::Null));
        view.environments[0].trouble = Some(guccibot_core::environments::Trouble::Refused);
        assert_eq!(json!(view)["environments"][0]["trouble"], "refused");
    }

    #[test]
    fn t3_code_can_be_connected_given_up_on_and_disconnected() {
        let read = |act: Value| serde_json::from_value::<Act>(act).unwrap();
        assert_eq!(read(json!({"do": "connect"})), Act::Connect);
        assert_eq!(read(json!({"do": "cancelConnect"})), Act::CancelConnect);
        assert_eq!(read(json!({"do": "disconnectT3"})), Act::DisconnectT3);
        let mut view = three().3;
        assert_eq!(json!(view).get("connectionProblem"), Some(&Value::Null));
        view.connection_problem = Some("You didn't approve GucciBot.".into());
        assert_eq!(json!(view)["connectionProblem"], "You didn't approve GucciBot.");
    }

    #[test]
    fn export_bundle_action_deserializes() {
        let read = |act: Value| serde_json::from_value::<Act>(act).unwrap();
        assert_eq!(read(json!({"do": "exportBundle", "id": "first"})), Act::ExportBundle { id: "first".into() });
    }

    #[test]
    fn remove_note_action_deserializes() {
        let read = |act: Value| serde_json::from_value::<Act>(act).unwrap();
        assert_eq!(
            read(json!({"do": "removeNote", "bot": "first", "note": "note-1"})),
            Act::RemoveNote { bot: "first".into(), note: "note-1".into() }
        );
    }
}
