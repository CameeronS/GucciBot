use jiff::{
    Span, Timestamp, ZonedDateTime,
    civil::{Date, DateTime, Time},
    tz::TimeZone,
};
use serde::Serialize;
use uuid::Uuid;

use super::{draft::address, hush, letter::visible};

const MOST_DAYS: i32 = 62;
const MOST_GUESTS: usize = 20;
const MOST_NOTES: usize = 20 * 1024;

/// What a list of events shows of one. Someone else may have written it, so it's treated like mail.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Appointment {
    pub id: String,
    pub title: String,
    /// With the offset of this computer's time zone, or the first and the last day when it's all day.
    pub start: String,
    pub end: String,
    pub is_all_day: bool,
    pub place: String,
    /// Who else is in it.
    pub who: String,
}

hush!(Appointment, NewEvent);

/// The days to look at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Days {
    pub first: Date,
    pub last: Date,
}

impl Days {
    /// Reads `2026-12-24` or `2026-12-24 to 2026-12-31`.
    pub fn read(text: &str) -> Result<Self, &'static str> {
        const UNREADABLE: &str = "Give the days as dates, such as 2026-12-24 to 2026-12-31.";
        let (first, last) = text.split_once(" to ").unwrap_or((text, text));
        let days = Self { first: date(first).ok_or(UNREADABLE)?, last: date(last).ok_or(UNREADABLE)? };
        let count = days.first.until(days.last).map_or(MOST_DAYS, |it| it.get_days()) + 1;
        match count {
            ..1 => Err("The last day has to come after the first."),
            1..=MOST_DAYS => Ok(days),
            _ => Err("The app looks at 62 days at most. Ask for fewer."),
        }
    }

    /// From the start of the first day to the end of the last one here.
    pub fn times(self) -> Option<(Timestamp, Timestamp)> {
        let start = |date: Date| Some(date.to_zoned_datetime(TimeZone::system()).ok()?.timestamp());
        Some((start(self.first)?, start(self.last.tomorrow().ok()?)?))
    }
}

impl std::fmt::Display for Days {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let Self { first, last } = self;
        if first == last { write!(f, "{first}") } else { write!(f, "{first} to {last}") }
    }
}

/// Only a whole date, as jiff also takes the one in a date with a time.
fn date(text: &str) -> Option<Date> {
    let text = text.trim();
    if text.len() == 10 { text.parse().ok() } else { None }
}

/// An event to add. Nothing can change it once it's made, so what the user approves is what's added.
#[derive(Clone, PartialEq, Eq)]
pub struct NewEvent {
    title: String,
    when: When,
    place: String,
    guests: Vec<String>,
    notes: String,
    /// The same however often it's asked for, so the calendar gets it once.
    id: String,
}

#[derive(Clone, PartialEq, Eq)]
pub enum When {
    /// The first and the last.
    Days(Date, Date),
    Times(ZonedDateTime, ZonedDateTime),
}

impl When {
    /// Reads `2026-12-24 14:00 to 2026-12-24 15:00`, where the second date can be left out, or two dates for whole days.
    fn read(text: &str) -> Result<Self, &'static str> {
        const UNREADABLE: &str =
            "Give the start and the end such as 2026-12-24 14:00 to 2026-12-24 15:00, or as two dates for whole days.";
        let (start, end) = text.split_once(" to ").ok_or(UNREADABLE)?;
        if let (Some(first), Some(last)) = (date(start), date(end)) {
            return if first <= last { Ok(Self::Days(first, last)) } else { Err("The event ends before it starts.") };
        }
        let whole = |text: &str| text.trim().parse::<DateTime>().ok().filter(|_| date(text).is_none());
        let start = whole(start).ok_or(UNREADABLE)?;
        let same_day = |text: &str| Some(start.date().to_datetime(text.trim().parse::<Time>().ok()?));
        let end = whole(end).or_else(|| same_day(end).filter(|_| date(end).is_none())).ok_or(UNREADABLE)?;
        let here = |time: DateTime| time.to_zoned_datetime(TimeZone::system()).map_err(|_| UNREADABLE);
        let (start, end) = (here(start)?, here(end)?);
        if start < end { Ok(Self::Times(start, end)) } else { Err("The event has to end after it starts.") }
    }
}

impl NewEvent {
    /// `guests` takes bare addresses only.
    pub fn new(when: &str, title: &str, place: &str, guests: &[String], notes: &str) -> Result<Self, &'static str> {
        let when = When::read(when)?;
        let (title, place) = (title.trim(), place.trim());
        if title.is_empty() {
            return Err("The event needs a title.");
        }
        if [title, place].iter().any(|it| it.chars().any(char::is_control) || it.chars().count() > 250) {
            return Err("The title and the place have to be one line of at most 250 characters each.");
        }
        let notes = notes.replace("\r\n", "\n").replace('\r', "\n").trim().to_string();
        if [title, place, &notes].iter().any(|it| visible(it) != **it) {
            return Err("The event has invisible characters. Write it without them.");
        }
        if notes.len() > MOST_NOTES {
            return Err("The notes are too long. Keep them under 20 KB.");
        }
        let mut people: Vec<String> = vec![];
        for person in guests {
            let person = address(person.trim()).ok_or("Give each guest as a bare address, such as name@example.com.")?;
            if !people.iter().any(|it| it.eq_ignore_ascii_case(person)) {
                people.push(person.into());
            }
        }
        if people.len() > MOST_GUESTS {
            return Err("An event can have at most 20 guests here.");
        }
        Ok(Self { title: title.into(), when, place: place.into(), guests: people, notes, id: Uuid::new_v4().to_string() })
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn when(&self) -> &When {
        &self.when
    }

