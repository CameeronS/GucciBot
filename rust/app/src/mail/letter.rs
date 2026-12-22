use serde::Serialize;
use unicode_properties::{GeneralCategory, UnicodeEmoji, UnicodeGeneralCategory};

use super::hush;

pub(super) const NOT_IN_NAMES: [char; 5] = ['<', '>', ',', ';', '"'];

/// What a list of mail shows of a letter.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Heading {
    pub id: String,
    /// As the letter has it, such as `Ann <ann@example.com>`. The sender picks the name, and it may look
    /// like an address too. The real one comes last.
    pub from: String,
    pub subject: String,
    /// When it arrived, in milliseconds since 1970.
    pub at: i64,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Letter {
    pub heading: Heading,
    pub thread: String,
    pub to: String,
    /// Where the sender wants answers, which is `from` unless the letter says otherwise.
    pub reply_to: String,
    pub message_id: String,
    pub references: String,
    /// What it says. Pictures, attachments and anything that has to be fetched are left out.
    pub text: String,
}

hush!(Heading, Letter);

/// Only what a reader can see. Invisible and direction-changing characters can make a text say something
/// else than it seems to. Of those, only the ones that join emoji stay, where they do.
pub(super) fn visible(text: &str) -> String {
    let is_emoji = |c: char| c.is_emoji_char() && !c.is_ascii();
    let mut kept = String::with_capacity(text.len());
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        let before = kept.chars().next_back();
        let stays = match c {
            '\n' | '\t' => true,
            '\u{FE0F}' => before.is_some_and(|it| it.is_emoji_char()),
            '\u{200D}' => {
                before.is_some_and(|it| is_emoji(it) || it == '\u{FE0F}') && rest.peek().is_some_and(|&it| is_emoji(it))
            }
            // Unicode calls these letters or marks, but they show nothing.
            '\u{34F}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}' | '\u{180B}'..='\u{180F}' => false,
            '\u{2065}' | '\u{3164}' | '\u{FE00}'..='\u{FE0E}' | '\u{FFA0}' | '\u{E0000}'..='\u{E0FFF}' => false,
            _ => !matches!(
                c.general_category(),
                GeneralCategory::Control
                    | GeneralCategory::Format
                    | GeneralCategory::LineSeparator
                    | GeneralCategory::ParagraphSeparator
            ),
        };
        if stays {
            kept.push(c);
        }
    }
    kept
}

pub(super) fn one_line(text: &str) -> String {
    visible(text).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A plain text as a reader sees it.
pub(super) fn plain(text: &str) -> String {
    visible(&text.replace("\r\n", "\n").replace('\r', "\n")).trim().into()
}

/// Someone's name and address as a letter has them. A name may not bring in anything that could pass for an address.
pub(super) fn person(name: &str, address: &str) -> String {
    let name = one_line(&name.replace(NOT_IN_NAMES, ""));
    let address = one_line(&address.replace(NOT_IN_NAMES, ""));
    if name.is_empty() || name == address { address } else { format!("{name} <{address}>") }
}

/// The words of a web page, in lines as a browser would have them, roughly.
pub(super) fn readable(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut text = String::new();
    let mut at = 0;
    while let Some(found) = html[at..].find('<') {
        unescape(&html[at..at + found], &mut text);
        at += found + 1;
        let tag = &lower[at..];
        let end = if tag.starts_with("!--") {
            tag.find("-->").map(|end| end + 3)
        } else if tag.starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?')) {
            tag_end(tag)
        } else {
            text.push('<');
            continue;
        };
        // A browser shows nothing after a tag that never ends, either.
        let Some(end) = end else { return tidy(&text) };
        at += end;
        let name = tag.trim_start_matches('/');
        let name = &name[..name.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(name.len())];
        match name {
            "script" | "style" | "title" if !tag.starts_with('/') => {
                let Some(end) = lower[at..].find(&format!("</{name}")) else { return tidy(&text) };
                at += end;
            }
            "br" => text.push('\n'),
            "td" | "th" => text.push(' '),
            "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => break_line(&mut text, "\n\n"),
            "address" | "article" | "blockquote" | "body" | "center" | "dd" | "div" | "dl" | "dt" | "footer" | "header"
            | "hr" | "li" | "main" | "ol" | "pre" | "section" | "table" | "tr" | "ul" => {
                break_line(&mut text, "\n");
                if tag.starts_with("li") {
                    text.push_str("- ");
                }
            }
            _ => {}
        }
    }
    unescape(&html[at..], &mut text);
    tidy(&text)
}

