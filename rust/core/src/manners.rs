//! The small judgments people make without thinking on a phone call.

use std::collections::HashSet;

use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

use crate::orders::has_prefix;

/// Whether they've stopped in the middle of a thought, so it's better to wait a little longer.
pub fn sounds_unfinished(text: &str) -> bool {
    let words = words(text);
    let Some(last) = words.last() else { return true };
    !matches!(text.graphemes(true).next_back(), Some("." | "?" | "!")) || TRAILING.contains(&last.as_str())
}

/// Whether it's enough to stop talking for. One or two words could be a misheard scrap of noise or
/// echo, unless they're the kind people cut in with. An "mm-hm" only means carry on.
pub fn is_cutting_in(text: &str) -> bool {
    let said = words(text);
    !said.iter().all(|word| NODS.contains(&word.as_str()))
        && (said.len() >= 3 || said.iter().any(|word| CUTS.contains(&word.as_str())))
}

pub fn is_nod(text: &str) -> bool {
    words(text).iter().all(|word| NODS.contains(&word.as_str()))
}

/// Whether the microphone only heard the bot itself. Echo removal isn't perfect, above all in the
/// first second or two, so this compares what was heard with what the bot just said.
pub fn is_echo(heard: &str, spoken: &str) -> bool {
    let heard: Vec<String> = words(heard).into_iter().map(sound).collect();
    let said: HashSet<String> = words(spoken).into_iter().map(sound).collect();
    if heard.is_empty() || said.is_empty() {
        return false;
    }
    // The last word is often cut short.
    let is_said = |word: &&String| {
        said.contains(*word) || word.graphemes(true).count() > 2 && said.iter().any(|whole| has_prefix(whole, word))
    };
    let matches = heard.iter().filter(is_said).count();
    if heard.len() < 3 { matches == heard.len() } else { matches as f64 / heard.len() as f64 >= 0.6 }
}

/// Echo comes back misspelled, so "Merritt" has to match "Marit". Short words stay as they are.
fn sound(word: String) -> String {
    let mut hard = String::new();
    for c in word.graphemes(true).filter(|c| !matches!(*c, "a" | "e" | "i" | "o" | "u" | "y" | "'")) {
        if hard.graphemes(true).next_back() != Some(c) {
            hard += c;
        }
    }
    if hard.graphemes(true).count() < 3 { word } else { hard }
}

pub(crate) fn words(text: &str) -> Vec<String> {
    // Not `str::to_lowercase`, which writes a sigma at the end of a word in its own way.
    split(&text.chars().flat_map(char::to_lowercase).collect::<String>())
}

/// The words the way they were written, but in one Unicode form, since Swift takes "é" and "e" with an accent after
/// it for the same.
pub(crate) fn split(text: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    for c in text.graphemes(true) {
        match c {
            "'" | "’" => words.last_mut().unwrap().push('\''),
            _ if c.starts_with(char::is_alphanumeric) => *words.last_mut().unwrap() += c,
            _ => words.push(String::new()),
        }
    }
    words.iter().filter(|word| !word.is_empty()).map(|word| word.nfc().collect()).collect()
}

pub(crate) const NODS: &[&str] = &[
    "yeah", "yep", "yes", "yup", "uh", "huh", "mm", "mhm", "hm", "hmm", "um", "ah", "oh", "okay", "ok", "right", "cool", "sure",
];
pub(crate) const CUTS: &[&str] = &[
    "stop", "wait", "no", "nope", "hey", "hold", "hang", "enough", "quiet", "shut", "actually", "sorry", "yo", "but", "pause",
    "what", "why", "who", "how", "where", "when", "next", "skip", "repeat", "louder", "slower", "faster", "never", "don't",
    "not", "cancel", "keep",
];
const TRAILING: &[&str] = &[
    "um", "uh", "and", "but", "or", "so", "because", "like", "the", "a", "an", "to", "of", "for", "with", "in", "on", "at",
    "from", "if", "when", "that's", "is", "my", "your", "i", "can", "could", "just", "then", "also",
];
