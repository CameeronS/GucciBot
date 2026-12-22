use std::{fmt, sync::LazyLock};

use regex::Regex;
use serde::{Deserialize, Serialize};
use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

use crate::{
    question::Question,
    rules::Change,
    speech_text::{is_newline, trim},
    vault::SecretName,
};

/// A thread on this computer, or on a linked machine when `environment` is set.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ThreadRef {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<String>,
}

/// Where the user has mail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Service {
    Gmail,
    /// Their calendar too.
    Outlook,
}

impl Service {
    pub const ALL: [Self; 2] = [Self::Gmail, Self::Outlook];

    /// Who runs it.
    pub fn company(self) -> &'static str {
        match self {
            Self::Gmail => "Google",
            Self::Outlook => "Microsoft",
        }
    }
}

impl fmt::Display for Service {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

/// Something the brain asks the app to do, written on a line of its own that is never read aloud.
/// The app sends the user's words itself, so they reach a thread as the user's and not an agent's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Order {
    /// `(tell THREAD)` or `(tell THREAD on MACHINE)`. Everything after the line is the message. The brain
    /// sometimes leaves it out, and then the app says it couldn't send it.
    Tell(ThreadRef, String),
    /// `(send NAME)`: pass something on to another of the user's bots. Everything up to the next such
    /// line, or one that deletes or changes a rule, is the message, which may be empty like a tell's.
    Send { to: String, message: String },
    /// `(watch THREAD)`: say so when the thread finishes or needs an answer.
    Watch(ThreadRef),
    /// `(back)`: the user is done talking to a thread.
    Back,
    /// `(usage)`: read the local plan limits saved by T3 Code.
    Usage,
    /// `(name NEW NAME)`: what the bot is called from now on.
    Name(String),
    /// `(tag TEXT)` sets the speaker's sidebar tag. `(tag)` clears it.
    Tag(crate::roster::Tag),
    /// `(icon ADDRESS)`: the web address or file name of a picture to use as the bot's icon.
    Icon(String),
    /// `(voice NAME)`: which of the voices in `voices` the bot speaks with from now on.
    Voice(String),
    /// `(speed N)`: how fast the bot talks from now on, as a `Speed` would read it. The app says when it isn't one.
    Speed(String),
    /// `(new bot NAME: JOB)`: make another bot. The job may be left out.
    Create { name: String, job: String },
    /// `(switch NAME)`: put the user through to another of their bots.
    Switch(String),
    /// Old conversations may still send `(job JOB)`. The app refuses it without reading the line aloud.
    Job(String),
    /// `(delete NAME)`: delete another of the user's bots, once they say yes to the app. See `Deletion`.
    Delete(String),
    /// `(read NAME)`: what another of the user's bots has been saying and doing lately. Reading changes nothing there.
    Read(String),
    /// `(rule add TEXT)`, `(rule edit N: TEXT)`, `(rule remove N)`, `(rule on N)` or `(rule off N)`: change this bot's
    /// rules, once the user says yes to the app. See `rules::Proposal`.
    Rule(Change<usize>),
    /// `(mail SEARCH)` or `(outlook SEARCH)`: have the app look in the user's Gmail or Outlook, and show them the answer.
    /// What they want to know, or have written, comes after the line like a send's message. The bot never hears what was
    /// found.
    Mail { service: Service, search: String, ask: String },
    /// `(email ADDRESS, ADDRESS)`: prepare an email, with "Subject: …" on the next line and then the text. Only the user's
    /// click in the app sends it. `(outlook email …)` and `(gmail email …)` pick where it goes out from.
    Email { from: Option<Service>, to: Vec<String>, subject: String, body: String },
    /// `(calendar DATE)` or `(calendar DATE to DATE)`: the same as `Mail`, for the user's calendar. The app says when it
    /// can't read the dates.
    Calendar { when: String, ask: String },
    /// `(event START to END)`: prepare an event, with "Title: …", "Place: …" and "Guests: …" on the next lines and then the
    /// notes. Only the user's click in the app adds it.
    Event { when: String, title: String, place: String, guests: Vec<String>, notes: String },
    /// `(notion)`: have the app read or change the user's Notion. What they want comes after the line like a send's message.
    /// The bot never hears what was found, and the app asks the user before anything changes.
    Notion(String),
    /// `(save skill NAME)`: the rest of the reply is a workflow the user can approve.
    SaveSkill { name: String, body: String },
    /// `(secret NAME: why)`: ask the user for a secret, which goes to the Vault without the bot seeing it. A name
    /// that can't be one leaves the line as it is.
    Secret { name: SecretName, why: String },
    /// `(ask QUESTION | OPTION | OPTION)` or `(ask several: …)`: ask the user to pick, on a card that only they can
    /// answer. A question that can't be one leaves the line as it is.
    Ask(Question),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reply {
    pub speech: String,
    pub orders: Vec<Order>,
    pub is_passing_on: bool,
}

static ORDER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"^\((?:back|(?<usage>usage)|(?<verb>tell|watch) (?<thread>\S+)(?: on (?<machine>\S+))?|name (?<name>[^()\n]+)",
        r"|icon (?<icon>https:\S+|[^()\n]+)|new bot (?<bot>[^():\n]+)(?::(?<its_job>[^()\n]*))?",
        r"|switch (?<switch>[^()\n]+)|job (?<job>[^()\n]+)|send (?<to>[^()\n]+)|voice (?<voice>[^()\n]+)",
        r"|delete (?<delete>[^()\n]+)|read (?<read>[^()\n]+)|speed (?<speed>[^()\n]+)",
        r"|tag(?<tag>(?: [^()\n]*)?)",
        r"|mail (?<mail>[^()\n]+)|(?:(?<from>gmail|outlook) )?email (?<email>[^()\n]+)|outlook (?<outlook>[^()\n]+)",
        r"|calendar (?<calendar>[^()\n]+)|event (?<event>[^()\n]+)",
        r"|(?<notion>notion):?",
        r"|save skill (?<skill>[^()\n]+)",
        r"|secret (?<secret>[^():\n]+)(?::(?<why>[^()\n]*))?|ask (?<ask>[^()\n]+)",
        r"|rule (?:add (?<rule>[^()\n]+)|edit (?<edit>[0-9]+):(?<its_text>[^()\n]+)|(?<change>remove|delete|on|off) (?<number>[0-9]+))",
        r")\)\s*",
    ))
    .unwrap()
});