    pub fn is_all_day(&self) -> bool {
        matches!(self.when, When::Days(..))
    }

    /// The start and the end as an [`Appointment`] has them.
    pub fn times(&self) -> (String, String) {
        match &self.when {
            When::Days(first, last) => (first.to_string(), last.to_string()),
            When::Times(start, end) => (written(start), written(end)),
        }
    }

    pub fn place(&self) -> &str {
        &self.place
    }

    pub fn guests(&self) -> &[String] {
        &self.guests
    }

    pub fn notes(&self) -> &str {
        &self.notes
    }

    pub(super) fn id(&self) -> &str {
        &self.id
    }

    /// The same at the same times of day, as if it was made on a computer in this time zone.
    #[cfg(test)]
    pub(super) fn made_in(mut self, zone: &str) -> Self {
        if let When::Times(start, end) = &mut self.when {
            for time in [start, end] {
                *time = time.datetime().in_tz(zone).unwrap();
            }
        }
        self
    }
}

/// RFC 3339, without the name of the time zone that jiff would add.
pub(super) fn written(time: &ZonedDateTime) -> String {
    time.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string()
}

/// The last day of something that ends at the start of `end`.
pub(super) fn last_day(first: Date, end: Date) -> Date {
    end.checked_sub(Span::new().days(1)).map_or(first, |last| last.max(first))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_are_dates_and_not_too_many() {
        let read = |text: &str| Days::read(text).map(|days| days.to_string());
        assert_eq!(read("2026-12-24"), Ok("2026-12-24".into()));
        assert_eq!(read("2026-12-24 to 2026-12-24"), Ok("2026-12-24".into()));
        assert_eq!(read(" 2026-12-24 to 2027-01-02"), Ok("2026-12-24 to 2027-01-02".into()));
        assert!(read("2026-12-01 to 2027-01-31").is_ok(), "62 days");
        for wrong in [
            "",
            "tomorrow",
            "2026-02-30",
            "2026-12-24 14:00",
            "2026-12-24 to",
            "2026-12-24 to 2026-12-23",
            "2026-12-01 to 2027-02-01",
            "0001-01-01 to 9999-12-31",
            "2026-12-24&$filter=a",
        ] {
            assert!(read(wrong).is_err(), "{wrong}");
        }
        let (start, end) = Days::read("2026-12-24 to 2026-12-25").unwrap().times().unwrap();
        assert_eq!(end.duration_since(start).as_hours(), 48);
    }

    #[test]
    fn an_event_only_takes_what_the_user_can_see() {
        let when = "2026-12-24 14:00 to 2026-12-24 15:30";
        let guests = [" ann@example.com", "Ann@Example.com", "bob@example.com"].map(String::from);
        let event = NewEvent::new(when, " Lunch ", "Canal", &guests, "Bring\r\nhats\n").unwrap();
        assert_eq!((event.title(), event.place(), event.notes()), ("Lunch", "Canal", "Bring\nhats"));
        assert_eq!(event.guests(), ["ann@example.com", "bob@example.com"]);
        let (start, end) = event.times();
        assert!(start.starts_with("2026-12-24T14:00:00") && end.starts_with("2026-12-24T15:30:00"), "{start} {end}");
        assert!(start.parse::<Timestamp>().is_ok() && !event.is_all_day());
        let short = NewEvent::new("2026-12-24 14:00 to 15:30", "Lunch", "", &[], "").unwrap();
        assert_eq!(short.times(), (start, end));
        let trip = NewEvent::new("2026-12-24 to 2026-12-26", "Trip", "", &[], "").unwrap();
        assert_eq!((trip.times(), trip.is_all_day()), (("2026-12-24".into(), "2026-12-26".into()), true));

        for wrong in [
            "",
            "2026-12-24",
            "2026-12-24 14:00",
            "2026-12-24 14:00 to 13:00",
            "2026-12-24 14:00 to 2026-12-24",
            "2026-12-24 to 2026-12-24 15:00",
            "2026-12-24 15:00 to 2026-12-24 14:00",
            "2026-12-24 15:00 to 2026-12-24 15:00",
            "2026-12-24 to 2026-12-23",
            "2026-12-24 25:00 to 2026-12-25 14:00",
        ] {
            assert!(NewEvent::new(wrong, "Lunch", "", &[], "").is_err(), "{wrong}");
        }
        let long = "a".repeat(251);
        for (title, place, guest, notes) in [
            ("", "", "", ""),
            ("a\nb", "", "", ""),
            (&*long, "", "", ""),
            ("a\u{202e}", "", "", ""),
            ("a", "b\nc", "", ""),
            ("a", "", "Ann", ""),
            ("a", "", "Ann <ann@example.com>", ""),
            ("a", "", "", "b\u{200b}c"),
        ] {
            let guests: Vec<String> = [guest].iter().filter(|it| !it.is_empty()).map(|it| (*it).into()).collect();
            assert!(NewEvent::new(when, title, place, &guests, notes).is_err(), "{title:?} {place:?} {guest:?} {notes:?}");
        }
        assert!(!format!("{event:?}").contains("Lunch"));
    }
}
