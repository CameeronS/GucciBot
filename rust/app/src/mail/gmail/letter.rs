use base64::{
    Engine,
    alphabet::{STANDARD, URL_SAFE},
    engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig},
};
use serde::Deserialize;

use crate::mail::letter::{Heading, Letter, NOT_IN_NAMES, one_line, plain, readable};

/// Senders and Google don't agree on whether base64 ends in `=`.
const LENIENT: GeneralPurposeConfig =
    GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true).with_decode_padding_mode(DecodePaddingMode::Indifferent);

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
            "text/plain" => plain(&self.words()),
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

/// A header with names and addresses. A name may not bring in anything that could pass for an address.
fn people(header: &str) -> String {
    one_line(&decoded(header, |c| !NOT_IN_NAMES.contains(&c)))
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
