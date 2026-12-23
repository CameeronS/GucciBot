//! What a device hears and says, by the word. It opens the microphone, notices when someone talks, makes out what they
//! say, and says sentences aloud. It knows no bots: what the words mean, when to answer and what to say is up to the
//! device's seat, in `bot`. Only the [`Order`]s and [`Report`]s here go between the two.

mod call;
mod far;
mod joined;
mod microphone;
pub mod mouth;
mod near;

use futures_util::future::LocalBoxFuture;
use guccibot_core::speed::Speed;
use serde::{Deserialize, Serialize};

pub use self::{far::Far, joined::JoinedSound, near::Near};
use crate::view::{AskId, Pause};

/// How many quiet seconds end a call.
pub const QUIET_CALL: u32 = 300;

/// One use of the microphone, by its number. Words belong to the one they came from.
pub type Take = u64;

/// What the microphone is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Use {
    /// Holding the hotkey, or two taps on it.
    Talk,
    Dictation,
    Call,
}

/// What the seat wants from the sound.
#[derive(Debug, Clone, PartialEq)]
pub enum Order {
    /// Loads what's needed for speaking and listening. That's quick when it's there already.
    GetReady,
    /// Whether to keep the microphone open between recordings, so that the next one has the first word.
    StandBy(bool),
    /// Opens the microphone.
    Listen {
        take: Take,
        to: Use,
    },
    /// The key was let go, or the dictation is done. After two taps the recording goes on until the next one.
    LetGo(Take),
    /// The key was pressed again before the recording was over.
    GoOn(Take),
    /// Closes the microphone, if that's still for this take. Nobody wants its words any more.
    StopListening(Take),
    Say(Sentence),
    /// Goes quiet at once, and forgets what it still had to say.
    StopTalking,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sentence {
    pub words: String,
    pub voice: String,
    pub speed: Speed,
    pub manner: Manner,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Manner {
    /// With ElevenLabs, if that's set up.
    Usual,
    /// Never leaves the device, and the microphone doesn't hear it either.
    Private,
    /// The voice says its name instead of any words.
    Name,
    /// The same with ElevenLabs, if that's set up.
    Sample,
}

/// What the sound tells the seat.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Report {
    /// What it's getting ready, for the user to read.
    GettingReady(String),
    /// Whether it can speak, or why not.
    Voice(#[serde(with = "why_not")] Result<(), String>),
    /// Whether it may use the microphone.
    Microphone(bool),
    /// Whether it can make out words, or why not.
    Ears(#[serde(with = "why_not")] Result<(), String>),
    /// It has all that it can get, and this is why the rest is missing.
    Ready(Vec<String>),
    /// How loud the microphone is, from 0 to 1, about ten times a second while it's open. None once it's closed.
    #[serde(skip)]
    Level(Option<f32>),
    /// The microphone is open for a call.
    Listening(Take),
    /// It was a tap on the key, and nothing to listen to.
    Dropped(Take),
    /// It was the second tap, so the recording goes on without the key.
    Locked(Take),
    /// They're done, and the words come next.
    MakingOut(Take),
    /// They weren't done after all.
    GoesOn(Take),
    /// The words of a dictation so far.
    SoFar(Take, String),
    /// All the words of a recording, or the ones of a turn in a call. There may be none.
    Words(Take, String),
    /// The recording or call ended because this went wrong.
    Failed(Take, String),
    /// A turn in a call that wouldn't stop the bot, such as “yes”. It counts if the bot was done, which only the seat knows
    /// when it's on another computer.
    Aside(Take, String),
    /// Someone talks in the call and means it. If the bot was talking, it has stopped or is about to.
    SpokeUp(Take),
    /// That was nobody after all.
    Nobody(Take),
    /// Nobody said anything in the call for a long time.
    Quiet(Take),
    /// It broke down in a way nobody thought of.
    #[serde(skip)]
    Broke,
}

/// What the sound has to know about the conversation while a call goes on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Moment {
    pub stage: Stage,
    /// Whether the bot waits for a yes.
    pub is_asked: bool,
    /// What the user's words can answer, as the device's screen shows it.
    pub asked: Option<AskId>,
    /// Whether the seat knows that someone is talking.
    #[serde(skip)]
    pub is_hearing: bool,
    /// Whether the seat is on another computer, so that it can be further along by now.
    #[serde(skip)]
    pub is_late: bool,
    /// How long a silence means that they're done.
    pub pause: Pause,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    /// It's the user's turn.
    Listening,
    Thinking,
    Speaking,
    /// Nobody would hear the words now, such as while a chat opens.
    Away,
    #[default]
    Other,
}

/// A device's sound, for its seat. Dropping it ends all it does.
pub trait Speech {
    /// It may report right away, so don't borrow anything from the seat meanwhile.
    fn order(&self, order: Order);
    /// Whether the user hears something now, or is about to.
    fn is_talking(&self) -> bool;
    /// What's said from now on is another reply.
    fn start_reply(&self);
    /// The sentences of this reply that were heard, including the one being said now.
    fn heard_of_reply(&self) -> String;
    /// Waits until everything it had to say was heard.
    fn finish(&self) -> LocalBoxFuture<'static, ()>;
    /// Whether [`Manner::Sample`] has another voice than the bot's own.
    fn has_sample(&self) -> bool;
    /// How the conversation is now, for a device that can't look by itself.
    fn know(&self, _now: Moment) {}
    /// Whether the device is somewhere else, with keys of its own.
    fn is_far(&self) -> bool {
        false
    }
}

/// Whoever decides what the words mean.
pub trait Above {
    fn moment(&self) -> Moment;
    fn hear(&self, report: Report);
}

/// Of a device that's gone.
pub struct Silent;

impl Speech for Silent {
    fn order(&self, _: Order) {}

    fn is_talking(&self) -> bool {
        false
    }

    fn start_reply(&self) {}

    fn heard_of_reply(&self) -> String {
        String::new()
    }

    fn finish(&self) -> LocalBoxFuture<'static, ()> {
        Box::pin(async {})
    }

    fn has_sample(&self) -> bool {
        false
    }
}

/// What the home says to a device that joined it. There's no order to listen: only the user opens a microphone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ToDevice {
    GetReady,
    /// The home doesn't want this take, or no longer.
    StopListening(Take),
    Say {
        #[serde(flatten)]
        sentence: Sentence,
        /// How many messages of the device the home had heard by then. Something the user talked over meanwhile is stale.
        after: u64,
    },
    StopTalking,
    Now(Moment),
}

/// What a device that joined tells the home. The user did these on the device, and they have happened there already.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FromDevice {
    /// The microphone is open for this. The device picks the number.
    Began {
        take: Take,
        to: Use,
        /// What its screen asked the user then. The home may be further along by now.
        asked: Option<AskId>,
    },
    /// The call goes on under this number, without the microphone or with it again.
    Muted(Take),
    Unmuted(Take),
    HungUp,
    /// They pressed the key in a call, only to have the bot stop talking.
    CutIn,
    Spoken(Spoken),
    #[serde(untagged)]
    Report(Report),
}

/// How far a device is with the sentences it got since its talk with the home began.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Spoken {
    /// How many it got.
    pub got: usize,
    /// The ones before this have all their sound, or won't get any.
    pub made: usize,
    /// How many were heard, including the one being said now.
    pub heard: usize,
    pub is_talking: bool,
}

/// Why something doesn't work, or null when it does.
mod why_not {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(result: &Result<(), String>, to: S) -> Result<S::Ok, S::Error> {
        result.as_ref().err().serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Result<(), String>, D::Error> {
        Ok(Option::deserialize(from)?.map_or(Ok(()), Err))
    }
}
