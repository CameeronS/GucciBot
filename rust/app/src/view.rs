//! What the screens show and what the user can do on them. The screens only draw a `View` and send `Act`s
//! back, so everything the app knows lives in Rust.

use serde::{Deserialize, Serialize, Serializer, ser::SerializeStruct};
#[cfg(feature = "direct")]
use t3bot_core::direct::Permission;
use t3bot_core::{
    orders::ThreadRef,
    overview::Contact,
    roster::{Appearance, Profile, Roster},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "is", content = "what", rename_all = "camelCase")]
pub enum Phase {
    Loading(String),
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

/// A picture the page gets from `t3bot://image/ID`, so it isn't sent along with every change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Picture {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    /// Stays the same while the line grows.
    pub id: u64,
    pub is_user: bool,
    /// Something that happened, rather than part of what the bot says.
    pub is_note: bool,
    pub text: String,
    pub images: Vec<Picture>,
    /// Can be more than `images`, for messages from before the app started.
    pub image_count: usize,
}

/// A bot's unsent message. It survives switching bots and failed sends.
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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub provider: String,
}

/// Running agents without T3 Code.
#[cfg(feature = "direct")]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Agents {
    /// Whether the user chose that over T3 Code.
    pub is_direct: bool,
    /// Such as "Claude Code 2.1.352". Nothing while looking, or when there's a problem.
    pub found: Option<String>,
    /// Why agents can't run directly, in words the user can act on.
    pub problem: Option<String>,
    /// What new threads may do without asking.
    pub permission: Permission,
    /// The folders new threads may work in.
    pub projects: Vec<String>,
    /// What threads wait for the user to allow, the oldest first.
    pub approvals: Vec<Approval>,
}

#[cfg(feature = "direct")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Approval {
    pub thread: String,
    /// The thread's name, or the bot's.
    pub title: String,
    pub request: String,
    /// The agent's name for it, such as "Bash".
    pub tool: String,
    /// The whole command, file or other input.
    pub input: String,
    pub about: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub phase: Phase,
    /// The current bot's conversation.
    pub lines: Vec<Line>,
    pub problem: Option<String>,
    pub roster: Roster,
    /// The bots with an icon of their own, each with a number that changes along with the picture. The page
    /// gets it from `t3bot://icon/ID?NUMBER`.
    pub icons: Vec<(String, u64)>,
    pub draft: Draft,
    /// The thread the user's words go to, or none when they're talking to the bot itself.
    pub contact: Option<Contact>,
    pub contacts: Vec<Contact>,
    /// The ones to choose from. Older models are left out, unless one is in use.
    pub models: Vec<Model>,
    pub model: String,
    pub voices: Vec<String>,
    /// The hold-to-talk keys the way this computer writes them, such as ⌃ ⌥ Space or Ctrl Alt Space.
    pub shortcut: Vec<String>,
    pub has_microphone: bool,
    /// Whether the system tells T3Bot about the hold-to-talk keys.
    pub has_hotkey: bool,
    pub is_hands_free: bool,
    pub is_muted: bool,
    pub is_hearing_speech: bool,
    /// Whether T3 Code has approved a direct connection, which makes everything quicker.
    pub is_connected: bool,
    pub is_connecting: bool,
    pub pause: Pause,
    pub speaks_up: bool,
    pub shows_in_tray: bool,
    pub theme: Theme,
    #[cfg(feature = "direct")]
    pub agents: Agents,
}

impl View {
    pub fn new(roster: Roster) -> Self {
        Self {
            phase: Phase::Loading("Starting up…".into()),
            lines: vec![],
            problem: None,
            roster,
            icons: vec![],
            draft: Draft::default(),
            contact: None,
            contacts: vec![],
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
            is_connected: false,
            is_connecting: false,
            pause: Pause::default(),
            speaks_up: true,
            shows_in_tray: true,
            theme: Theme::default(),
            #[cfg(feature = "direct")]
            agents: Agents::default(),
        }
    }

    pub fn is_usable(&self) -> bool {
        !matches!(self.phase, Phase::Loading(_) | Phase::Broken(_))
    }

    pub fn is_dictating(&self) -> bool {
        matches!(self.phase, Phase::Dictating | Phase::Transcribing)
    }

    pub fn can_dictate(&self) -> bool {
        self.phase == Phase::Ready && self.has_microphone && !self.is_hands_free && !self.draft.is_sending
    }

    pub fn can_submit(&self) -> bool {
        self.phase == Phase::Ready || self.phase == Phase::Listening && self.is_hands_free && !self.is_hearing_speech
    }

    pub fn status(&self) -> String {
        match &self.phase {
            Phase::Loading(what) | Phase::Broken(what) => return what.clone(),
            Phase::Ready if self.has_microphone && self.has_hotkey => {
                return format!("Hold {} to talk", crate::bot::joined(&self.shortcut));
            }
            Phase::Ready => "Ready to chat",
            Phase::Dictating => "Dictating…",
            Phase::Transcribing => "Transcribing…",
            Phase::Listening if self.is_muted => "Microphone muted",
            Phase::Listening if self.is_hearing_speech => "Hearing you…",
            Phase::Listening => "Listening…",
            Phase::Thinking if self.draft.is_sending => "Sending…",
            Phase::Thinking => "Thinking…",
            Phase::Speaking => "Speaking…",
        }
        .into()
    }

