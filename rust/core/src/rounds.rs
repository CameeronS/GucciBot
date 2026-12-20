use serde::{Deserialize, Serialize};
use uuid::Uuid;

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
            next: now + i64::from(minutes) * 60000,
            paused: false,
            last: None,
            result: String::new(),
            failures: 0,
            runs: vec![],
        })
    }

    pub fn due(&self, now: i64) -> bool {
        !self.paused && now >= self.next
    }

    pub fn pause(&mut self, paused: bool, now: i64) {
        if self.paused && !paused {
            self.next = now + i64::from(self.minutes) * 60000;
            self.failures = 0;
        }
        self.paused = paused;
    }

    pub fn advance(&mut self, now: i64) {
        if self.next <= now {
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
