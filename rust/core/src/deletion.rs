use std::collections::HashSet;

use unicode_normalization::UnicodeNormalization;

use crate::{
    manners::{CUTS, NODS, split, words},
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
            || text.contains(QUESTION_MARKS)
            || !named.iter().all(|word| names.iter().any(|name| name.contains(word)))
            || has("both") && self.bots.len() != 2
        {
            return Answer::Other;
        }
        if said.iter().any(|word| is_refusing(word)) {
            // It's part of a name, or that word wouldn't have come this far. But it may still be a no.
            if !self.is_naming(&said) {
                return Answer::Other;
            }
            if !self.is_written_out(text) {
                return Answer::Unclear;
            }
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

    /// Whether the words that could be a no are only in "delete" with all the names right after it.
    fn is_naming(&self, said: &[String]) -> bool {
        let all = words(&self.names());
        let is_delete = |at: &usize| ["delete", "remove"].contains(&said[*at].as_str()) && said[at + 1..].starts_with(&all);
        let Some(delete) = (0..said.len()).find(is_delete) else { return false };
        !said[..delete].iter().chain(&said[delete + 1 + all.len()..]).any(|word| is_refusing(word))
    }

    /// Whether it ends with the names just like the question has them. "Yes, delete Stop." does, but "Yes, delete,
    /// stop." may be someone who changed their mind. So may any name written like an ordinary word.
    fn is_written_out(&self, text: &str) -> bool {
        let tidy = |text: &str| text.replace('’', "'").nfc().collect::<String>();
        let (text, names) = (tidy(text.trim_end_matches(|c: char| c.is_whitespace() || ".!".contains(c))), tidy(&self.names()));
        let before = text.strip_suffix(&names).unwrap_or_default();
        !split(&names).iter().any(|word| is_refusing(word)) && (before.ends_with("delete ") || before.ends_with("remove "))
    }
}

fn is_refusing(word: &str) -> bool {
    [CUTS, REFUSING].iter().any(|words| words.contains(&word))
}

fn is_agreeing(word: &str) -> bool {
    [NODS, ASKING, AGREEING].iter().any(|words| words.contains(&word))
}

/// Also those of other scripts, and the ones that are pictures.
const QUESTION_MARKS: [char; 15] = ['?', '？', '؟', '\u{37e}', '¿', '⸮', '՞', '፧', '﹖', '⁇', '⁈', '⁉', '‽', '❓', '❔'];
/// Along with `CUTS`, words that could mean no, or not all of it, when they aren't a name.
const REFUSING: &[&str] = &[
    "nah", "can't", "won't", "dont", "leave", "save", "spare", "abort", "quit", "undo", "except", "only", "just", "without",
    "instead", "later", "maybe", "if", "unless", "until", "nothing", "none", "forget",
];
const ASKING: &[&str] = &["delete", "remove", "please", "definitely", "absolutely"];
const AGREEING: &[&str] = &[
    "go", "ahead", "do", "for", "it", "that", "them", "both", "all", "of", "the", "bot", "bots", "and", "now", "i'm", "correct",
    "thanks", "thank", "you",
];
