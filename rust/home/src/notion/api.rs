use jiff::{
    ToSpan,
    civil::{Date, DateTime},
    tz::TimeZone,
};
use reqwest::{Client, RequestBuilder, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{fmt, time::Duration};
use uuid::Uuid;

use super::{Place, token};

const PROTOCOL: &str = "2026-07-28";
const MOST_BYTES: usize = 4 * 1024 * 1024;

/// One thing to do. Nothing else can be asked of Notion, so there's no deleting, moving or cancelling.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tool", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum Action {
    Search {
        query: String,
    },
    Open {
        page: Page,
    },
    Calendars {},
    Events {
        from: Date,
        to: Date,
    },
    CreatePage {
        title: Words,
        text: String,
        under: Option<Page>,
    },
    AddToPage {
        page: Page,
        text: Words,
    },
    /// Only looks for pages with this title. `Proposal` makes the result an `AddToPage` or a `CreatePage`.
    AddByTitle {
        title: Words,
        text: Words,
    },
    RenamePage {
        page: Page,
        title: Words,
    },
    CreateEvent {
        event: Event,
    },
    ChangeEvent {
        event: KnownEvent,
        changes: Changes,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Event {
    pub title: Words,
    pub when: Period,
    pub guests: Vec<Email>,
    pub place: Option<Words>,
    pub notes: Option<Words>,
    /// The user's main calendar when there's none.
    pub calendar: Option<Calendar>,
}

/// An event that's in a calendar already.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KnownEvent {
    pub calendar: Calendar,
    pub event_id: Words,
    /// What the reader calls it. The app looks up its real name where it can.
    pub title: Words,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Changes {
    pub title: Option<Words>,
    pub when: Option<Period>,
    /// Everyone who is invited from then on.
    pub guests: Option<Vec<Email>>,
    pub place: Option<Words>,
    pub notes: Option<Words>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Calendar {
    pub account_id: Words,
    pub calendar_id: Words,
}

/// Something that isn't blank.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct Words(String);

impl TryFrom<String> for Words {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        if text.trim().is_empty() { Err("A text here can't be empty.") } else { Ok(Self(text.trim().into())) }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct Email(String);

impl TryFrom<String> for Email {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let is_one = text.split_once('@').is_some_and(|(name, domain)| {
            name.split('.').all(|part| {
                !part.is_empty() && part.bytes().all(|c| c.is_ascii_alphanumeric() || b"!#$%&'*+-/=?^_`{|}~".contains(&c))
            }) && domain.contains('.')
                && domain.split('.').all(|part| {
                    !part.is_empty()
                        && !part.starts_with('-')
                        && !part.ends_with('-')
                        && part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
                })
        });
        if is_one { Ok(Self(text)) } else { Err("A guest has to be an email address.") }
    }
}

/// The id of a page, from the id itself or a link to it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct Page(#[serde(serialize_with = "serialize_id")] Uuid);

fn serialize_id<S: serde::Serializer>(id: &Uuid, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_str(id)
}

impl TryFrom<String> for Page {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let link = url::Url::parse(&text).ok().filter(|link| link.host_str().is_some_and(is_notion));
        // A link ends with the title and then the id: /Trip-to-Rome-3f20509dd76d81a98a48ebb7c86a786e
        let last = link.as_ref().and_then(|link| link.path_segments()?.next_back()).unwrap_or(&text);
        let id = if link.is_some() { last.get(last.len().saturating_sub(32)..).unwrap_or(last) } else { last };
        Uuid::try_parse(id).map(Self).map_err(|_| "A page has to be an id or a link from Notion.")
    }
}

fn is_notion(host: &str) -> bool {
    ["notion.so", "notion.com"].iter().any(|own| host == *own || host.strip_suffix(own).is_some_and(|it| it.ends_with('.')))
}

impl Page {
    pub fn link(&self) -> String {
        format!("https://www.notion.so/{}", self.0.simple())
    }
}

/// A page with the title the user gave.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Match {
    #[serde(rename = "id")]
    pub page: Page,
    pub link: String,
    /// Where it is and when it was last edited, to tell pages with the same title apart.
    pub place: String,
}

/// The pages in the answer to a search that have exactly this title, apart from case and spacing. None when it can't be
/// read, which doesn't mean that there's no such page.
pub(super) fn matches(answer: &str, title: &Words) -> Option<Vec<Match>> {
    #[derive(Deserialize)]
    struct Found {
        results: Vec<Item>,
    }
    #[derive(Deserialize)]
    struct Item {
        id: String,
        title: String,
        r#type: String,
        #[serde(default)]
        path: String,
        #[serde(default)]
        timestamp: String,
    }
    let plain = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let wanted = plain(&title.0);
    let mut pages = Vec::<Match>::new();
    for item in serde_json::from_str::<Found>(answer).ok()?.results {
        if item.r#type != "page" || plain(&item.title) != wanted {
            continue;
        }
        let page = Page::try_from(item.id).ok()?;
        if pages.iter().any(|it| it.page == page) {
            continue;
        }
        let edited = item.timestamp.get(..10).map(|day| format!("edited {day}"));
        let parts = [Some(item.path), edited].into_iter().flatten().filter(|part| !part.trim().is_empty());
        let place = parts.collect::<Vec<_>>().join(" · ").chars().filter(|&c| !is_hidden(c) && c != '\n').collect();
        pages.push(Match { link: page.link(), page, place });
    }
    Some(pages)
}

