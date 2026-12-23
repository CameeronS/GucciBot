//! What the bots' engine has to offer, so that other devices can use it.

use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde_json::Value;

/// What came of something, or why it didn't work, in a sentence for the user.
pub type Outcome<T = Value> = Result<T, String>;

/// Tells what happened at a seat. It may be called from any thread, and never waits.
pub type Tell = Arc<dyn Fn(Change) + Send + Sync>;

/// The bots, wherever they run.
pub trait Engine: Send + Sync + 'static {
    /// Opens the seat of a device. The same `device` gets the seat it had, with its open chat and drafts.
    fn sit(&self, device: &str, tell: Tell) -> Box<dyn Seat>;
    /// These are all the devices that joined, told at the start and whenever one more joined or was removed. What the
    /// engine kept for any other one can go. It may not wait for the host.
    fn keep_only(&self, devices: &[String]);
}

/// What the home keeps for one device. Dropping it means that nobody looks there any more, until the device comes back.
///
/// [`Host`](crate::Host) only passes on what's in [`TABLE`](crate::TABLE), in the order the user did it. Nothing here may
/// block: `act` is for what takes a moment, and the rest gives a future. Its work goes on when the device is gone.
pub trait Seat: Send + Sync {
    /// What the page shows, as it reads it.
    fn view(&self) -> Value;
    /// Such as `{"do": "submit", "bot": "…"}`. It fails for what isn't an act.
    fn act(&self, act: Value) -> Outcome<()>;
    /// Answers a command by its name, with the arguments the page gave, such as `bot_notes` with `{"bot": "…"}`.
    fn ask(&self, what: &str, with: Value) -> BoxFuture<'static, Outcome>;
    /// A picture in a message or a draft by its id (`image`), or a bot's own icon (`icon`).
    fn bytes(&self, what: &str, id: &str) -> Option<Picture>;
    /// Takes a file: a picture for the draft (`paste_image`), a skill for a bot (`import_skill`, whose `name` is in `with`)
    /// or a bot's icon (`pick_icon`).
    fn take(&self, what: &str, with: Value, file: File) -> BoxFuture<'static, Outcome>;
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
    fn a_file_has_no_path() {
        let name = |name: &str| File::new(name, vec![]).name;
        assert_eq!(name("SKILL.md"), "SKILL.md");
        assert_eq!(name("/etc/passwd"), "passwd");
        assert_eq!(name("..\\..\\x.png"), "x.png");
        assert_eq!([name(".."), name(""), name("a/")], ["file"; 3]);
    }
}
