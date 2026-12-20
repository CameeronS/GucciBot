use jiff::{Span, Timestamp, tz::TimeZone};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub enum Weekday {
    Sunday,
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
}

impl Weekday {
    pub fn parse(name: &str) -> Option<Self> {
        use Weekday::*;
        [Sunday, Monday, Tuesday, Wednesday, Thursday, Friday, Saturday]
            .into_iter()
            .find(|day| name.eq_ignore_ascii_case(&format!("{day:?}")))
    }

    fn next(self, now: i64, zone: TimeZone) -> Result<i64, jiff::Error> {
        let local = Timestamp::from_millisecond(now)?.to_zoned_datetime(zone.clone());
        let mut days = (self as i8 - local.weekday().to_sunday_zero_offset()).rem_euclid(7);
        if days == 0 && local.hour() >= 9 {
            days = 7;
        }
        let date = local.date().checked_add(Span::new().days(days))?;
        Ok(date.at(9, 0, 0, 0).to_zoned_datetime(zone)?.timestamp().as_millisecond())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    Activity,
    Watched,
    PullRequests,
    Usage,
    Task(String),
}

/// What a task may do with the threads in T3 Code. The user confirms it with the task.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Threads {
    #[default]
    None,
    Read,
    /// Also tell ones that stopped with an error to go on.
    Continue,
}