/// Separates what to say from what to do. Safe to call again as a reply grows: a line that might
/// still become an order is held back until it's complete.
pub fn read(text: &str, is_final: bool) -> Reply {
    let mut reply = Reply::default();
    let mut lines: Vec<&str> = text.split('\n').collect();
    if !is_final && lines.last().is_some_and(|last| has_prefix(trim_spaces(last), "(")) {
        lines.pop();
    }
    let message = |said: &str, rest: &[&str]| trim(&[&[said], rest].concat().join("\n")).to_string();
    let mut next = 0;
    while next < lines.len() {
        let line = lines[next];
        next += 1;
        let mut said = line;
        // The brain sometimes carries on speaking right after an order instead of on a new line.
        if let Some((order, rest)) = order(trim_spaces(line)) {
            said = rest;
            match order {
                Order::SaveSkill { name, .. } => {
                    if is_final {
                        reply.orders.push(Order::SaveSkill { name, body: message(said, &lines[next..]) });
                    }
                    break;
                }
                Order::Tell(thread, _) => {
                    reply.is_passing_on = true;
                    if is_final {
                        reply.orders.push(Order::Tell(thread, message(said, &lines[next..])));
                    }
                    break;
                }
                order @ (Order::Send { .. }
                | Order::Mail { .. }
                | Order::Email { .. }
                | Order::Calendar { .. }
                | Order::Event { .. }
                | Order::Notion(_)) => {
                    reply.is_passing_on = true;
                    let start = next;
                    // A line of a message can begin this way too: "(mail me if you can't come)".
                    let is_order = |line: &str| match self::order(line) {
                        Some((Order::Rule(_) | Order::Notion(_), _)) => true,
                        Some((Order::Mail { search, .. }, _)) => search.contains([':', '=', '<', '>']),
                        Some((Order::Email { to, .. }, _)) => to.iter().all(|to| to.contains('@')),
                        Some((Order::Calendar { when, .. } | Order::Event { when, .. }, _)) => when.starts_with(char::is_numeric),
                        _ => false,
                    };
                    let is_next = |line: &&str| {
                        let line = trim_spaces(line);
                        ["(send ", "(delete "].iter().any(|order| has_prefix(line, order)) || is_order(line)
                    };
                    next = lines[start..].iter().position(is_next).map_or(lines.len(), |count| start + count);
                    if is_final {
                        reply.orders.push(order.with(message(said, &lines[start..next])));
                    }
                    continue;
                }
                order => reply.orders.push(order),
            }
            if said.is_empty() {
                continue;
            }
        }
        if !reply.speech.is_empty() {
            reply.speech.push('\n');
        }
        reply.speech += said;
    }
    reply
}

