use base64::{
    Engine,
    alphabet::{STANDARD, URL_SAFE},
    engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig},
};
use serde::{Deserialize, Serialize};
use unicode_properties::{GeneralCategory, UnicodeEmoji, UnicodeGeneralCategory};

use super::hush;

/// Senders and Google don't agree on whether base64 ends in `=`.
const LENIENT: GeneralPurposeConfig =
    GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true).with_decode_padding_mode(DecodePaddingMode::Indifferent);

/// What a list of mail shows of a letter.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Heading {
    pub id: String,
    /// As the letter has it, such as `Ann <ann@example.com>`. The sender picks the name, and it may look
    /// like an address too. The real one comes last.
    pub from: String,
    pub subject: String,
    /// When Gmail got it, in milliseconds since 1970.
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

/// A letter as Gmail's API has it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    id: String,
    #[serde(default)]
    thread_id: String,
    #[serde(default)]
    internal_date: String,
    #[serde(default)]
    payload: Part,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Part {
    mime_type: String,
    filename: String,
    headers: Vec<Header>,
    body: Body,
    parts: Vec<Part>,
}

#[derive(Deserialize)]
struct Header {
    name: String,
    value: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Body {
    data: String,
}

impl Message {
    pub fn at(&self) -> i64 {
        self.internal_date.parse().unwrap_or_default()
    }

    pub fn heading(&self) -> Heading {
        Heading {
            id: self.id.clone(),
            from: people(self.payload.header("From")),
            subject: one_line(&decoded(self.payload.header("Subject"), |_| true)),
            at: self.at(),
        }
    }

    pub fn letter(&self) -> Letter {
        let header = |name| self.payload.header(name);
        let heading = self.heading();
        let reply_to = people(header("Reply-To"));
        Letter {
            thread: self.thread_id.clone(),
            to: people(header("To")),
            reply_to: if reply_to.is_empty() { heading.from.clone() } else { reply_to },
            message_id: one_line(header("Message-ID")),
            references: one_line(header("References")),
            text: self.payload.text().unwrap_or_default(),
            heading,
        }
    }
}

impl Part {
    fn header(&self, name: &str) -> &str {
        self.headers.iter().find(|it| it.name.eq_ignore_ascii_case(name)).map_or("", |it| &it.value)
    }

    /// Nothing if there's nothing to read in it.
    fn text(&self) -> Option<String> {
        let disposition = self.header("Content-Disposition").trim_start().get(..10);
        if !self.filename.is_empty() || disposition.is_some_and(|it| it.eq_ignore_ascii_case("attachment")) {
            return None;
        }
        let kind = self.mime_type.to_ascii_lowercase();
        let text = match &*kind {
            "text/plain" => visible(&self.words().replace("\r\n", "\n").replace('\r', "\n")).trim().into(),
            "text/html" => readable(&self.words()),
            // The same thing several times over, plainest first.
            "multipart/alternative" => {
                let plain = self.parts.iter().filter(|it| it.mime_type.eq_ignore_ascii_case("text/plain"));
                plain.chain(&self.parts).find_map(Part::text)?
            }
            _ if kind.starts_with("multipart/") => self.parts.iter().filter_map(Part::text).collect::<Vec<_>>().join("\n\n"),
            _ => return None,
        };
        (!text.is_empty()).then_some(text)
    }

    /// Gmail has already turned other character sets into UTF-8.
    fn words(&self) -> String {
        let bytes = GeneralPurpose::new(&URL_SAFE, LENIENT).decode(&self.body.data).unwrap_or_default();
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

/// Only what a reader can see. Invisible and direction-changing characters can make a text say something
/// else than it seems to. Of those, only the ones that join emoji stay, where they do.
pub fn visible(text: &str) -> String {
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

fn one_line(text: &str) -> String {
    visible(text).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A header with names and addresses. A name may not bring in anything that could pass for an address.
fn people(header: &str) -> String {
    one_line(&decoded(header, |c| !matches!(c, '<' | '>' | ',' | ';' | '"')))
}

/// Puts the words that a header has in code, such as `=?utf-8?q?caf=C3=A9?=`, back into what they say.
fn decoded(header: &str, allowed: impl Fn(char) -> bool) -> String {
    let mut text = String::new();
    // A letter of several bytes may be cut in two by the end of a word.
    let mut pending = vec![];
    let flush = |pending: &mut Vec<u8>, text: &mut String| {
        text.extend(String::from_utf8_lossy(&std::mem::take(pending)).chars().filter(|&c| allowed(c)));
    };
    let mut rest = header;
    while let Some(at) = rest.find("=?") {
        let (before, word) = rest.split_at(at);
        let is_next = !pending.is_empty() && before.trim().is_empty();
        if !is_next {
            flush(&mut pending, &mut text);
            text.push_str(before);
        }
        if let Some((bytes, after)) = coded_word(word) {
            pending.extend(bytes);
            rest = after;
        } else {
            flush(&mut pending, &mut text);
            text.push_str(if is_next { before } else { "" });
            text.push_str("=?");
            rest = &word[2..];
        }
    }
    flush(&mut pending, &mut text);
    text + rest
}

/// What the word at the start says, in UTF-8, and what comes after it.
fn coded_word(text: &str) -> Option<(Vec<u8>, &str)> {
    let mut parts = text.strip_prefix("=?")?.splitn(4, '?');
    let (charset, code, word, rest) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    let rest = rest.strip_prefix('=')?;
    let bytes = match code {
        "B" | "b" => GeneralPurpose::new(&STANDARD, LENIENT).decode(word).ok()?,
        "Q" | "q" => quoted(word)?,
        _ => return None,
    };
    let charset = charset.split('*').next()?.to_ascii_lowercase();
    let bytes = match &*charset {
        "utf-8" | "utf8" | "us-ascii" => bytes,
        "iso-8859-1" => bytes.into_iter().map(char::from).collect::<String>().into_bytes(),
        _ => return None,
    };
    Some((bytes, rest))
}

fn quoted(word: &str) -> Option<Vec<u8>> {
    let mut bytes = vec![];
    let mut rest = word.bytes();
    while let Some(byte) = rest.next() {
        bytes.push(match byte {
            b'_' => b' ',
            b'=' => {
                let mut digit = || char::from(rest.next()?).to_digit(16);
                (digit()? * 16 + digit()?) as u8
            }
            _ => byte,
        });
    }
    Some(bytes)
}

/// The words of a web page, in lines as a browser would have them, roughly.
fn readable(html: &str) -> String {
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