/// When an event is, in the user's time zone.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Written", into = "Written")]
pub enum Period {
    /// Whole days, up to and with the last.
    Days(Date, Date),
    Times(DateTime, DateTime),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    start: String,
    end: Option<String>,
}

impl From<Period> for Written {
    fn from(period: Period) -> Self {
        let (start, end) = match period {
            Period::Days(start, end) => (start.to_string(), end.to_string()),
            Period::Times(start, end) => (start.to_string(), end.to_string()),
        };
        Written { start, end: Some(end) }
    }
}

impl TryFrom<Written> for Period {
    type Error = &'static str;

    fn try_from(Written { start, end }: Written) -> Result<Self, Self::Error> {
        const ODD: &str = "Dates are like 2026-03-01 and times like 2026-03-01T15:30, without a zone.";
        const BACKWARDS: &str = "The end has to come after the start.";
        let time = |text: &str| {
            if !matches!(text.len(), 16 | 19)
                || text.as_bytes()[10] != b'T'
                || !text[11..].bytes().all(|b| b.is_ascii_digit() || b == b':')
            {
                Err(ODD)
            } else {
                text.parse::<DateTime>().map_err(|_| ODD)
            }
        };
        if start.contains('T') {
            let start = time(&start)?;
            let end = end.map_or_else(|| start.checked_add(30.minutes()).map_err(|_| ODD), |end| time(&end))?;
            if end > start { Ok(Self::Times(start, end)) } else { Err(BACKWARDS) }
        } else {
            let day = |text: &str| if text.len() == 10 { text.parse::<Date>().map_err(|_| ODD) } else { Err(ODD) };
            let start = day(&start)?;
            let end = end.map_or(Ok(start), |end| day(&end))?;
            if end >= start { Ok(Self::Days(start, end)) } else { Err(BACKWARDS) }
        }
    }
}

impl Period {
    fn written(&self) -> Value {
        match self {
            // As in other calendars, the end is the first day after it.
            Self::Days(start, end) => json!({
                "type": "DATE", "start": {"date": start}, "end": {"date": end.saturating_add(1.day())}
            }),
            Self::Times(start, end) => {
                let zone = zone();
                json!({"type": "DATE_TIME", "start": {"dateTime": start, "timeZone": zone}, "end": {"dateTime": end, "timeZone": zone}})
            }
        }
    }
}

impl fmt::Display for Words {
    fn fmt(&self, to: &mut fmt::Formatter) -> fmt::Result {
        to.write_str(&self.0)
    }
}

impl fmt::Display for Email {
    fn fmt(&self, to: &mut fmt::Formatter) -> fmt::Result {
        to.write_str(&self.0)
    }
}

impl fmt::Display for Period {
    fn fmt(&self, to: &mut fmt::Formatter) -> fmt::Result {
        let day = |day: Date| day.strftime("%A %-d %B %Y").to_string();
        let time =
            |at: DateTime| if at.second() == 0 { at.strftime("%H:%M").to_string() } else { at.strftime("%H:%M:%S").to_string() };
        match self {
            Self::Days(start, end) if start == end => write!(to, "{}, all day", day(*start)),
            Self::Days(start, end) => write!(to, "{} to {}", day(*start), day(*end)),
            Self::Times(start, end) if start.date() == end.date() => {
                write!(to, "{}, {} to {} ({})", day(start.date()), time(*start), time(*end), zone())
            }
            Self::Times(start, end) => {
                write!(to, "{}, {} to {}, {} ({})", day(start.date()), time(*start), day(end.date()), time(*end), zone())
            }
        }
    }
}

/// The user's time zone by the name Notion knows it by.
pub fn zone() -> String {
    time_zone().iana_name().unwrap_or("UTC").into()
}

/// A computer can have a zone without a name. Then everything is in UTC, which the user also gets to read.
pub fn time_zone() -> TimeZone {
    let here = TimeZone::system();
    if here.iana_name().is_some() { here } else { TimeZone::UTC }
}

/// Whether it can make a text look different from what it is.
fn is_hidden(c: char) -> bool {
    matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        || (c.is_control() && !matches!(c, '\n' | '\t'))
}

fn is_raw_json_body(body: &str) -> bool {
    let trimmed = body.trim();
    if !trimmed.starts_with('{') && !trimmed.starts_with('[') {
        return false;
    }
    matches!(serde_json::from_str::<Value>(trimmed), Ok(Value::Object(_) | Value::Array(_)))
}