impl Order {
    /// The same order with the words that came after its line.
    fn with(self, words: String) -> Self {
        match self {
            Self::Send { to, .. } => Self::Send { to, message: words },
            Self::Mail { service, search, .. } => Self::Mail { service, search, ask: words },
            Self::Calendar { when, .. } => Self::Calendar { when, ask: words },
            Self::Notion(_) => Self::Notion(words),
            Self::Email { from, to, .. } => {
                let (first, rest) = words.split_once('\n').unwrap_or((&words, ""));
                let (subject, body) = match first.split_once(':') {
                    Some((label, subject)) if label.trim().eq_ignore_ascii_case("subject") => (trim(subject), trim(rest)),
                    _ => ("", words.as_str()),
                };
                Self::Email { from, to, subject: subject.into(), body: body.into() }
            }
            Self::Event { when, .. } => {
                let (mut title, mut place, mut guests, mut rest) = (String::new(), String::new(), vec![], &*words);
                while let Some((label, value)) = rest.split('\n').next().and_then(|line| line.split_once(':')) {
                    match &*label.trim().to_ascii_lowercase() {
                        "title" if title.is_empty() => title = trim(value).into(),
                        "place" if place.is_empty() => place = trim(value).into(),
                        "guests" if guests.is_empty() => guests = listed(value),
                        _ => break,
                    }
                    rest = rest.split_once('\n').map_or("", |(_, rest)| rest);
                }
                Self::Event { when, title, place, guests, notes: trim(rest).into() }
            }
            order => order,
        }
    }

    /// What asks the same of Notion, which has the calendar of a user without Outlook.
    pub fn in_notion(self) -> Self {
        match self {
            Self::Calendar { when, ask } => {
                let ask = if ask.is_empty() { "What's on it?" } else { &ask };
                Self::Notion(format!("On my calendar, {when}: {ask}"))
            }
            Self::Event { when, title, place, guests, notes } => {
                let mut ask = format!("Add an event to my calendar, {when}.\nTitle: {title}");
                for (label, value) in [("Place", place), ("Guests", guests.join(", ")), ("Notes", notes)] {
                    if !value.is_empty() {
                        ask += &format!("\n{label}: {value}");
                    }
                }
                Self::Notion(ask)
            }
            order => order,
        }
    }
}

/// What's between the commas.
fn listed(text: &str) -> Vec<String> {
    text.split(',').map(trim_spaces).filter(|it| !it.is_empty()).map(String::from).collect()
}

