//! Bots called by name with an @, such as "@Scout".

use std::cmp::Reverse;

use crate::roster::plain;

/// The bots tagged in this text, in the order they come up. `names` are all there are.
pub fn tagged<'a>(text: &str, names: &[&'a str]) -> Vec<&'a str> {
    let mut found = vec![];
    for (at, _) in text.match_indices('@') {
        // Otherwise it's an e-mail address.
        if text[..at].ends_with(|before: char| before.is_alphanumeric() || before == '_') {
            continue;
        }
        let name = longest(&text[at + 1..], names, |said, name| plain(said) == plain(name));
        if let Some(name) = name.filter(|name| !found.contains(name)) {
            found.push(name);
        }
    }
    found
}

/// What the user said, with "at Scout" written as "@Scout". The ears write a name with its capitals, which tells "at
/// Home" from "at home", so a name without any is left alone.
pub fn from_speech(text: &str, names: &[&str]) -> String {
    let names: Vec<_> = names.iter().copied().filter(|name| name.contains(char::is_uppercase)).collect();
    let (mut written, mut from) = (String::new(), 0);
    for (end, _) in text.match_indices("t ") {
        let Some(before) = text[..end].strip_suffix(['a', 'A']) else { continue };
        let after = &text[end + 2..];
        let Some(name) = longest(after, &names, |said, name| said == name) else { continue };
        let is_word = !before.ends_with(|last: char| last.is_alphanumeric() || "_'’".contains(last));
        // "Look at Scout's work" isn't meant for Scout.
        let is_owner = ["'s", "’s"].iter().any(|mark| after[name.len()..].starts_with(mark));
        if is_word && !is_owner {
            written += &text[from..before.len()];
            written.push('@');
            from = end + 2;
        }
    }
    written + &text[from..]
}

/// The longest name the text starts with, as whole words, so "Scout Two" goes before "Scout".
fn longest<'a>(text: &str, names: &[&'a str], is_same: impl Fn(&str, &str) -> bool) -> Option<&'a str> {
    let starts = |name: &&&str| {
        let end = text.char_indices().nth(name.chars().count()).map_or(text.len(), |(end, _)| end);
        is_same(&text[..end], name) && !text[end..].starts_with(char::is_alphanumeric)
    };
    names.iter().filter(starts).copied().min_by_key(|name| Reverse(name.chars().count()))
}
