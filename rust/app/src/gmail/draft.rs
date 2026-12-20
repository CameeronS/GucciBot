use base64::{Engine, engine::general_purpose::STANDARD};
use jiff::{Timestamp, fmt::rfc2822, tz::TimeZone};
use uuid::Uuid;

use super::{
    hush,
    letter::{Letter, visible},
};

const HIDDEN: &str = "The mail has invisible characters. Write it without them.";

/// A letter to send. Nothing can change it once it's made, so what the user approves is what goes out.
#[derive(Clone, PartialEq, Eq)]
pub struct Draft {
    to: Vec<String>,
    subject: String,
    body: String,
    reply: Option<Reply>,
}

/// What ties an answer to its conversation. The ids have no `<` and `>`.
#[derive(Clone, PartialEq, Eq)]
struct Reply {
    thread: String,
    to: Option<String>,
    references: Vec<String>,
}

hush!(Draft);

impl Draft {
    /// `to` takes bare addresses only. With `reply`, it goes into the conversation of that letter, but still only to `to`.
    pub fn new(to: &[String], subject: &str, body: &str, reply: Option<&Letter>) -> Result<Self, &'static str> {
        let mut people: Vec<String> = vec![];
        for person in to {
            let person = address(person.trim()).ok_or("Give each recipient as a bare address, such as name@example.com.")?;
            if !people.iter().any(|it| it.eq_ignore_ascii_case(person)) {
                people.push(person.into());
            }
        }
        if !(1..=10).contains(&people.len()) {
            return Err("A mail needs 1 to 10 recipients.");
        }
        let subject = subject.trim();
        if subject.chars().any(char::is_control) || subject.chars().count() > 250 {
            return Err("The subject has to be one line of at most 250 characters.");
        }
        let body = body.replace("\r\n", "\n").replace('\r', "\n");
        if visible(subject) != subject || visible(&body) != body {
            return Err(HIDDEN);
        }
        if body.trim().is_empty() {
            return Err("The mail is empty.");
        }
        if body.len() > 100 * 1024 {
            return Err("The mail is too long. Keep it under 100 KB.");
        }
        Ok(Self { to: people, subject: subject.into(), body, reply: reply.map(Reply::new) })
    }

    pub fn to(&self) -> &[String] {
        &self.to
    }

    pub fn subject(&self) -> &str {
        &self.subject
    }

    pub fn body(&self) -> &str {
        &self.body
    }

    pub(super) fn thread(&self) -> Option<&str> {
        self.reply.as_ref().map(|reply| &*reply.thread)
    }

    /// The whole letter the way mail servers pass it on.
    pub(super) fn mime(&self, from: &str) -> String {
        let now = rfc2822::to_string(&Timestamp::now().to_zoned_datetime(TimeZone::UTC)).expect("this year has four digits");
        let host = from.rsplit('@').next().unwrap_or_default();
        let mut head = vec![
            format!("From: {from}"),
            format!("To: {}", self.to.join(",\r\n ")),
            format!("Subject: {}", coded(&self.subject)),
            format!("Date: {now}"),
            format!("Message-ID: <{}@{host}>", Uuid::new_v4()),
        ];
        if let Some(reply) = &self.reply {
            head.extend(reply.to.as_ref().map(|id| format!("In-Reply-To: <{id}>")));
            if !reply.references.is_empty() {
                head.push(format!("References: <{}>", reply.references.join(">\r\n <")));
            }
        }
        head.push("MIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: base64".into());
        let body = STANDARD.encode(self.body.replace('\n', "\r\n"));
        let lines = body.as_bytes().chunks(76).map(|line| str::from_utf8(line).expect("base64 is ASCII"));
        format!("{}\r\n\r\n{}\r\n", head.join("\r\n"), lines.collect::<Vec<_>>().join("\r\n"))
    }
}

impl Reply {
    fn new(letter: &Letter) -> Self {
        let to = ids(&letter.message_id).into_iter().next();
        let mut references = ids(&letter.references);
        references.extend(to.clone());
        references.drain(..references.len().saturating_sub(20));
        Self { thread: letter.thread.clone(), to, references }
    }
}

/// The message ids in a header somebody else wrote, and nothing else it may hold.
fn ids(header: &str) -> Vec<String> {
    let ids = header.split('<').skip(1).filter_map(|it| Some(it.split_once('>')?.0));
    ids.filter(|id| (1..=250).contains(&id.len()) && id.bytes().all(|it| it.is_ascii_graphic())).map(String::from).collect()
}

/// Gives the address back if it's a plain one that mail can go to.
pub(super) fn address(text: &str) -> Option<&str> {
    let (name, host) = text.split_once('@')?;
    let is_word = |text: &str, others: &str| {
        !text.is_empty() && text.len() <= 64 && text.chars().all(|c| c.is_ascii_alphanumeric() || others.contains(c))
    };
    // With "=?" it could be code for another address to some mail servers.
    let is_name = name.len() <= 64 && !name.contains("=?") && name.split('.').all(|it| is_word(it, "!#$%&'*+-/=?^_`{|}~"));
    let is_host = host.len() <= 253
        && host.contains('.')
        && host.split('.').all(|it| it.len() < 64 && is_word(it, "-") && !it.starts_with('-') && !it.ends_with('-'))
        && host.rsplit('.').next()?.contains(|c: char| c.is_ascii_alphabetic());
    (is_name && is_host).then_some(text)
}

/// A subject that fits in a header, in code unless it's short and plain.
fn coded(text: &str) -> String {
    if text.is_ascii() && text.len() <= 60 && !text.contains("=?") {
        return text.into();
    }
    let mut words = vec![String::new()];
    for c in text.chars() {
        // So that no line gets longer than the 76 characters allowed.
        if words[words.len() - 1].len() + c.len_utf8() > 39 {
            words.push(String::new());
        }
        words.last_mut().expect("there's always one").push(c);
    }
    words.iter().map(|word| format!("=?UTF-8?B?{}?=", STANDARD.encode(word))).collect::<Vec<_>>().join("\r\n ")
}
