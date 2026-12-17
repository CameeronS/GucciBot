//! Turns an agent's Markdown reply into sentences that sound right read aloud.

use std::sync::LazyLock;

use regex::Regex;
use unicode_properties::{EmojiStatus, UnicodeEmoji};
use unicode_segmentation::UnicodeSegmentation;

pub const CODE_NOTICE: &str = "I left some code in the thread.";

/// What to find and what to put there, in order.
static MARKDOWN: LazyLock<[(Regex, &str); 5]> = LazyLock::new(|| {
    [
        (r"!\[[^\]]*\]\([^)]*\)", ""),
        (r"\[([^\]]+)\]\([^)]*\)", "$1"),
        (r"<?[a-z][a-z0-9+.-]*://[^\s>)]+>?", "a link"),
        // Swift's `(?m)^\s*(marker)\s+`, whose `^` follows any kind of line break. The inner group is for a
        // marker alone on its line: the match that ends there would otherwise use up the break the next one needs.
        (
            r"(\A|[\n-\r\x{85}\x{2028}\x{2029}])\s*(?:(?:#{1,6}|[-*+>]|\d+[.)])\s*[\n-\r\x{85}\x{2028}\x{2029}])*(?:#{1,6}|[-*+>]|\d+[.)])\s+",
            "$1",
        ),
        (r"[`*]+|~~|__", ""),
    ]
    .map(|(pattern, with)| (Regex::new(pattern).unwrap(), with))
});
static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());

/// Markdown, links and code removed from one sentence. Empty when nothing is worth saying.
pub fn clean(text: &str) -> String {
    let mut s = text.to_string();
    for (pattern, with) in MARKDOWN.iter() {
        s = pattern.replace_all(&s, *with).into_owned();
    }
    s.retain(|c| !is_emoji(c) && c != '\u{FE0F}');
    let s = SPACES.replace_all(&s, " ");
    let s = trim(&s);
    if s.graphemes(true).any(|c| c.starts_with(char::is_alphanumeric)) { s.into() } else { String::new() }
}

/// Whether it's shown as an emoji without being asked to.
fn is_emoji(c: char) -> bool {
    use EmojiStatus::*;
    matches!(
        c.emoji_status(),
        EmojiPresentation
            | EmojiPresentationAndModifierBase
            | EmojiPresentationAndEmojiComponent
            | EmojiPresentationAndModifierAndEmojiComponent
    )
}

/// Swift's `.whitespacesAndNewlines`, which has the zero-width space too.
pub(crate) fn trim(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || c == '\u{200B}')
}

/// A whole reply the way it was read aloud.
pub fn spoken(reply: &str) -> String {
    SentenceFeed::default().feed(reply, true).join(" ")
}

/// Replaces code blocks with a short notice. A block still being written hides the rest, so
/// the result only ever grows as the reply does.
fn without_code(text: &str) -> String {
    let (mut parts, mut start) = (vec![], 0);
    let (mut ticks, mut fence) = (0, 0);
    for (at, c) in text.grapheme_indices(true) {
        // Swift takes the Greek varia for the same character as the backtick.
        if c != "`" && c != "\u{1FEF}" {
            ticks = 0;
            continue;
        }
        if ticks == 0 {
            fence = at;
        }
        ticks += 1;
        if ticks == 3 {
            parts.push(&text[start..fence]);
            (start, ticks) = (at + c.len(), 0);
        }
    }
    parts.push(&text[start..]);

    let mut out = String::with_capacity(text.len());
    for (i, part) in parts.iter().enumerate() {
        if i % 2 == 0 {
            out += part;
        } else if i < parts.len() - 1 {
            out += &format!("\n{CODE_NOTICE}\n");
        }
    }
    out
}

/// Takes the whole reply so far, each time it grows, and gives back only the new full sentences.
#[derive(Debug, Default)]
pub struct SentenceFeed {
    /// In grapheme clusters.
    consumed: usize,
}

impl SentenceFeed {
    pub fn feed(&mut self, full_text: &str, is_final: bool) -> Vec<String> {
        let text = without_code(full_text);
        let chars: Vec<&str> = text.graphemes(true).collect();
        if self.consumed >= chars.len() {
            return vec![];
        }
        let mut out = vec![];
        let mut start = self.consumed;
        let mut i = start;
        while i < chars.len() {
            let mut end = None;
            if chars[i].starts_with(is_newline) {
                end = Some(i + 1);
            } else if matches!(chars[i], "." | "!" | "?") {
                let mut j = i + 1;
                while j < chars.len() && matches!(chars[j], "\"" | "'" | ")" | "*" | "_" | "”" | "’") {
                    j += 1;
                }
                // Wait for the space: "3." may still become "3.5".
                if j < chars.len() && is_space(chars[j]) && !is_false_stop(&chars[start..=i]) {
                    end = Some(j);
                }
            }
            if let Some(end) = end {
                out.push(chars[start..end].concat());
                start = end;
                i = end;
            } else {
                i += 1;
            }
        }
        if is_final && start < chars.len() {
            out.push(chars[start..].concat());
            start = chars.len();
        }
        self.consumed = start;
        out.iter().map(|sentence| clean(sentence)).filter(|sentence| !sentence.is_empty()).collect()
    }
}

/// Whether the stop this ends in belongs to an abbreviation or a list number.
fn is_false_stop(sentence: &[&str]) -> bool {
    let last = &sentence[sentence.iter().rposition(|c| is_space(c)).map_or(0, |space| space + 1)..];
    matches!(last.concat().to_lowercase().as_str(), "e.g." | "i.e." | "vs." | "etc." | "mr." | "ms." | "dr." | "no.")
        || sentence.len() <= 5 && last[..last.len() - 1].iter().all(|c| c.starts_with(is_number))
}

/// Characters that Swift counts as numbers and Rust only as letters.
const NUMERALS: &str = "㐅㒃㠪㭍一七万三两九二五亖京亿什仟仨伍佰俩倆億兆兩八六十千卄卅卌叁参參叄四壱壹幺廾廿弌弍弎弐拐拾捌柒洞漆玖百皕秭肆萬\
    貮貳贰鈎钩阡陆陌陸零\u{F96B}\u{F973}\u{F978}\u{F9B2}\u{F9D1}\u{F9D3}\u{F9FD}\u{12038}\u{12039}\u{12079}\u{12226}\u{1222B}\
    \u{1230B}\u{1230D}\u{12399}\u{20001}\u{20064}\u{200E2}\u{20121}\u{2092A}\u{20983}\u{2098C}\u{2099C}\u{20AEA}\u{20AFD}\
    \u{20B19}\u{22390}\u{22998}\u{23B1B}\u{2626D}\u{2F890}";

fn is_number(c: char) -> bool {
    c.is_numeric() || NUMERALS.contains(c)
}

fn is_space(grapheme: &str) -> bool {
    grapheme.starts_with(char::is_whitespace)
}

pub(crate) fn is_newline(c: char) -> bool {
    matches!(c, '\n'..='\r' | '\u{85}' | '\u{2028}' | '\u{2029}')
}