impl Threads {
    fn is_none(&self) -> bool {
        *self == Self::None
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct RoundAccess {
    pub computer: Option<crate::permissions::Computer>,
    pub publish: bool,
    pub skip_approval: bool,
    pub folder: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Round {
    #[serde(default)]
    pub access: RoundAccess,
    pub id: String,
    pub name: String,
    pub source: Source,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runner: Option<String>,
    #[serde(default, skip_serializing_if = "Threads::is_none")]
    pub threads: Threads,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault: Option<crate::vault::Grant>,
    pub minutes: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weekday: Option<Weekday>,
    pub next: i64,
    pub paused: bool,
    pub last: Option<i64>,
    pub result: String,
    pub failures: u8,
    #[serde(default)]
    pub runs: Vec<String>,
}

impl Round {
    pub fn new(name: &str, source: Source, minutes: u32, now: i64) -> Option<Self> {
        let name = name.trim();
        if !(1..=60).contains(&name.chars().count()) || name.contains(char::is_control) || !(1..=10080).contains(&minutes) {
            return None;
        }
        let source = match source {
            Source::Task(text) => {
                let task = text.trim();
                if !(1..=4000).contains(&task.chars().count()) || task.contains('\0') {
                    return None;
                }
                Source::Task(task.to_owned())
            }
            check => check,
        };
        Some(Self {
            access: RoundAccess::default(),
            id: Uuid::new_v4().to_string(),
            name: name.into(),
            source,
            runner: None,
            threads: Threads::None,
            vault: None,
            minutes,
            weekday: None,
            next: now + i64::from(minutes) * 60000,
            paused: false,
            last: None,
            result: String::new(),
            failures: 0,
            runs: vec![],
        })
    }

    pub fn schedule_weekly(&mut self, day: Weekday, now: i64) {
        self.minutes = 7 * 1440;
        self.weekday = Some(day);
        self.next = self.next_after(now);
    }

    fn next_after(&self, now: i64) -> i64 {
        match self.weekday {
            Some(day) => day.next(now, TimeZone::system()).unwrap_or(i64::MAX),
            None => now + i64::from(self.minutes) * 60000,
        }
    }

    pub fn due(&self, now: i64) -> bool {
        !self.paused && now >= self.next
    }

    pub fn pause(&mut self, paused: bool, now: i64) {
        if self.paused && !paused {
            self.next = self.next_after(now);
            self.failures = 0;
        }
        self.paused = paused;
    }

    pub fn advance(&mut self, now: i64) {
        if self.next <= now {
            if self.weekday.is_some() {
                self.next = self.next_after(now);
                return;
            }
            let period = i64::from(self.minutes.max(1)) * 60000;
            self.next = now + period - (now.saturating_sub(self.next) % period);
        }
    }

    pub fn finish(&mut self, now: i64, report: Result<(String, Vec<String>, bool), &'static str>) -> bool {
        self.advance(now);
        let announce = match report {
            Ok((text, runs, problem)) => {
                let announce = if self.source == Source::Usage {
                    runs.iter().any(|key| !self.runs.contains(key))
                } else if self.last.is_some() {
                    self.result != text || self.runs != runs
                } else {
                    problem
                };
                self.failures = 0;
                self.result = text;
                self.runs = runs;
                announce
            }
            Err(error) => {
                self.failures = self.failures.saturating_add(1);
                self.result = error.into();
                if self.failures >= 3 {
                    self.paused = true;
                    self.result.push_str(" Paused after three failures.");
                }
                self.failures == 1 || self.failures == 3
            }
        };
        self.last = Some(now);
        announce
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sundays_keep_local_time_across_daylight_saving_and_skip_missed_slots() {
        let zone = TimeZone::get("America/New_York").unwrap();
        let ms = |s: &str| s.parse::<Timestamp>().unwrap().as_millisecond();
        let next = |s| Weekday::Sunday.next(ms(s), zone.clone()).unwrap();
        assert_eq!(next("2026-03-01T13:59:59Z"), ms("2026-03-01T14:00:00Z"));
        assert_eq!(next("2026-03-01T14:00:00Z"), ms("2026-03-08T13:00:00Z"));
        assert_eq!(next("2026-10-28T15:00:00Z"), ms("2026-11-01T14:00:00Z"));
    }

    #[test]
    fn weekly_round_survives_restart_manual_runs_and_pause() {
        let mut round = Round::new("Audit", Source::Task("/audit".into()), 10080, 0).unwrap();
        round.schedule_weekly(Weekday::Sunday, 0);
        let mut round: Round = serde_json::from_str(&serde_json::to_string(&round).unwrap()).unwrap();
        let first = round.next;
        round.advance(first - 1);
        assert_eq!(round.next, first);
        round.advance(first + 20 * 86400000);
        assert!(round.next > first + 20 * 86400000);
        round.pause(true, first);
        round.pause(false, first + 60000);
        assert_eq!(round.next, Weekday::Sunday.next(first, TimeZone::system()).unwrap());
    }

    #[test]
    fn usage_alerts_only_when_a_limit_becomes_low() {
        let mut r = Round::new("Limits", Source::Usage, 10, 0).unwrap();
        let check = |text: &str, low: &[&str]| Ok((text.into(), low.iter().map(|s| s.to_string()).collect(), false));
        assert!(r.finish(1, check("10% left", &["session"])));
        let mut r: Round = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert!(!r.finish(2, check("9% left", &["session"])));
        assert_eq!(r.result, "9% left");
        assert!(r.finish(3, check("both low", &["weekly", "session"])));
        assert!(!r.finish(4, check("one low", &["weekly"])));
        assert!(!r.finish(5, check("all clear", &[])));
        assert!(r.finish(6, check("10% left", &["weekly"])));
    }
    #[test]
    fn one_catch_up_and_manual_runs_keep_the_cadence() {
        let mut r = Round::new("Sweep", Source::Activity, 2, 0).unwrap();
        let report = || Ok(("Idle".into(), vec!["first".into()], false));
        assert!(r.due(601000));
        assert!(!r.finish(601000, report()));
        assert!(!r.due(601000));
        assert_eq!(r.next, 720000);
        assert!(!r.finish(605000, report()));
        assert_eq!(r.next, 720000);
        assert!(r.finish(610000, Ok(("Idle".into(), vec!["second".into()], false))));
    }
    #[test]
    fn pause_survives_restart_and_manual_check() {
        let mut r = Round::new("Sweep", Source::Watched, 1, 0).unwrap();
        for now in [60000, 120000, 180000] {
            r.finish(now, Err("Unavailable."));
        }
        let mut r: Round = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert!(!r.due(300000));
        r.finish(300000, Ok(("None".into(), vec![], false)));
        assert!(r.paused);
        r.pause(false, 400000);
        assert!(r.due(460000));
        assert!(Round::new(" ", Source::Activity, 1, 0).is_none());
        assert!(Round::new("a", Source::Activity, 0, 0).is_none());
    }
}