fn has_injected_tool_json(preview: &str) -> bool {
    const TOOL_KEYS: &[&str] = &["tool", "action", "command", "jsonrpc", "method"];
    preview.match_indices('{').any(|(i, _)| {
        matches!(
            serde_json::Deserializer::from_str(&preview[i..]).into_iter::<Value>().next(),
            Some(Ok(Value::Object(map))) if TOOL_KEYS.iter().any(|key| map.contains_key(*key))
        )
    })
}

/// Text for a page, where Notion's own tags stay text. One of those could pull another page in.
fn content(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text.chars().peekable();
    while let Some(it) = rest.next() {
        if it == '\\' || it == '<' && rest.peek().is_some_and(|next| next.is_ascii_alphabetic() || "/!?".contains(*next)) {
            out.push('\\');
        }
        out.push(it);
    }
    out
}

fn event_details(
    title: Option<&Words>, when: Option<Period>, guests: Option<&[Email]>, place: Option<&Words>, notes: Option<&Words>,
) -> String {
    let mut lines = Vec::new();
    if let Some(title) = title {
        lines.push(format!("Title — {title}"));
    }
    if let Some(when) = when {
        lines.push(when.to_string());
    }
    if let Some(guests) = guests {
        let list = guests.iter().map(|email| email.0.as_str()).collect::<Vec<_>>().join(", ");
        lines.push(if list.is_empty() { "No guests".to_owned() } else { format!("Guest list — {list}") });
    }
    if let Some(place) = place {
        lines.push(format!("Location — {place}"));
    }
    if let Some(notes) = notes {
        lines.push(format!("Notes\n{notes}"));
    }
    lines.join("\n")
}

impl fmt::Display for Calendar {
    fn fmt(&self, to: &mut fmt::Formatter) -> fmt::Result {
        write!(to, "calendar {} on account {}", self.calendar_id, self.account_id)
    }
}

