//! What the bots' engine has to offer, so that other devices can use it.

use std::sync::Arc;

use futures_util::{
    FutureExt,
    future::{BoxFuture, ready},
};
use guccibot_link::Packed;
use serde_json::{Value, json};

use crate::{moving::Step, say};

/// What came of something, or why it didn't work, in a sentence for the user.
pub type Outcome<T = Value> = Result<T, String>;

/// Tells what happened at a seat. It may be called from any thread, and never waits.
pub type Tell = Arc<dyn Fn(Change) + Send + Sync>;

/// Says something to the other side while the user talks with the bots. It may be called from any thread, and never waits.
pub type Say = Arc<dyn Fn(Value) + Send + Sync>;

/// Takes what the other side says, in the order it was said, and returns whether it did. It never waits. The talk is over
/// when it doesn't take something, as nothing may be missing. No more comes once this is dropped.
pub type Hears = Box<dyn Fn(Value) -> bool + Send + Sync>;

/// The bots, wherever they run.
pub trait Engine: Send + Sync + 'static {
    /// Opens the seat of a device. The same `device` gets the seat it had, with its open chat and drafts.
    fn sit(&self, device: &str, tell: Tell) -> Box<dyn Seat>;
    /// These are all the devices that joined, told at the start and whenever one more joined or was removed. What the
    /// engine kept for any other one can go. It may not wait for the host.
    fn keep_only(&self, devices: &[String]);
    /// One step of moving the bots between this home and another. Its work goes on when nobody waits for it any more.
    fn step(&self, _step: Step) -> BoxFuture<'static, Outcome> {
        ready(Err(say::NOT_KNOWN.into())).boxed()
    }
}

/// What the home keeps for one device. Dropping it means that nobody looks there any more, until the device comes back.
///
/// [`Host`](crate::Host) only passes on what's in [`TABLE`](crate::TABLE), in the order the user did it. Nothing here may
/// block: `act` is for what takes a moment, and the rest gives a future. Its work goes on when the device is gone.
pub trait Seat: Send + Sync {
    /// What the page shows, as it reads it.
    fn view(&self) -> Value;
    /// Such as `{"do": "resumeQueue", "bot": "…"}`. It fails for what isn't an act. It's begun when this returns, and done
    /// with the future, so the host knows how much a device still has waiting here.
    fn act(&self, act: Value) -> BoxFuture<'static, Outcome<()>>;
    /// Answers a command by its name, with the arguments the page gave, such as `bot_notes` with `{"bot": "…"}`.
    fn ask(&self, what: &str, with: Value) -> BoxFuture<'static, Outcome>;
    /// A picture in a message or a draft by its id (`image`), or a bot's own icon (`icon`).
    fn bytes(&self, what: &str, id: &str) -> Option<Picture>;
    /// Takes a file: a picture for the draft (`paste_image`), a skill for a bot (`import_skill`, whose `name` is in `with`)
    /// or a bot's icon (`pick_icon`).
    fn take(&self, what: &str, with: Value, file: File) -> BoxFuture<'static, Outcome>;
    /// The device has a [`Sound`] of its own, so the user can talk with the bots there. `say` is for what the bots want
    /// from it, and what it returns hears the rest. Both are only words: no sound goes over the link.
    ///
    /// Dropping what it returns ends the talk, and with it a call and whatever is being recorded or said. The device begins
    /// another one when it can, which takes the place of the last. None where the bots can't talk.
    fn speech(&self, _say: Say) -> Option<Hears> {
        None
    }
}

/// A device's microphone and speakers, with what turns sound into words and words into sound. The app gives it to
/// [`Homes`](crate::Homes).
pub trait Sound: Send + Sync + 'static {
    /// The device is in touch with the home it uses. `say` is for its seat there.
    fn begin(&self, say: Say) -> Box<dyn Talk>;
}

/// A device in touch with its seat. Dropping it ends the call and whatever is being recorded or said, at once.
pub trait Talk: Send + Sync {
    /// The seat says this.
    fn hear(&self, word: Value);
    /// The user did this, one of the acts that are [`Way::Voice`](crate::Way::Voice). It happens on the device first, so
    /// nothing has to come back from the home before the microphone opens or the bot goes quiet.
    fn act(&self, act: Value) -> Outcome<()>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// [`Seat::view`] gives something else now. It's asked for when the device can take it, so saying this often is fine.
    View,
    /// A page for the user's browser.
    Open(String),
    /// Text for the user's clipboard.
    Copy(String),
    /// Something the user did elsewhere is done, so the window comes to the front.
    Front,
    /// A bot has something new while the user is away.
    Alert,
}

impl Change {
    /// Has the device copy this, unless it's too long to get there.
    pub fn copy(text: String) -> Outcome<Self> {
        let fits = Packed::json(&json!({"copy": text})).is_ok();
        if fits { Ok(Self::Copy(text)) } else { Err(say::TOO_LONG_TO_COPY.into()) }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// Such as `image/png`.
    pub kind: String,
    pub data: Arc<[u8]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// Only a name, never a path.
    pub name: String,
    pub data: Arc<[u8]>,
}

impl File {
    /// A file from the user or another computer. What comes before its name is left out.
    pub fn new(name: &str, data: impl Into<Arc<[u8]>>) -> Self {
        let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
        let name: String = name.chars().filter(|letter| !letter.is_control()).take(200).collect();
        let is_name = !name.trim_matches(['.', ' ']).is_empty();
        Self { name: if is_name { name } else { "file".into() }, data: data.into() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_too_long_to_copy_says_so() {
        assert_eq!(Change::copy("a bundle".into()), Ok(Change::Copy("a bundle".into())));
        assert_eq!(Change::copy("\n".repeat(9_000_000)), Err(say::TOO_LONG_TO_COPY.into()));
    }

    #[test]
    fn a_file_has_no_path() {
        let name = |name: &str| File::new(name, vec![]).name;
        assert_eq!(name("SKILL.md"), "SKILL.md");
        assert_eq!(name("/etc/passwd"), "passwd");
        assert_eq!(name("..\\..\\x.png"), "x.png");
        assert_eq!([name(".."), name(""), name("a/")], ["file"; 3]);
    }
}
