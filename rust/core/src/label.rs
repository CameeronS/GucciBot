//! The name of the bot that started a thread, in front of its title in T3 Code: "[Potato] Fix the login page".
//!
//! T3 Code only knows that an agent started it, not which one.

use std::iter;

use serde::{Deserialize, Serialize};

use crate::{orders::ThreadRef, roster::plain};

/// A thread a bot started, and what the bot was called then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Label {
    pub thread: ThreadRef,
    pub bot: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
}

/// The title with this bot's label, in place of any it had. `bots` are the names that count as labels.
pub fn put_on(title: &str, bot: &str, bots: &[&str]) -> String {
    format!("[{bot}] {}", bare(title, &[bots, &[bot]].concat())).trim_end().into()
}

/// The title without its label, unless there's nothing else to call the thread by.
pub fn take_off(title: &str, bots: &[&str]) -> String {
    Some(bare(title, bots)).filter(|rest| !rest.is_empty()).unwrap_or_else(|| title.into())
}

/// What's in the brackets in front of a title, one of which may be a label.
pub fn in_front(title: &str) -> impl Iterator<Item = &str> {
    let mut rest = title.trim();
    iter::from_fn(move || {
        let (inside, after) = rest.strip_prefix('[')?.split_once(']')?;
        rest = after.trim_start();
        Some(inside.trim())
    })
}

/// Other brackets, such as "[WIP]", are part of the title, and may also have ended up in front of the label.
fn bare(title: &str, bots: &[&str]) -> String {
    let (mut own, mut rest) = (String::new(), title.trim());
    while let Some((inside, after)) = rest.strip_prefix('[').and_then(|rest| rest.split_once(']')) {
        let after = after.trim_start();
        if !bots.iter().any(|bot| plain(bot) == plain(inside.trim())) {
            own += &rest[..rest.len() - after.len()];
        }
        rest = after;
    }
    own + rest
}
