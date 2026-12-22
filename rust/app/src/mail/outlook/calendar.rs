use jiff::{
    ZonedDateTime,
    civil::{Date, DateTime},
    tz::TimeZone,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::letter::{Body, Person, or_nothing};
use crate::mail::{
    event::{Appointment, Days, NewEvent, When, last_day, written as time},
    hush,
    letter::one_line,
};

/// How many people to name for one event.
const MOST_PEOPLE: usize = 5;

/// What's on the calendar.
pub struct Agenda {
    /// Each with its notes.
    pub events: Vec<(Appointment, String)>,
    /// There are more than these.
    pub has_more: bool,
}

hush!(Agenda);

/// An event as Graph has it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Happening {
    id: String,
    #[serde(default, deserialize_with = "or_nothing")]
    subject: String,
    start: Moment,
    end: Moment,
    #[serde(default, deserialize_with = "or_nothing")]
    is_all_day: bool,
    #[serde(default, deserialize_with = "or_nothing")]
    is_cancelled: bool,
    #[serde(default, deserialize_with = "or_nothing")]
    location: Location,
    organizer: Option<Person>,
    #[serde(default, deserialize_with = "or_nothing")]
    attendees: Vec<Person>,
    #[serde(default, deserialize_with = "or_nothing")]
    body: Body,
}

/// In UTC, as nothing else was asked for.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Moment {
    date_time: DateTime,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Location {
    #[serde(deserialize_with = "or_nothing")]
    display_name: String,
}

impl Agenda {
    pub fn new(found: Vec<Happening>, has_more: bool, days: Days, me: &str) -> Self {
        let events = found.into_iter().filter(|it| !it.is_cancelled).filter_map(|it| it.shown(days, me)).collect();
        Self { events, has_more }
    }
}

impl Moment {
    fn here(&self) -> Option<ZonedDateTime> {
        Some(self.date_time.to_zoned_datetime(TimeZone::UTC).ok()?.with_time_zone(TimeZone::system()))
    }
}

impl Happening {
    fn shown(self, days: Days, me: &str) -> Option<(Appointment, String)> {
        let (start, end) = if self.is_all_day {
            // It has no time zone, and starts and ends at midnight.
            let first = self.start.date_time.date();
            let last = last_day(first, self.end.date_time.date());
            // A day here isn't a day in UTC, so Microsoft also finds the one next to it.
            if last < days.first || first > days.last {
                return None;
            }
            (first.to_string(), last.to_string())
        } else {
            (time(&self.start.here()?), time(&self.end.here()?))
        };
        let organizer = self.organizer.as_ref().filter(|it| !it.is(me));
        let is_organizer = |it: &Person| organizer.is_some_and(|by| by.written() == it.written());
        let others = self.attendees.iter().filter(|it| !it.is(me) && !is_organizer(it));
        let people: Vec<String> = organizer.into_iter().chain(others).map(Person::written).filter(|it| !it.is_empty()).collect();
        let mut who = people.iter().take(MOST_PEOPLE).map(String::as_str).collect::<Vec<_>>().join(", ");
        if people.len() > MOST_PEOPLE {
            who += &format!(" and {} more", people.len() - MOST_PEOPLE);
        }
        let notes = self.body.text();
        let shown = Appointment {
            id: self.id,
            title: one_line(&self.subject),
            start,
            end,
            is_all_day: self.is_all_day,
            place: one_line(&self.location.display_name),
            who,
        };
        Some((shown, notes))
    }
}

/// An event as Graph takes it, in its own time zone or in UTC. The computer's may be another one by the time the user
/// clicks, and the event is still at the times on its card.
pub fn written(event: &NewEvent, is_in_zone: bool) -> String {
    let at = |time: DateTime, zone: &str| json!({"dateTime": time.strftime("%Y-%m-%dT%H:%M:%S").to_string(), "timeZone": zone});
    let (start, end) = match event.when() {
        When::Days(first, last) => {
            let here = TimeZone::system();
            let zone = here.iana_name().filter(|_| is_in_zone);
            let midnight = |day: Date| at(day.to_datetime(jiff::civil::Time::midnight()), zone.unwrap_or("UTC"));
            // It ends when the day after starts.
            (midnight(*first), midnight(last.tomorrow().unwrap_or(*last)))
        }
        When::Times(start, end) => {
            let moment = |time: &ZonedDateTime| match time.time_zone().iana_name().filter(|_| is_in_zone) {
                Some(zone) => at(time.datetime(), zone),
                None => at(time.with_time_zone(TimeZone::UTC).datetime(), "UTC"),
            };
            (moment(start), moment(end))
        }
    };
    let guests = event.guests().iter().map(|it| json!({"emailAddress": {"address": it}, "type": "required"}));
    let mut event = json!({
        "subject": event.title(),
        "start": start,
        "end": end,
        "isAllDay": event.is_all_day(),
        "attendees": guests.collect::<Value>(),
        "body": {"contentType": "text", "content": event.notes()},
        "location": {"displayName": event.place()},
        "transactionId": event.id(),
    });
    if event["location"]["displayName"] == "" {
        event.as_object_mut().expect("it's an object").remove("location");
    }
    event.to_string()
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    #[test]
    fn an_event_keeps_the_time_on_its_card_when_the_computer_moves_to_another_zone() {
        let made = NewEvent::new("2026-12-24 14:00 to 2026-12-24 15:00", "Lunch", "", &[], "").unwrap();
        for (zone, utc) in [("Asia/Tokyo", "2026-12-24T05:00:00"), ("America/New_York", "2026-12-24T19:00:00")] {
            let event = made.clone().made_in(zone);
            let start = |is_in_zone| serde_json::from_str::<Value>(&written(&event, is_in_zone)).unwrap()["start"].clone();
            assert_eq!(start(true), json!({"dateTime": "2026-12-24T14:00:00", "timeZone": zone}));
            assert_eq!(start(false), json!({"dateTime": utc, "timeZone": "UTC"}));
        }
    }
}