impl Action {
    pub fn preview(&self) -> String {
        match self {
            Self::CreatePage { title, text, under } => {
                let destination =
                    under.as_ref().map_or_else(|| "as a private draft".to_owned(), |page| format!("under {}", page.link()));
                format!("Create “{title}” {destination}\n{text}")
            }
            Self::AddToPage { page, text } => format!("Append to {}\n{text}", page.link()),
            Self::AddByTitle { title, text } => format!("Append to a page called “{title}”\n{text}"),
            Self::RenamePage { page, title } => format!("Rename {} to “{title}”", page.link()),
            Self::CreateEvent { event } => {
                let target = event.calendar.as_ref().map_or_else(|| "your primary calendar".to_owned(), ToString::to_string);
                let details = event_details(
                    Some(&event.title),
                    Some(event.when),
                    Some(&event.guests),
                    event.place.as_ref(),
                    event.notes.as_ref(),
                );
                let notice = if self.reaches_others() { "\nNotion may send invitations." } else { "" };
                format!("Create an event on {target}{notice}\n{details}")
            }
            Self::ChangeEvent { event, changes } => {
                let details = event_details(
                    changes.title.as_ref(),
                    changes.when,
                    changes.guests.as_deref(),
                    changes.place.as_ref(),
                    changes.notes.as_ref(),
                );
                let notice = if changes.guests.is_some() {
                    "Replace the entire guest list. Current and new guests may be notified."
                } else {
                    "Current guests may be notified."
                };
                format!("Change “{}” (event {}) on {}\n{notice}\n{details}", event.title, event.event_id, event.calendar)
            }
            Self::Search { query } => format!("Search Notion for “{query}”"),
            Self::Open { page } => format!("Open {}", page.link()),
            Self::Calendars {} => "List your calendars".into(),
            Self::Events { from, to } => format!("List events from {from} through {to}"),
        }
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        if self.is_write() || matches!(self, Self::AddByTitle { .. }) {
            let preview = self.preview();
            if preview.chars().any(is_hidden) {
                return Err("Remove hidden control characters from the change.");
            }
            let body = match self {
                Self::CreatePage { text, .. } => Some(text.as_str()),
                Self::AddToPage { text, .. } | Self::AddByTitle { text, .. } => Some(text.0.as_str()),
                Self::CreateEvent { event } => event.notes.as_ref().map(|w| w.0.as_str()),
                Self::ChangeEvent { changes, .. } => changes.notes.as_ref().map(|w| w.0.as_str()),
                _ => None,
            };
            if body.is_some_and(is_raw_json_body) || has_injected_tool_json(&preview) {
                return Err("Please describe the change in plain text without JSON.");
            }
        }
        let when = match self {
            Self::Events { from, to } => Some(Period::Days(*from, *to)),
            Self::CreateEvent { event } => Some(event.when),
            Self::ChangeEvent { changes, .. } => {
                if changes.title.is_none()
                    && changes.when.is_none()
                    && changes.guests.is_none()
                    && changes.place.is_none()
                    && changes.notes.is_none()
                {
                    return Err("Specify what to change in the event.");
                }
                changes.when
            }
            _ => None,
        };
        match when {
            Some(Period::Days(start, end)) if end < start || end.checked_add(1.day()).is_err() => {
                Err("Choose a valid date range.")
            }
            Some(Period::Times(start, end)) => {
                for time in [start, end] {
                    time_zone()
                        .to_ambiguous_timestamp(time)
                        .unambiguous()
                        .map_err(|_| "That time is skipped or repeated in your time zone.")?;
                }
                if end <= start {
                    return Err("The end has to come after the start.");
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Whether it changes something, so the user has to approve it.
    pub fn is_write(&self) -> bool {
        match self {
            Self::Search { .. } | Self::Open { .. } | Self::Calendars {} | Self::Events { .. } | Self::AddByTitle { .. } => false,
            Self::CreatePage { .. }
            | Self::AddToPage { .. }
            | Self::RenamePage { .. }
            | Self::CreateEvent { .. }
            | Self::ChangeEvent { .. } => true,
        }
    }

    /// Whether a connection to selected pages can do it.
    pub fn is_for_selected_pages(&self) -> bool {
        matches!(self, Self::Search { .. } | Self::Open { .. })
    }

    /// Whether someone else may hear of it.
    pub fn reaches_others(&self) -> bool {
        match self {
            Self::CreateEvent { event } => !event.guests.is_empty(),
            Self::ChangeEvent { .. } => true,
            _ => false,
        }
    }

    fn call(&self) -> (&'static str, Value) {
        let guests = |guests: &[Email]| guests.iter().map(|email| json!({"email": email})).collect::<Value>();
        match self {
            Self::Search { query } => ("notion-search", json!({"query": query})),
            // The most it gives, as the page with this very title isn't always the first.
            Self::AddByTitle { title, .. } => {
                ("notion-search", json!({"query": title, "page_size": 50, "max_highlight_length": 0}))
            }
            Self::Open { page } => ("notion-fetch", json!({"id": page})),
            Self::Calendars {} => ("notion-calendar-list-calendars", json!({})),
            Self::Events { from, to } => {
                let midnight =
                    |day: Date| day.to_zoned_datetime(time_zone()).map(|at| at.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string());
                let (from, to) = (midnight(*from), midnight(to.saturating_add(1.day())));
                let range = json!({"timeMin": from.unwrap_or_default(), "timeMax": to.unwrap_or_default(), "timeZone": zone()});
                ("notion-calendar-list-events", range)
            }
            Self::CreatePage { title, text, under } => {
                let mut args = json!({"pages": [{"properties": {"title": content(&title.0)}, "content": content(text)}]});
                match under {
                    Some(page) => args["parent"] = json!({"page_id": page}),
                    None => args["creation_mode"] = "draft".into(),
                }
                ("notion-create-pages", args)
            }
            Self::AddToPage { page, text } => {
                ("notion-update-page", json!({"page_id": page, "command": "insert_content", "content": content(&text.0)}))
            }
            Self::RenamePage { page, title } => (
                "notion-update-page",
                json!({"page_id": page, "command": "update_properties", "properties": {"title": content(&title.0)}}),
            ),
            Self::CreateEvent { event: Event { title, when, guests: invited, place, notes, calendar } } => {
                let mut event = json!({"summary": title, "period": when.written()});
                if !invited.is_empty() {
                    event["attendees"] = guests(invited);
                }
                set(&mut event, "location", place);
                set(&mut event, "description", notes);
                set(&mut event, "calendar", calendar);
                ("notion-calendar-create-events", json!({"timeZone": zone(), "events": [event]}))
            }
            Self::ChangeEvent { event, changes: Changes { title, when, guests: invited, place, notes } } => {
                let mut update = Value::Object(Map::new());
                set(&mut update, "summary", title);
                set(&mut update, "period", &when.map(|when| when.written()));
                set(&mut update, "attendees", &invited.as_deref().map(guests));
                set(&mut update, "location", place);
                set(&mut update, "description", notes);
                let event = json!({"calendar": event.calendar, "eventId": event.event_id});
                let update = json!({"updateType": "UPDATE", "event": event, "update": update});
                ("notion-calendar-update-events", json!({"timeZone": zone(), "updates": [update]}))
            }
        }
    }
}

fn set(to: &mut Value, key: &str, value: &Option<impl Serialize>) {
    if let Some(value) = value {
        to[key] = json!(value);
    }
}

/// What came of it. Both are the words of Notion or of whoever wrote there, so only the reader gets them.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Gave(String),
    /// Notion wouldn't do it, so nothing changed.
    Refused(String),
}

pub(super) fn local_answer(action: &Action, result: Answer) -> Result<String, String> {
    let Answer::Gave(text) = result else {
        return Err("Notion refused the request. Nothing changed.".into());
    };
    if text.trim().is_empty() {
        return Err(Trouble::NoAnswer.words(action.is_write()).into());
    }
    let change = match action {
        Action::CreatePage { .. } => "page creation",
        Action::AddToPage { .. } | Action::RenamePage { .. } => "page update",
        Action::CreateEvent { .. } => "event creation",
        Action::ChangeEvent { .. } => "event update",
        _ => return display_result(&text),
    };
    Ok(format!("Notion accepted the {change} request."))
}

fn display_result(text: &str) -> Result<String, String> {
    fn lines(value: &Value, out: &mut Vec<String>) {
        if let Some(items) = value.as_array() {
            for item in items.iter().take(50) {
                lines(item, out);
            }
        } else if let Some(items) = ["results", "events", "calendars", "items"].iter().find_map(|key| value.get(key)) {
            lines(items, out);
        } else {
            let fields = ["title", "summary", "name", "start", "end", "url", "markdown", "text", "content"];
            let parts = fields.iter().filter_map(|key| {
                let v = value.get(key)?;
                v.as_str().or_else(|| v["dateTime"].as_str()).or_else(|| v["date"].as_str())
            });
            let line = parts.collect::<Vec<_>>().join(" ");
            if !line.trim().is_empty() {
                out.push(line);
            }
        }
    }

    let mut result = Vec::new();
    if let Ok(value) = serde_json::from_str::<Value>(text) {
        lines(&value, &mut result);
        if result.is_empty()
            && ["results", "events", "calendars", "items"].iter().any(|key| value[key].as_array().is_some_and(Vec::is_empty))
        {
            return Ok("Notion returned no matches.".into());
        }
    } else {
        result.push(text.trim().to_owned());
    }
    let text = result.join("\n");
    if text.is_empty() || !guccibot_core::orders::read(&text, true).orders.is_empty() {
        return Err("I couldn't display Notion's reply safely.".into());
    }
    let mut excerpt: String = text.chars().take(4000).collect();
    if excerpt.len() < text.len() {
        excerpt.push('…');
    }
    Ok(format!("From Notion:\n{excerpt}"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    NotAllowed,
    SignedOut,
    Busy,
    /// It never got to Notion.
    Unreachable,
    /// It may have.
    NoAnswer,
}

impl Trouble {
    pub fn words(self, is_write: bool) -> &'static str {
        match (self, is_write) {
            (Self::NotAllowed, _) => "This bot's Notion access doesn't cover that. You can change it in Plugins.",
            (Self::SignedOut, _) => "Notion ended this bot's sign-in. Choose Reconnect in Plugins.",
            (Self::Busy, _) => "Notion is getting too many requests right now. Try again in a minute.",
            (Self::Unreachable, true) => {
                "I couldn't reach Notion, so nothing was changed. Check your internet connection and try again."
            }
            (Self::Unreachable, false) => "I couldn't reach Notion. Check your internet connection and try again.",
            (Self::NoAnswer, true) => "Notion didn't confirm that change. Look in Notion before you ask for it again.",
            (Self::NoAnswer, false) => "Notion didn't give an answer I can use. Try again in a moment.",
        }
    }
}

// https://developers.notion.com/guides/mcp/build-mcp-client
// July 2026 requests carry client metadata directly and require no session.
fn mcp(client: &Client, endpoint: &str, tool: &str, args: &Value) -> RequestBuilder {
    let params = json!({"name": tool, "arguments": args, "_meta": {
        "io.modelcontextprotocol/protocolVersion": PROTOCOL,
        "io.modelcontextprotocol/clientCapabilities": {},
        "io.modelcontextprotocol/clientInfo": {"name":"guccibot","version":env!("CARGO_PKG_VERSION")}
    }});
    client
        .post(endpoint)
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", PROTOCOL)
        .header("Mcp-Method", "tools/call")
        .header("Mcp-Name", tool)
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":params}))
}

fn rest(client: &Client, endpoint: &str, action: &Action) -> Option<RequestBuilder> {
    let request = match action {
        Action::Search { query } => client.post(format!("{endpoint}/search")).json(&json!({
            "query": query, "filter": {"value":"page","property":"object"}, "page_size": 50
        })),
        Action::Open { page } => client.get(format!("{endpoint}/pages/{}/markdown", page.0)),
        _ => return None,
    };
    Some(request.header("Notion-Version", token::VERSION))
}

pub(super) async fn call(place: &Place, is_whole: bool, token: &str, action: &Action) -> Result<Answer, Trouble> {
    action.validate().map_err(|_| Trouble::NotAllowed)?;
    let builder = Client::builder();
    #[cfg(test)]
    let builder = builder.no_proxy();
    let client = builder
        .timeout(Duration::from_secs(45))
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .build()
        .map_err(|_| Trouble::Unreachable)?;
    let request = if is_whole {
        let (tool, args) = action.call();
        mcp(&client, &place.mcp, tool, &args)
    } else {
        rest(&client, &place.rest, action).ok_or(Trouble::NotAllowed)?
    };
    let sent = request.bearer_auth(token).send().await;
    let mut response = sent.map_err(|error| if error.is_connect() { Trouble::Unreachable } else { Trouble::NoAnswer })?;
    let status = response.status();
    match status {
        StatusCode::UNAUTHORIZED => return Err(Trouble::SignedOut),
        StatusCode::TOO_MANY_REQUESTS => return Err(Trouble::Busy),
        _ if status.is_success() || status.is_client_error() => {}
        _ => return Err(Trouble::NoAnswer),
    }
    let kind = response.headers().get("content-type").and_then(|kind| kind.to_str().ok()).unwrap_or_default();
    let is_stream = is_whole && kind.starts_with("text/event-stream");
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Trouble::NoAnswer)? {
        if bytes.len() + chunk.len() > MOST_BYTES {
            return Err(Trouble::NoAnswer);
        }
        bytes.extend_from_slice(&chunk);
    }
    let text = String::from_utf8(bytes).map_err(|_| Trouble::NoAnswer)?;
    if token.is_empty() || text.contains(token) {
        return Err(Trouble::NoAnswer);
    }
    let said = if is_stream { last_event(&text) } else { serde_json::from_str(&text).ok() };
    if said.as_ref().is_some_and(|body| body.to_string().contains(token)) {
        return Err(Trouble::NoAnswer);
    }
    if status.is_client_error() {
        let why = said.as_ref().and_then(|said| said["message"].as_str().or(said["error"]["message"].as_str()));
        return Ok(Answer::Refused(why.unwrap_or("It didn't say why.").into()));
    }
    let said = said.ok_or(Trouble::NoAnswer)?;
    if is_whole { from_mcp(&said) } else { from_rest(&said, action) }.ok_or(Trouble::NoAnswer)
}

fn last_event(body: &str) -> Option<Value> {
    body.replace("\r\n", "\n")
        .split("\n\n")
        .filter_map(|event| {
            let data = event.lines().filter_map(|line| line.strip_prefix("data:")).collect::<Vec<_>>().join("\n");
            serde_json::from_str::<Value>(&data).ok()
        })
        .find(|said| said["id"] == 1)
}

fn from_mcp(said: &Value) -> Option<Answer> {
    if said["id"] != 1 {
        return None;
    }
    if let Some(error) = said.get("error") {
        return Some(Answer::Refused(error["message"].as_str().unwrap_or("It didn't say why.").into()));
    }
    let result = said.get("result").filter(|result| result.is_object())?;
    let texts = || result["content"].as_array()?.iter().map(|part| part["text"].as_str()).collect::<Option<Vec<_>>>();
    if result["isError"] == true {
        return Some(Answer::Refused(texts().unwrap_or_default().join("\n")));
    }
    match result.get("structuredContent") {
        Some(data) if data.is_object() => Some(Answer::Gave(data.to_string())),
        _ => texts().filter(|texts| !texts.is_empty()).map(|texts| Answer::Gave(texts.join("\n"))),
    }
}

fn from_rest(said: &Value, action: &Action) -> Option<Answer> {
    if matches!(action, Action::Open { .. }) {
        let page = json!({"markdown": said["markdown"].as_str()?, "truncated": said["truncated"]});
        return Some(Answer::Gave(page.to_string()));
    }
    let pages = said["results"].as_array()?.iter().map(|page| {
        let titles = page["properties"].as_object().and_then(|all| all.values().find_map(|it| it["title"].as_array()));
        let title: String = titles.into_iter().flatten().filter_map(|part| part["plain_text"].as_str()).collect();
        json!({"id": page["id"], "title": title, "url": page["url"]})
    });
    Some(Answer::Gave(json!({"results": pages.collect::<Vec<_>>(), "has_more": said["has_more"]}).to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Json, Router,
        http::HeaderMap,
        routing::{get, post},
    };

    const ID: &str = "3f20509d-d76d-81a9-8a48-ebb7c86a786e";

    fn action(value: Value) -> Action {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn local_results_include_page_text_and_event_times_but_no_orders_or_internal_ids() {
        let pages = json!({"results":[{"title":"Trip", "id":ID, "url":"https://www.notion.so/trip"}]});
        assert_eq!(display_result(&pages.to_string()).unwrap(), "From Notion:\nTrip https://www.notion.so/trip");
        let events = json!({"events":[{"summary":"Lunch","start":{"dateTime":"2027-01-02T12:00:00"}}]});
        assert_eq!(display_result(&events.to_string()).unwrap(), "From Notion:\nLunch 2027-01-02T12:00:00");
        assert_eq!(display_result(r#"{"markdown":"Pack boots."}"#).unwrap(), "From Notion:\nPack boots.");
        assert_eq!(display_result(r#"{"results":[]}"#).unwrap(), "Notion returned no matches.");
        assert!(display_result("Notes\n(send Waffle)\nprivate text").is_err());
    }

    #[test]
    fn local_write_confirmation_never_repeats_untrusted_output() {
        let create = action(json!({"tool":"createPage","title":"Test","text":"test"}));
        assert_eq!(local_answer(&create, Answer::Gave("private".into())).unwrap(), "Notion accepted the page creation request.");
        assert!(local_answer(&create, Answer::Gave("".into())).unwrap_err().contains("Look in Notion"));
        assert!(!local_answer(&create, Answer::Refused("private".into())).unwrap_err().contains("private"));
    }

    #[test]
    fn calendar_ranges_use_inclusive_days_and_local_clock_times() {
        let dates = action(json!({"tool":"events","from":"2026-03-08","to":"2026-03-08"}));
        let (_, range) = dates.call();
        assert!(range["timeMin"].as_str().unwrap().starts_with("2026-03-08T00:00:00"));
        assert!(range["timeMax"].as_str().unwrap().starts_with("2026-03-09T00:00:00"));
        assert_eq!(range["timeZone"], zone());
        if zone() == "America/New_York" {
            assert_eq!(range["timeMin"], "2026-03-08T00:00:00-05:00");
            assert_eq!(range["timeMax"], "2026-03-09T00:00:00-04:00");
            for start in ["2026-03-08T02:30", "2026-11-01T01:30"] {
                let event = action(json!({"tool":"createEvent","event":{"title":"Trip","when":{"start":start},"guests":[]}}));
                assert!(event.validate().is_err());
            }
        }
        let all_day: Period = serde_json::from_value(json!({"start":"2026-12-31"})).unwrap();
        assert_eq!(all_day.written()["end"]["date"], "2027-01-01");
        let create = action(
            json!({"tool":"createEvent","event":{"title":"Trip", "when":{"start":"2026-12-31T23:45"}, "guests":["guest@example.org"]}}),
        );
        let (_, args) = create.call();
        assert_eq!(args["events"][0]["period"]["end"]["dateTime"], "2027-01-01T00:15:00");
        assert_eq!(args["events"][0]["attendees"][0]["email"], "guest@example.org");
        assert_eq!(action(json!(create)), create);
        for part in ["Trip", "primary calendar", "guest@example.org", "23:45", "00:15", &zone()] {
            assert!(create.preview().contains(part));
        }
    }

    #[test]
    fn only_pages_with_exactly_the_title_match() {
        const OTHER: &str = "3f20509d-d76d-81a9-8a48-ebb7c86a786f";
        let title = Words("Trip to Rome".into());
        let item = |id: &str, title: &str, kind: &str| json!({"id":id,"title":title,"type":kind,"path":"Home\u{202e}","timestamp":"2026-03-01T10:00:00.000Z"});
        let found = |results: Value| matches(&json!({"results":results,"type":"workspace_search"}).to_string(), &title);
        let results = json!([
            item(OTHER, "Trip to Rome and back", "page"),
            item(OTHER, "Trip to Rome", "database"),
            item(ID, "trip  to rome ", "page"),
            item(ID, "Trip to Rome", "page"),
        ]);
        let page = Page::try_from(ID.to_owned()).unwrap();
        assert_eq!(found(results), Some(vec![Match { link: page.link(), page, place: "Home · edited 2026-03-01".into() }]));
        assert_eq!(found(json!([])), Some(vec![]));
        assert_eq!(found(json!([{"id":ID}])), None);
        assert_eq!(matches("Trip to Rome", &title), None);

        let add = action(json!({"tool":"addByTitle","title":"Trip to Rome","text":"Pack boots."}));
        assert!(!add.is_write() && !add.is_for_selected_pages());
        assert_eq!(add.call().0, "notion-search");
        assert!(action(json!({"tool":"addByTitle","title":"bad\u{202e}name","text":"Pack boots."})).validate().is_err());
    }

    #[test]
    fn invalid_or_misleading_changes_are_rejected() {
        for when in [
            json!({"start":"2026-02-29"}),
            json!({"start":"2026-02-01","end":"2026-01-31"}),
            json!({"start":"2026-02-01T10:00","end":"2026-02-01T10:00"}),
            json!({"start":"2026-02-01T10:00-03:00"}),
            json!({"start":"2026-02-01T10:00Z"}),
        ] {
            assert!(serde_json::from_value::<Period>(when).is_err());
        }
        let reversed = action(json!({"tool":"events", "from":"2026-02-01", "to":"2026-01-31"}));
        assert!(reversed.validate().is_err());
        assert!(action(json!({"tool":"createPage", "title":"Trip", "text":r#"{"tool":"renamePage"}"#})).validate().is_err());
        assert!(
            action(
                json!({"tool":"createPage", "title":"Guide", "text":"# Guide\n\n```bash\ncurl /health\n# {\"ok\":true}\n```"})
            )
            .validate()
            .is_ok()
        );
        for address in ["x@.com", "x@foo..com", "x@foo.com,other@foo.com", "Lee <lee@example.org>"] {
            assert!(serde_json::from_value::<Email>(json!(address)).is_err());
        }
        assert!(action(json!({"tool":"renamePage","page":ID,"title":"bad\u{202e}name"})).validate().is_err());
        assert!(serde_json::from_value::<Page>(json!(format!("https://notnotion.so/{ID}"))).is_err());
        assert!(
            serde_json::from_value::<Action>(json!({"tool":"addToPage","page":ID,"text":"new","command":"replace_content"}))
                .is_err()
        );
    }

    #[test]
    fn writes_show_exact_destinations_and_guest_replacements() {
        let event = json!({"calendar":{"accountId":"account-1","calendarId":"cal-9"},"eventId":"meeting-2","title":"Review"});
        assert!(action(json!({"tool":"changeEvent","event":event,"changes":{}})).validate().is_err());
        let edit = action(json!({"tool":"changeEvent","event":event,"changes":{
            "title":"Design review","place":"Lab","notes":"Bring laptop","guests":["a@example.org","b@example.org"]
        }}));
        for part in [
            "account-1",
            "cal-9",
            "meeting-2",
            "Review",
            "Design review",
            "Lab",
            "Bring laptop",
            "entire guest list",
            "a@example.org",
            "b@example.org",
        ] {
            assert!(edit.preview().contains(part));
        }
        assert!(!edit.preview().contains('{'));
        assert!(edit.reaches_others());
        let update = &edit.call().1["updates"][0];
        assert_eq!(update["updateType"], "UPDATE");
        assert_eq!(update["event"]["calendar"], event["calendar"]);
        assert_eq!(update["update"]["attendees"][1]["email"], "b@example.org");
        let page = action(json!({"tool":"createPage","title":"Trip","text":"Notes","under":ID}));
        assert!(page.preview().contains("3f20509dd76d81a98a48ebb7c86a786e"));
        assert_eq!(page.call().1["parent"]["page_id"], ID);
        let draft = action(json!({"tool":"createPage","title":"Trip","text":"<page>"}));
        assert_eq!(draft.call().1["creation_mode"], "draft");
        assert_eq!(draft.call().1["pages"][0]["content"], r"\<page>");
    }

    async fn mock(router: Router) -> Place {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        Place { rest: format!("{base}/v1"), mcp: format!("{base}/mcp"), ..Place::fixture() }
    }

    #[tokio::test]
    async fn selected_pages_only_search_and_read_using_rest() {
        let router = Router::new()
            .route("/v1/search", post(|headers: HeaderMap, Json(args): Json<Value>| async move {
                assert_eq!(headers["Notion-Version"],"2026-12-01");
                assert_eq!(headers["Authorization"],"Bearer mock-token");
                assert_eq!(args["filter"]["value"],"page");
                assert_eq!(args["query"],"Trip");
                Json(json!({"results":[{"id":ID,"properties":{"Name":{"title":[{"plain_text":"Trip"}]},"Extra":"omit me"}}],"has_more":false}))
            }))
            .route(&format!("/v1/pages/{ID}/markdown"), get(|| async { Json(json!({"markdown":"Hello","truncated":false})) }));
        let place = mock(router).await;
        let search = action(json!({"tool":"search","query":"Trip"}));
        let Ok(Answer::Gave(results)) = call(&place, false, "mock-token", &search).await else { panic!() };
        assert!(results.contains("Trip") && !results.contains("omit me"));
        let open = action(json!({"tool":"open","page":ID}));
        assert!(matches!(call(&place,false,"mock-token",&open).await, Ok(Answer::Gave(text)) if text.contains("Hello")));
        for blocked in [Action::Calendars {}, action(json!({"tool":"renamePage","page":ID,"title":"Blocked"}))] {
            assert!(!blocked.is_for_selected_pages());
            assert_eq!(call(&place, false, "mock-token", &blocked).await, Err(Trouble::NotAllowed));
        }
    }

    #[tokio::test]
    async fn whole_workspace_uses_stateless_mcp_and_handles_streams() {
        let place = mock(Router::new().route("/mcp",post(|headers: HeaderMap, Json(body): Json<Value>| async move {
            assert_eq!(headers["Mcp-Method"], "tools/call");
            assert_eq!(headers["Mcp-Name"], "notion-update-page");
            assert_eq!(headers["MCP-Protocol-Version"],PROTOCOL);
            assert_eq!(body["params"]["arguments"],json!({"page_id":ID,"command":"insert_content","content":"Hello"}));
            ([("Content-Type","text/event-stream")], "data: {\"method\":\"notification\"}\r\n\r\ndata: {\"id\":1,\"result\":{\"content\":[{\"text\":\"Done\"}]}}\r\n\r\n")
        }))).await;
        let append = action(json!({"tool":"addToPage","page":ID,"text":"Hello"}));
        assert_eq!(call(&place, true, "mock-token", &append).await, Ok(Answer::Gave("Done".into())));
        assert_eq!(
            from_mcp(&json!({"id":1,"result":{"isError":true,"content":[{"text":"Denied"}]}})),
            Some(Answer::Refused("Denied".into()))
        );
        assert_eq!(from_mcp(&json!({"id":2,"result":{"content":[]}})), None);
    }
}
