//! What two homes are asked to do so that the bots move from one to the other. `homes/moving.rs` asks for it, and the engine
//! does it. The bots and chats are only text on the way.
//!
//! Each step can be asked for twice, as an answer can be lost. The second time does nothing new and says the same. A step
//! that fails changed nothing.

use serde::{Deserialize, Serialize};

/// `id` is always the move's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum Step {
    /// Says what would go and what wouldn't, as a [`Look`].
    Look,
    /// The old home: holds the bots still and has everything ready to read. Answers a [`Packed`]. `partly` says that the
    /// user knows that some of the chats can't be read to the end.
    Pack { id: String, partly: bool },
    /// The old home: the text that begins at this byte, as much as fits.
    Read { id: String, at: usize },
    /// The new home: keeps this text, without looking at it.
    Write { id: String, at: usize, text: String },
    /// The new home: checks that all of it is there and usable, and that it stays there whatever happens.
    Save { id: String, packed: Packed },
    /// The old home: its bots live in the home called `to` from now on. Before this nothing has changed there.
    Leave { id: String, to: String },
    /// Whether the old home did that.
    HasLeft { id: String },
    /// The new home: has the bots live here. Answers an [`Opened`].
    Open { id: String },
    /// Either home: it's over, so what was only kept for the move can go. Without `moved`, the bots live in the old home
    /// again if they had left.
    End { id: String, moved: bool },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Look {
    /// The names of the bots that would go.
    pub bots: Vec<String>,
    /// The ones that only are a copy of one on another computer.
    pub staying: Vec<String>,
    /// Why they can't go now.
    pub busy: Option<String>,
    /// The names of the secrets they use.
    pub secrets: Vec<String>,
    /// What they use that has to be signed in to.
    pub services: Vec<String>,
    /// What's signed in to in this home.
    pub ready: Vec<String>,
    /// The bots with a chat in T3 Code that can't be read to the end now.
    pub partly: Vec<String>,
    /// Whether any of them has rounds.
    pub has_rounds: bool,
    /// How far this computer's clock is from UTC, in minutes. Rounds go by it.
    pub clock: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Packed {
    /// In bytes.
    pub size: usize,
    pub hash: String,
}

/// What came of [`Step::Open`]. While it fails instead, it can be asked for again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "camelCase")]
pub enum Opened {
    /// `missing` are the folders that the bots use and this computer doesn't have.
    Here { missing: Vec<String> },
    /// They aren't here and won't be, for this reason.
    Not { why: String },
}