    pub fn mood(&self) -> Mood {
        match self.phase {
            Phase::Loading(_) | Phase::Broken(_) => Mood::Asleep,
            Phase::Ready => Mood::Awake,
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
#[derive(Serialize)]
struct Bot<'a> {
    id: &'a str,
    name: &'a str,
    job: &'a str,
    voice: &'a str,
    #[serde(flatten)]
    appearance: Appearance,
    icon: Option<u64>,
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

impl Serialize for View {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        let bot = |bot: &'_ Profile| self.icons.iter().find(|(id, _)| *id == bot.id).map(|(_, version)| *version);
        let bots: Vec<_> = self
            .roster
            .bots()
            .iter()
            .map(|it| Bot {
                id: &it.id,
                name: &it.name,
                job: &it.job,
                voice: &it.voice,
                appearance: it.appearance(),
                icon: bot(it),
            })
            .collect();
        let mut view = to.serialize_struct("View", if cfg!(feature = "direct") { 30 } else { 29 })?;
        view.serialize_field("phase", &self.phase)?;
        view.serialize_field("status", &self.status())?;
        view.serialize_field("mood", &self.mood())?;
        view.serialize_field("isUsable", &self.is_usable())?;
        view.serialize_field("isDictating", &self.is_dictating())?;
        view.serialize_field("canDictate", &self.can_dictate())?;
        view.serialize_field("canSubmit", &self.can_submit())?;
        view.serialize_field("lines", &self.lines)?;
        view.serialize_field("problem", &self.problem)?;
        view.serialize_field("bots", &bots)?;
        view.serialize_field("current", &self.roster.current().id)?;
        view.serialize_field("draft", &self.draft)?;
        view.serialize_field("contact", &self.contact.as_ref().map(Person::from))?;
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
        view.serialize_field("isConnected", &self.is_connected)?;
        view.serialize_field("isConnecting", &self.is_connecting)?;
        view.serialize_field("pause", &self.pause)?;
        view.serialize_field("speaksUp", &self.speaks_up)?;
        view.serialize_field("showsInTray", &self.shows_in_tray)?;
        view.serialize_field("theme", &self.theme)?;
        #[cfg(feature = "direct")]
        view.serialize_field("agents", &self.agents)?;
        view.end()
    }
}

/// Something the user did. The page sends it as `{"do": "switchTo", "id": "…"}`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum Act {
    /// The user typed. Nothing comes back for this, so a slow answer can't undo their next key.
    Type {
        /// The bot they were writing to, which may no longer be the current one.
        bot: String,
        text: String,
    },
    Submit,
    RemoveImage {
        id: String,
    },
    DismissDraftProblem,
    /// Stops the reply.
    Stop,
    /// Starts a recording, as holding the hotkey does.
    Talk,
    SendRecording,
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
    SwitchTo {
        id: String,
    },
    /// Makes a bot and puts the user through to it. An empty voice means any.
    Make {
        name: String,
        job: String,
        voice: String,
        appearance: Option<Appearance>,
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
    ChangeJob {
        id: String,
        job: String,
    },
    UseOriginalIcon,
    ChooseModel {
        id: String,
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
    ChooseTheme {
        theme: Theme,
    },
    SpeakUp {
        on: bool,
    },
    ShowInTray {
        on: bool,
    },
    Connect,
    /// Runs agents on this computer rather than in T3 Code, or the other way round.
    #[cfg(feature = "direct")]
    RunDirectly {
        on: bool,
    },
    /// Looks again whether agents can run directly.
    #[cfg(feature = "direct")]
    CheckAgents,
    #[cfg(feature = "direct")]
    ChoosePermission {
        permission: Permission,
    },
    #[cfg(feature = "direct")]
    AddProject {
        folder: String,
    },
    #[cfg(feature = "direct")]
    RemoveProject {
        folder: String,
    },
    /// Allows what a thread asks for this once, or declines it.
    #[cfg(feature = "direct")]
    Decide {
        thread: String,
        request: String,
        allows: bool,
    },
    NewConversation,
    DismissProblem,
    /// Starts over after the app couldn't start.
    TryAgain,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn faces_in_settings_actions_and_views() {
        let saved = json!({"id":"first", "name":"Max", "job":"", "voice":"Alfie", "color":4});
        let mut bot: Profile = serde_json::from_value(saved.clone()).unwrap();
        assert_eq!(json!(bot), saved);
        assert_eq!(bot.appearance(), Appearance { shape: 4, color: 4 });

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
    fn the_page_chooses_a_theme_and_starts_with_the_systems() {
        let choose = json!({"do":"chooseTheme", "theme":"light"});
        assert_eq!(serde_json::from_value::<Act>(choose).unwrap(), Act::ChooseTheme { theme: Theme::Light });
        let view = json!(View::new(Roster::new(Profile::new("Max", "Alfie"))));
        assert_eq!(view["theme"], "system");
    }
}
