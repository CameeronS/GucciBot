use crate::activity::{Status, Step};
use jiff::{
    Span, Timestamp,
    civil::Time,
    tz::{AmbiguousOffset, TimeZone},
};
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

    fn at_nine(self) -> Schedule {
        Schedule::Weekly { weekday: self, hour: 9, minute: 0 }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Schedule {
    Hourly { minute: i8 },
    Daily { hour: i8, minute: i8 },
    Weekly { weekday: Weekday, hour: i8, minute: i8 },
}

impl Schedule {
    fn minutes(self) -> u32 {
        match self {
            Self::Hourly { .. } => 60,
            Self::Daily { .. } => 1440,
            Self::Weekly { .. } => 10080,
        }
    }

    fn next(self, now: i64, zone: TimeZone) -> Result<i64, jiff::Error> {
        let local = zone.to_datetime(Timestamp::from_millisecond(now)?);
        let (date, hour, minute) = match self {
            Self::Hourly { minute } => (local.date(), local.hour(), minute),
            Self::Daily { hour, minute } => (local.date(), hour, minute),
            Self::Weekly { weekday, hour, minute } => {
                let days = (weekday as i8 - local.weekday().to_sunday_zero_offset()).rem_euclid(7);
                (local.date().checked_add(Span::new().days(days))?, hour, minute)
            }
        };
        let mut slot = date.to_datetime(Time::new(hour, minute, 0, 0)?);
        loop {
            let candidate = zone.to_ambiguous_timestamp(slot);
            if !matches!(candidate.offset(), AmbiguousOffset::Gap { .. }) {
                let first_occurrence = candidate.earlier()?.as_millisecond();
                if first_occurrence > now {
                    return Ok(first_occurrence);
                }
            }
            slot = slot.checked_add(Span::new().minutes(self.minutes()))?;
        }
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

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RoundMode {
    #[default]
    Bot,
    Project,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RunPlace {
    #[default]
    Chat,
    Thread,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Completed,
    Partial,
    Blocked,
    Failed,
    Cancelled,
    Unverified,
}

pub struct TaskReport {
    pub outcome: Outcome,
    pub text: String,
    pub checkpoint: Option<String>,
    pub quiet: bool,
}

impl TaskReport {
    pub fn new(outcome: Outcome, text: impl Into<String>) -> Self {
        Self { outcome, text: text.into(), checkpoint: None, quiet: false }
    }

    fn explicit_stop(line: &str) -> Option<Outcome> {
        let lower = line.trim().to_ascii_lowercase();
        if lower.starts_with("blocked:") || lower.starts_with("blocked.") {
            Some(Outcome::Blocked)
        } else if lower.starts_with("incomplete:") || lower.starts_with("partial:") {
            Some(Outcome::Partial)
        } else {
            None
        }
    }

    pub fn parse(text: &str) -> Self {
        let text = text.trim();
        let mut lines = text.lines().map(str::trim);
        let status = lines.next().and_then(|line| line.strip_prefix("GUCCIBOT_STATUS:")).map(str::trim);
        if status.is_none() {
            if let Some(stop) = text.lines().find_map(Self::explicit_stop) {
                return Self::new(stop, text);
            }
            if text.is_empty() {
                return Self::new(Outcome::Unverified, format!("Unverified. Check what changed before resuming.\n{text}"));
            }
            return Self::new(Outcome::Completed, text);
        }
        let outcome = match status {
            Some("completed") => Outcome::Completed,
            Some("partial" | "incomplete") => Outcome::Partial,
            Some("blocked") => Outcome::Blocked,
            Some("failed") => Outcome::Failed,
            Some("cancelled") => Outcome::Cancelled,
            _ => Outcome::Unverified,
        };
        let mut checkpoint = None;
        let mut report = vec![];
        let mut invalid = outcome == Outcome::Unverified;
        for (index, line) in lines.enumerate() {
            if let Some(value) = line.strip_prefix("GUCCIBOT_CHECKPOINT:") {
                let value = value.trim();
                if index == 0
                    && matches!(outcome, Outcome::Partial | Outcome::Blocked)
                    && !value.is_empty()
                    && value.chars().count() <= 500
                    && !value.contains(char::is_control)
                {
                    // A blocked run can describe progress, but must never supply a resume point.
                    if outcome == Outcome::Partial {
                        checkpoint = Some(value.to_owned());
                    }
                } else {
                    invalid = true;
                }
            } else {
                invalid |= line.starts_with("GUCCIBOT_STATUS:");
                report.push(line);
            }
        }
        let body = report.join("\n");
        if matches!(outcome, Outcome::Completed | Outcome::Unverified)
            && let Some(stop) = text.lines().find_map(Self::explicit_stop)
        {
            return Self::new(stop, body.as_str());
        }
        if invalid || body.trim().is_empty() {
            return Self::new(Outcome::Unverified, format!("Unverified. Check what changed before resuming.\n{text}"));
        }
        Self { outcome, text: body.trim().into(), checkpoint, quiet: false }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Attempt {
    pub started: i64,
    pub finished: i64,
    pub outcome: Outcome,
    pub report: String,
    pub steps: Vec<Step>,
    #[serde(default)]
    pub diagnostics: Vec<String>,
    pub checkpoint: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct RoundAccess {
    pub mode: RoundMode,
    pub allow_subagents: bool,
    pub web_search: bool,
    pub resume: bool,
    pub retries: u8,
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
    pub schedule: Option<Schedule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weekday: Option<Weekday>,
    pub next: i64,
    pub paused: bool,
    pub last: Option<i64>,
    pub result: String,
    pub failures: u8,
    #[serde(default)]
    pub runs: Vec<String>,
    #[serde(default)]
    pub history: Vec<Attempt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    #[serde(default, rename = "runIn", alias = "run_in")]
    pub run_in: RunPlace,
}

impl Round {
    pub fn new(name: &str, source: Source, minutes: u32, now: i64) -> Option<Self> {
        Self::new_with_schedule(name, source, minutes, None, now)
    }

    pub fn new_with_schedule(name: &str, source: Source, minutes: u32, schedule: Option<Schedule>, now: i64) -> Option<Self> {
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
        let next = match schedule {
            Some(clock) if clock.minutes() == minutes => clock.next(now, TimeZone::system()).ok()?,
            Some(_) => return None,
            None => now + i64::from(minutes) * 60000,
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
            schedule,
            weekday: None,
            next,
            paused: false,
            last: None,
            result: String::new(),
            failures: 0,
            runs: vec![],
            history: vec![],
            thread: None,
            run_in: RunPlace::Chat,
        })
    }

    pub fn schedule_weekly(&mut self, day: Weekday, now: i64) {
        self.minutes = 7 * 1440;
        self.schedule = None;
        self.weekday = Some(day);
        self.next = self.next_after(now);
    }

    pub fn clock_schedule(&self) -> Option<Schedule> {
        self.schedule.or_else(|| self.weekday.map(Weekday::at_nine))
    }

    fn next_after(&self, now: i64) -> i64 {
        match self.clock_schedule() {
            Some(clock) => clock.next(now, TimeZone::system()).unwrap_or(i64::MAX),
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
            if self.clock_schedule().is_some() {
                self.next = self.next_after(now);
                return;
            }
            let period = i64::from(self.minutes.max(1)) * 60000;
            self.next = now + period - (now.saturating_sub(self.next) % period);
        }
    }

    pub fn inherit_history(&mut self, old: &mut Self) {
        self.history = std::mem::take(&mut old.history);
        let same_session = self.source == old.source
            && self.runner == old.runner
            && self.access.folder == old.access.folder
            && self.access.mode == old.access.mode;
        self.thread = if same_session { old.thread.take() } else { None };
        if !same_session
            || self.access.web_search != old.access.web_search
            || self.threads != old.threads
            || self.vault != old.vault
        {
            for attempt in &mut self.history {
                attempt.checkpoint = None;
            }
        }
    }

    pub fn checkpoint(&self) -> Option<&str> {
        let latest = self.history.first()?;
        if self.access.resume && latest.outcome == Outcome::Partial { latest.checkpoint.as_deref() } else { None }
    }

    pub fn record_attempt(
        &mut self, started: i64, finished: i64, outcome: Outcome, mut steps: Vec<Step>, checkpoint: Option<String>,
    ) {
        steps.drain(..steps.len().saturating_sub(50));
        for (index, step) in steps.iter_mut().enumerate() {
            step.run.clear();
            step.id = index.to_string();
            if step.status == Status::Running {
                step.status = if outcome == Outcome::Completed { Status::Unknown } else { Status::Stopped };
            }
        }
        let report = self.result.chars().take(4000).collect();
        self.history.insert(0, Attempt { started, finished, outcome, report, steps, checkpoint, diagnostics: vec![] });
        self.history.truncate(20);
    }

    pub fn finish(&mut self, now: i64, report: Result<(String, Vec<String>, bool), &'static str>) -> bool {
        self.finish_check(now, now, report)
    }

    pub fn finish_check(&mut self, started: i64, now: i64, report: Result<(String, Vec<String>, bool), &'static str>) -> bool {
        self.advance(now);
        let outcome = if report.is_ok() { Outcome::Completed } else { Outcome::Failed };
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
        self.record_attempt(started, now, outcome, vec![], None);
        announce
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(s: &str) -> i64 {
        s.parse::<Timestamp>().unwrap().as_millisecond()
    }

    #[test]
    fn clock_slots_are_strictly_future_in_local_time() {
        let zone = TimeZone::get("Asia/Kathmandu").unwrap();
        let next = |clock: Schedule, s| clock.next(ms(s), zone.clone()).unwrap();
        let hourly = Schedule::Hourly { minute: 5 };
        let daily = Schedule::Daily { hour: 0, minute: 5 };
        let weekly = Schedule::Weekly { weekday: Weekday::Monday, hour: 0, minute: 5 };
        for clock in [hourly, daily, weekly] {
            assert_eq!(next(clock, "2026-03-01T18:19:59.999Z"), ms("2026-03-01T18:20:00Z"));
        }
        assert_eq!(next(hourly, "2026-03-01T18:20:00Z"), ms("2026-03-01T19:20:00Z"));
        assert_eq!(next(daily, "2026-03-01T18:20:00Z"), ms("2026-03-02T18:20:00Z"));
        assert_eq!(next(weekly, "2026-03-01T18:20:00Z"), ms("2026-03-08T18:20:00Z"));
    }

    #[test]
    fn missing_clock_times_are_skipped_and_repeated_times_run_once() {
        let zone = TimeZone::get("America/New_York").unwrap();
        let next = |clock: Schedule, s| clock.next(ms(s), zone.clone()).unwrap();
        let hourly = Schedule::Hourly { minute: 30 };
        let daily = Schedule::Daily { hour: 2, minute: 30 };
        assert_eq!(next(hourly, "2026-03-08T06:30:00Z"), ms("2026-03-08T07:30:00Z"));
        assert_eq!(next(daily, "2026-03-08T06:30:00Z"), ms("2026-03-09T06:30:00Z"));
        let daily = Schedule::Daily { hour: 1, minute: 30 };
        assert_eq!(next(daily, "2026-11-01T05:29:00Z"), ms("2026-11-01T05:30:00Z"));
        assert_eq!(next(daily, "2026-11-01T06:00:00Z"), ms("2026-11-02T06:30:00Z"));
        assert_eq!(next(hourly, "2026-11-01T05:30:00Z"), ms("2026-11-01T07:30:00Z"));
    }

    #[test]
    fn invalid_clock_times_and_mismatched_periods_are_rejected() {
        for (minutes, clock) in [
            (60, Schedule::Hourly { minute: 60 }),
            (1440, Schedule::Daily { hour: 24, minute: 0 }),
            (10080, Schedule::Weekly { weekday: Weekday::Sunday, hour: 0, minute: -1 }),
            (60, Schedule::Daily { hour: 9, minute: 0 }),
        ] {
            assert!(Round::new_with_schedule("Check", Source::Usage, minutes, Some(clock), 0).is_none());
        }
    }

    #[test]
    fn saved_clock_rounds_keep_their_time_after_a_manual_run_missed_slots_and_resume() {
        let now = ms("2026-03-01T18:20:00Z");
        for schedule in [
            serde_json::json!({"kind":"hourly","minute":0}),
            serde_json::json!({"kind":"daily","hour":23,"minute":59}),
            serde_json::json!({"kind":"weekly","weekday":"Monday","hour":17,"minute":5}),
        ] {
            let clock: Schedule = serde_json::from_value(schedule.clone()).unwrap();
            let round = Round::new_with_schedule("Check", Source::Usage, clock.minutes(), Some(clock), now).unwrap();
            let json = serde_json::to_value(&round).unwrap();
            assert_eq!(json["schedule"], schedule);
            assert!(json.get("weekday").is_none());
            let mut restored: Round = serde_json::from_value(json).unwrap();
            restored.advance(now);
            assert_eq!(restored, round);
            let late = now + 20 * 86400000;
            restored.advance(late);
            assert_eq!(restored.next, clock.next(late, TimeZone::system()).unwrap());
            restored.pause(true, late);
            let resumed = late + 20 * 86400000;
            restored.pause(false, resumed);
            assert_eq!(restored.next, clock.next(resumed, TimeZone::system()).unwrap());
        }
    }

    #[test]
    fn sundays_keep_local_time_across_daylight_saving_and_skip_missed_slots() {
        let zone = TimeZone::get("America/New_York").unwrap();
        let next = |s| Weekday::Sunday.at_nine().next(ms(s), zone.clone()).unwrap();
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
        assert_eq!(round.next, Weekday::Sunday.at_nine().next(first, TimeZone::system()).unwrap());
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

    #[test]
    fn legacy_rounds_default_to_bot_and_history_is_bounded() {
        let mut json = serde_json::to_value(Round::new("Sweep", Source::Activity, 1, 0).unwrap()).unwrap();
        json.as_object_mut().unwrap().remove("history");
        json["access"] = serde_json::json!({});
        let mut round: Round = serde_json::from_value(json).unwrap();
        assert_eq!(round.access.mode, RoundMode::Bot);
        assert!(!round.access.web_search);
        assert!(!round.access.allow_subagents && !round.access.resume);
        assert!(round.history.is_empty());
        for time in 1..=25 {
            round.finish(time, Err("Unavailable."));
        }
        assert_eq!(round.history.len(), 20);
        assert_eq!(round.history[0].finished, 25);
        assert_eq!(round.history[0].outcome, Outcome::Failed);
    }

    #[test]
    fn resume_requires_latest_partial_and_same_task() {
        let mut round = Round::new("Task", Source::Task("Read".into()), 1, 0).unwrap();
        let step =
            Step { run: "raw-run".into(), id: "raw-id".into(), tool: crate::activity::Tool::Read, status: Status::Running };
        round.record_attempt(1, 2, Outcome::Partial, vec![step; 55], Some("Read page one".into()));
        let json = serde_json::to_string(&round).unwrap();
        assert!(!json.contains("raw-"));
        assert_eq!(round.history[0].steps.len(), 50);
        assert_eq!(round.history[0].steps[0].status, Status::Stopped);
        assert_eq!(round.checkpoint(), None);
        let mut edited = round.clone();
        edited.access.resume = true;
        edited.inherit_history(&mut round);
        assert_eq!(edited.checkpoint(), Some("Read page one"));
        let mut changed = edited.clone();
        changed.access.web_search = true;
        assert_eq!(serde_json::to_value(&changed.access).unwrap()["webSearch"], true);
        changed.inherit_history(&mut edited.clone());
        assert_eq!(changed.checkpoint(), None);
        let mut changed = edited.clone();
        changed.source = Source::Task("Different".into());
        changed.inherit_history(&mut edited.clone());
        assert_eq!(changed.checkpoint(), None);
        edited.record_attempt(3, 4, Outcome::Cancelled, vec![], None);
        assert_eq!(edited.checkpoint(), None);
    }

    #[test]
    fn plain_text_reports_complete_and_thread_is_preserved_across_compatible_edits() {
        let report = TaskReport::parse("Checked 3 items. Everything looks healthy.");
        assert_eq!(report.outcome, Outcome::Completed);
        assert_eq!(report.text, "Checked 3 items. Everything looks healthy.");
        assert!(!report.quiet);
        assert_eq!(TaskReport::parse("Blocked: missing token").outcome, Outcome::Blocked);
        assert_eq!(TaskReport::parse("Partial: 1 of 2 done").outcome, Outcome::Partial);
        assert_eq!(TaskReport::parse("   ").outcome, Outcome::Unverified);

        let mut round = Round::new("Digest", Source::Task("Check inbox".into()), 60, 0).unwrap();
        round.runner = Some("Codex".into());
        round.thread = Some("thread-1".into());
        round.run_in = RunPlace::Thread;
        let json = serde_json::to_value(&round).unwrap();
        assert_eq!(json["runIn"], "thread");
        assert_eq!(json["thread"], "thread-1");

        let mut compatible = round.clone();
        compatible.minutes = 120;
        compatible.thread = None;
        compatible.inherit_history(&mut round.clone());
        assert_eq!(compatible.thread.as_deref(), Some("thread-1"));

        for mutate in [
            |r: &mut Round| r.source = Source::Task("Different".into()),
            |r: &mut Round| r.runner = Some("Claude Code".into()),
            |r: &mut Round| r.access.folder = Some("/tmp".into()),
            |r: &mut Round| r.access.mode = RoundMode::Project,
        ] {
            let mut changed = round.clone();
            changed.thread = None;
            mutate(&mut changed);
            changed.inherit_history(&mut round.clone());
            assert_eq!(changed.thread, None);
        }
    }
}
