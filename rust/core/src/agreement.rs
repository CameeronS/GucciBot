//! Whether the user agrees to something the app asked them about, which no bot can do for them.

use std::collections::HashSet;

use crate::manners::{NODS, words};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Yes,
    Unclear,
    Other,
}

/// The words that agree to one kind of question, on top of those that agree to any.
pub(crate) struct Agreement {
    /// What the app asked to do, such as "delete". With one of these, a "yeah" is sure enough.
    pub doing: &'static [&'static str],
    /// What it would do that to.
    pub about: &'static [&'static str],
}

impl Agreement {
    /// The words that don't just agree.
    pub fn telling(&self, text: &str) -> HashSet<String> {
        let is_agreeing = |word: &str| [NODS, POLITE, AGREEING, self.doing, self.about].iter().any(|all| all.contains(&word));
        words(text).into_iter().filter(|word| !is_agreeing(word)).collect()
    }

    /// What the user's next words mean. Only words known to agree make a yes, or ones that `is_expected`.
    pub fn answer(&self, text: &str, is_expected: impl Fn(&str) -> bool) -> Answer {
        let said = words(text);
        if said.is_empty() || text.contains(QUESTION_MARKS) || !self.telling(text).iter().all(|word| is_expected(word)) {
            return Answer::Other;
        }
        let has = |word: &str| said.iter().any(|said| said == word);
        let is_sure = ["yeah", "yep", "yup", "sure", "okay", "ok"].into_iter().any(has)
            && [POLITE, self.doing].concat().into_iter().any(has);
        let is_go_ahead =
            [&["go", "ahead"][..], &["go", "for", "it"], &["do", "it"]].iter().any(|all| all.iter().copied().all(has));
        // Noise often comes through as "yeah", so that alone isn't enough.
        if has("yes") || is_go_ahead || is_sure { Answer::Yes } else { Answer::Unclear }
    }
}

/// Also those of other scripts, and the ones that are pictures.
const QUESTION_MARKS: [char; 15] = ['?', '？', '؟', '\u{37e}', '¿', '⸮', '՞', '፧', '﹖', '⁇', '⁈', '⁉', '‽', '❓', '❔'];
const POLITE: &[&str] = &["please", "definitely", "absolutely"];
const AGREEING: &[&str] =
    &["go", "ahead", "do", "for", "it", "that", "of", "the", "and", "now", "i'm", "correct", "thanks", "thank", "you"];
