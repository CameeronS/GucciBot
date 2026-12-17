use std::path::PathBuf;

use crate::{
    Result,
    brain_model::BrainModel,
    chat_image::ChatImage,
    client::{Message, Snapshot, T3Client},
    connection::T3Connection,
    orders::{Order, ThreadRef},
    overview::{Contact, Report},
    roster::Profile,
    watcher::News,
};

/// The whole reply when the microphone picked up something that wasn't for the bot.
pub const NOT_FOR_ME: &str = "(not for me)";

/// Raise this when the instructions change, so conversations already under way hear about it.
pub const INSTRUCTIONS_VERSION: u32 = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub text: String,
    pub status: String,
    pub orders: Vec<Order>,
}

impl Outcome {
    /// The reply without its orders.
    pub fn speech(&self) -> String {
        todo!()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// T3 Code has accepted the typed message and all its images. The editor can clear the draft.
    Submitted,
    Sentence(String),
    /// It is writing down a message for a thread, so there will be nothing to say for a moment.
    PassingOn,
}

/// How the user cut in on the last reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Interruption {
    /// They hadn't finished talking, so their words now include the ones before.
    StillTalking,
    /// They talked over the reply after hearing this much of it.
    TalkedOver { heard: String },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Input {
    #[default]
    Spoken,
    Typed(Vec<ChatImage>),
}

impl Input {
    pub fn images(&self) -> &[ChatImage] {
        match self {
            Input::Spoken => &[],
            Input::Typed(images) => images,
        }
    }
}

/// One turn of the conversation, without the extra context sent to T3 Code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub is_user: bool,
    pub text: String,
    /// Something that happened, rather than part of what the bot says.
    pub is_note: bool,
    pub input: Input,
    pub image_count: usize,
}

/// Everything that goes along with the user's words.
#[derive(Debug, Clone, Default)]
pub struct Context<'a> {
    pub overview: Option<&'a Report>,
    pub talking_to: Option<&'a Contact>,
    pub name: Option<&'a str>,
    pub others: &'a [&'a Profile],
    pub undelivered: &'a [String],
    pub interruption: Option<Interruption>,
}

/// T3Bot's mind: one ordinary T3 Code thread that hears what you say and acts on it. Copies are the same mind.
///
/// Dropping the future of a reply stops listening to it. The brain then knows that reply wasn't finished.
#[derive(Clone)]
pub struct Brain {}

impl Brain {
    /// `taught` is what `taught()` was when the saved thread was last used.
    pub fn new(
        _client: T3Client, _model: BrainModel, _thread_id: Option<String>, _taught: Option<String>, _title: &str, _job: &str,
        _folder: PathBuf,
    ) -> Self {
        todo!()
    }

    /// The lesson the thread was last given.
    pub fn taught(&self) -> Option<String> {
        todo!()
    }

    /// Gives the bot another job. `is_known` when it was agreed in the conversation, so needn't be repeated there.
    pub fn change_job(&self, _job: &str, _is_known: bool) {
        todo!()
    }

    /// Makes sure the thread exists, and returns its id so the app can come back to it later.
    pub async fn prepare(&self) -> Result<String> {
        todo!()
    }

    /// The conversation so far, without the instructions the app sends by itself.
    pub async fn history(&self) -> Result<Vec<Line>> {
        todo!()
    }

    pub async fn use_model(&self, _model: BrainModel) -> Result<()> {
        todo!()
    }

    /// Switches to a direct connection, or back to the `t3` command when there is none.
    pub fn use_connection(&self, _connection: Option<T3Connection>) {
        todo!()
    }

    pub async fn forget_conversation(&self) {
        todo!()
    }

    /// T3 Code puts an agent to sleep after two quiet minutes, and waking it takes seconds. Call this
    /// when the user starts talking, so it wakes while they speak instead of while they wait.
    pub async fn wake_if_asleep(&self) {
        todo!()
    }

    /// Sends what the user said and hands back each sentence of the reply as soon as it's written.
    pub async fn ask(
        &self, _text: &str, _input: &Input, _context: Context<'_>, _on_event: impl FnMut(Event) + Send,
    ) -> Result<Outcome> {
        todo!()
    }

    /// Passes the user's words on to one of their threads.
    pub async fn tell(&self, _thread: &ThreadRef, _message: &str, _input: &Input) -> Result<()> {
        todo!()
    }

    pub async fn look(&self, _thread: &ThreadRef) -> Result<Snapshot> {
        todo!()
    }

    /// Has the brain put a thread's news into a sentence or two.
    pub async fn announce(&self, _news: &News, _on_event: impl FnMut(Event) + Send) -> Result<Outcome> {
        todo!()
    }

    /// Tells the brain which of its orders didn't work and why, so it can try again or tell the user.
    pub async fn report(&self, _undelivered: &[String], _on_event: impl FnMut(Event) + Send) -> Result<Outcome> {
        todo!()
    }

    /// Hands over a message from another of the user's bots, and returns the answer for that bot.
    pub async fn receive(&self, _message: &str, _sender: &str, _name: &str, _images: &[ChatImage]) -> Result<Outcome> {
        todo!()
    }

    /// Has the brain tell the user what another bot answered.
    pub async fn hear(&self, _answer: &str, _bot: &str, _on_event: impl FnMut(Event) + Send) -> Result<Outcome> {
        todo!()
    }
}

/// The instructions for a bot with this job.
pub fn instructions(_job: &str) -> String {
    todo!()
}

/// Stands for everything in the instructions, so a thread is told again when any of it changes.
pub fn lesson(job: &str) -> String {
    format!("{INSTRUCTIONS_VERSION} {job}")
}

/// How a message passed on to a thread looks in the conversation.
pub fn sent_line(_message: &str, _to: Option<&str>) -> String {
    todo!()
}

/// The conversation as the user sees it. `images` gives the pictures that went with a turn, if they're still here.
pub fn lines(_messages: &[Message], _images: impl Fn(&str) -> Vec<ChatImage>) -> Vec<Line> {
    todo!()
}
