use serde::{Deserialize, Serialize};

/// A thread on this computer, or on a linked machine when `environment` is set.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ThreadRef {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<String>,
}

/// Something the brain asks the app to do, written on a line of its own that is never read aloud.
/// The app sends the user's words itself, so they reach a thread as the user's and not an agent's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Order {
    /// `(tell THREAD)` or `(tell THREAD on MACHINE)`. Everything after the line is the message. The brain
    /// sometimes leaves it out, and then the app says it couldn't send it.
    Tell(ThreadRef, String),
    /// `(send NAME)`: pass something on to another of the user's bots. Everything up to the next such
    /// line is the message, which may be empty like a tell's.
    Send { to: String, message: String },
    /// `(watch THREAD)`: say so when the thread finishes or needs an answer.
    Watch(ThreadRef),
    /// `(back)`: the user is done talking to a thread.
    Back,
    /// `(name NEW NAME)`: what the bot is called from now on.
    Name(String),
    /// `(icon ADDRESS)`: the web address or file name of a picture to use as the bot's icon.
    Icon(String),
    /// `(new bot NAME: JOB)`: make another bot. The job may be left out.
    Create { name: String, job: String },
    /// `(switch NAME)`: put the user through to another of their bots.
    Switch(String),
    /// `(job JOB)`: what this bot is for from now on.
    Job(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reply {
    pub speech: String,
    pub orders: Vec<Order>,
    pub is_passing_on: bool,
}

/// Separates what to say from what to do. Safe to call again as a reply grows: a line that might
/// still become an order is held back until it's complete.
pub fn read(_text: &str, _is_final: bool) -> Reply {
    todo!()
}