/// Past the `>` that closes a tag, which isn't one inside quotes.
fn tag_end(tag: &str) -> Option<usize> {
    let (mut quote, mut before) = (None, b' ');
    for (at, byte) in tag.bytes().enumerate() {
        match quote {
            Some(_) if quote == Some(byte) => quote = None,
            Some(_) => {}
            None if byte == b'>' => return Some(at + 1),
            None if before == b'=' && matches!(byte, b'"' | b'\'') => quote = Some(byte),
            None => {}
        }
        if !byte.is_ascii_whitespace() {
            before = byte;
        }
    }
    None
}

fn break_line(text: &mut String, with: &str) {
    text.truncate(text.trim_end_matches(' ').len());
    while !text.ends_with(with) {
        text.push('\n');
    }
}

/// Without invisible characters, extra spaces and extra empty lines.
fn tidy(text: &str) -> String {
    let mut tidy = String::new();
    for line in visible(text).lines() {
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if !line.is_empty() || !tidy.ends_with("\n\n") {
            tidy += &line;
            tidy.push('\n');
        }
    }
    tidy.trim().into()
}

/// Adds `words` to `text`, with entities such as `&amp;` as what they stand for. Line ends mean nothing in HTML.
fn unescape(words: &str, text: &mut String) {
    let flat = |c: char| if c.is_whitespace() { ' ' } else { c };
    let mut rest = words;
    while let Some(at) = rest.find('&') {
        text.extend(rest[..at].chars().map(flat));
        rest = &rest[at + 1..];
        let end = rest.bytes().take(12).position(|it| it == b';');
        match end.and_then(|end| Some((entity(&rest[..end])?, end))) {
            Some((c, end)) => {
                text.push(flat(c));
                rest = &rest[end + 1..];
            }
            None => text.push('&'),
        }
    }
    text.extend(rest.chars().map(flat));
}

fn entity(name: &str) -> Option<char> {
    /// From 160 on.
    const LATIN: &str = "nbsp iexcl cent pound curren yen brvbar sect uml copy ordf laquo not shy reg macr deg plusmn sup2 \
        sup3 acute micro para middot cedil sup1 ordm raquo frac14 frac12 frac34 iquest Agrave Aacute Acirc Atilde Auml \
        Aring AElig Ccedil Egrave Eacute Ecirc Euml Igrave Iacute Icirc Iuml ETH Ntilde Ograve Oacute Ocirc Otilde Ouml \
        times Oslash Ugrave Uacute Ucirc Uuml Yacute THORN szlig agrave aacute acirc atilde auml aring aelig ccedil egrave \
        eacute ecirc euml igrave iacute icirc iuml eth ntilde ograve oacute ocirc otilde ouml divide oslash ugrave uacute \
        ucirc uuml yacute thorn yuml";
    if let Some(number) = name.strip_prefix('#') {
        let hex = number.strip_prefix(['x', 'X']);
        return char::from_u32(hex.map_or_else(|| number.parse(), |hex| u32::from_str_radix(hex, 16)).ok()?);
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "ndash" => '–',
        "mdash" => '—',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        "hellip" => '…',
        "bull" => '•',
        "euro" => '€',
        "trade" => '™',
        // These show nothing.
        "zwnj" | "zwj" | "lrm" | "rlm" => '\u{200B}',
        "ensp" | "emsp" | "thinsp" => ' ',
        _ => char::from(160 + LATIN.split(' ').position(|it| it == name)? as u8),
    })
}