/// The order a line starts with, its message still empty, and what comes after it on the line.
fn order(line: &str) -> Option<(Order, &str)> {
    if !has_prefix(line, "(") {
        return None;
    }
    // Swift matches whole grapheme clusters, so a letter and its accent count as one. Here one character stands in for each.
    let clusters: Vec<(usize, &str)> = line.grapheme_indices(true).collect();
    let stand_ins: String = clusters
        .iter()
        .map(|(_, cluster)| {
            let mut chars = cluster.chars();
            match (chars.next(), chars.next()) {
                (Some(only), None) => only,
                (Some(first), _) if first.is_whitespace() => '\u{2003}',
                _ => '\u{FFFD}',
            }
        })
        .collect();
    let found = ORDER.captures(&stand_ins)?;
    let place = |at: usize| clusters.get(stand_ins[..at].chars().count()).map_or(line.len(), |(start, _)| *start);
    let part = |name: &str| found.name(name).map(|part| &line[place(part.start())..place(part.end())]);
    let trimmed = |name: &str| part(name).map(|part| trim_spaces(part).to_string());

    let order = if let Some(id) = part("thread") {
        let thread = ThreadRef { id: id.into(), environment: part("machine").map(String::from) };
        if part("verb") == Some("tell") { Order::Tell(thread, String::new()) } else { Order::Watch(thread) }
    } else if let Some(to) = trimmed("to") {
        Order::Send { to, message: String::new() }
    } else if let Some(name) = part("name") {
        Order::Name(name.into())
    } else if let Some(tag) = trimmed("tag") {
        Order::Tag(tag.into())
    } else if let Some(icon) = part("icon") {
        Order::Icon(icon.into())
    } else if let Some(name) = trimmed("bot") {
        Order::Create { name, job: trimmed("its_job").unwrap_or_default() }
    } else if let Some(name) = trimmed("switch") {
        Order::Switch(name)
    } else if let Some(job) = trimmed("job") {
        Order::Job(job)
    } else if let Some(name) = trimmed("voice") {
        Order::Voice(name)
    } else if let Some(speed) = trimmed("speed") {
        Order::Speed(speed)
    } else if let Some(name) = trimmed("delete") {
        Order::Delete(name)
    } else if let Some(name) = trimmed("read") {
        Order::Read(name)
    } else if let Some(search) = trimmed("mail") {
        Order::Mail { service: Service::Gmail, search, ask: String::new() }
    } else if let Some(search) = trimmed("outlook") {
        Order::Mail { service: Service::Outlook, search, ask: String::new() }
    } else if let Some(to) = trimmed("email") {
        let from = part("from").map(|it| if it == "gmail" { Service::Gmail } else { Service::Outlook });
        Order::Email { from, to: listed(&to), subject: String::new(), body: String::new() }
    } else if let Some(when) = trimmed("calendar") {
        Order::Calendar { when, ask: String::new() }
    } else if let Some(when) = trimmed("event") {
        Order::Event { when, title: String::new(), place: String::new(), guests: vec![], notes: String::new() }
    } else if part("notion").is_some() {
        Order::Notion(String::new())
    } else if let Some(name) = trimmed("skill") {
        Order::SaveSkill { name, body: String::new() }
    } else if let Some(name) = trimmed("secret") {
        Order::Secret { name: SecretName::parse(&name)?, why: trimmed("why").unwrap_or_default() }
    } else if let Some(body) = part("ask") {
        Order::Ask(Question::parse(body)?)
    } else if let Some(text) = trimmed("rule") {
        Order::Rule(Change::Add { text })
    } else if let Some(text) = trimmed("its_text") {
        Order::Rule(Change::Edit { rule: part("edit")?.parse().ok()?, text })
    } else if let Some(number) = part("number") {
        let rule = number.parse().ok()?;
        Order::Rule(match part("change")? {
            "on" => Change::Switch { rule, is_on: true },
            "off" => Change::Switch { rule, is_on: false },
            _ => Change::Remove { rule },
        })
    } else if part("usage").is_some() {
        Order::Usage
    } else {
        Order::Back
    };
    Some((order, &line[place(found.get_match().end())..]))
}

/// Swift's `.whitespaces`, which has the zero-width space too but no line breaks, not even `\r`.
fn trim_spaces(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() && !is_newline(c) || c == '\u{200B}')
}

/// Swift's `hasPrefix`: the prefix may not end halfway a grapheme cluster.
pub(crate) fn has_prefix(text: &str, prefix: &str) -> bool {
    text.starts_with(prefix) && GraphemeCursor::new(prefix.len(), text.len(), true).is_boundary(text, 0) == Ok(true)
}
