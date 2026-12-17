use std::collections::HashSet;

use unicode_segmentation::UnicodeSegmentation;

use crate::{
    manners::{NODS, words},
    roster::Profile,
};

/// Bots the user wants deleted. The app asks them itself, and only their own yes to that question counts,
/// so neither a bot nor a message between bots can delete anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deletion {
    /// The bot that was asked to do it.
    pub speaker: String,
    pub bots: Vec<Profile>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Yes,
    Unclear,
    Other,
}

impl Deletion {
    pub fn names(&self) -> String {
        let names: Vec<&str> = self.bots.iter().map(|bot| bot.name.as_str()).collect();
        match names.as_slice() {
            [most @ .., last] if most.len() > 1 => format!("{}, and {last}", most.join(", ")),
            few => few.join(" and "),
        }
    }

    /// The question comes last, so a quick yes doesn't come while the bot is still talking.
    pub fn question(&self) -> [String; 2] {
        ["That can't be undone.".into(), format!("Should I delete {}?", self.names())]
    }

    /// What the user's next words mean. Only words known to agree make a yes, so "yes, but keep Max" doesn't.
    pub fn answer(&self, text: &str) -> Answer {
        let telling = |text: &str| -> HashSet<String> { words(text).into_iter().filter(|word| !is_agreeing(word)).collect() };
        let names: Vec<_> = self.bots.iter().map(|bot| telling(&bot.name)).collect();
        let (said, named) = (words(text), telling(text));
        let has = |word: &str| said.iter().any(|said| said == word);
        if said.is_empty()
            || text.graphemes(true).any(|c| c == "?")
            || !named.iter().all(|word| names.iter().any(|name| name.contains(word)))
            || has("both") && self.bots.len() != 2
        {
            return Answer::Other;
        }
        if !named.is_empty() && self.bots.len() > 1 {
            // "Yes, delete Max" says nothing about the others, and may not mean Max's namesake Chef Max.
            let are_all_named = names.iter().all(|name| !name.is_empty() && name.is_subset(&named));
            let are_alike = names
                .iter()
                .enumerate()
                .any(|(i, one)| names.iter().enumerate().any(|(j, other)| i != j && one.is_subset(other)));
            if !are_all_named || are_alike {
                return Answer::Other;
            }
        }
        let is_sure = ["yeah", "yep", "yup", "sure", "okay", "ok"].into_iter().any(has) && ASKING.iter().copied().any(has);
        let is_go_ahead =
            [&["go", "ahead"][..], &["go", "for", "it"], &["do", "it"]].iter().any(|all| all.iter().copied().all(has));
        // Noise often comes through as "yeah", so that alone isn't enough.
        if has("yes") || is_go_ahead || is_sure { Answer::Yes } else { Answer::Unclear }
    }
}

fn is_agreeing(word: &str) -> bool {
    [NODS, ASKING, AGREEING].iter().any(|words| words.contains(&word))
}

const ASKING: &[&str] = &["delete", "remove", "please", "definitely", "absolutely"];
const AGREEING: &[&str] = &[
    "go", "ahead", "do", "for", "it", "that", "them", "both", "all", "of", "the", "bot", "bots", "and", "now", "i'm", "correct",
    "thanks", "thank", "you",
];
