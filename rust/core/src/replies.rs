//! How many replies a bot wrote, by day. Each one counts toward the user's plan with whatever runs the bot, also one that
//! only another bot reads.

use std::collections::BTreeMap;

use jiff::{ToSpan, civil::Date};
use serde::{Deserialize, Serialize};

/// How many days are remembered, with today.
const DAYS: i64 = 30;

/// Who a reply is for. The user also gets the ones about news and other bots' answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reader {
    User,
    Bot,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Count {
    pub user: u32,
    pub bots: u32,
}

/// What the user sees of it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Written {
    pub today: Count,
    pub month: Count,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Replies(BTreeMap<Date, Count>);

impl Replies {
    pub fn add(&mut self, reader: Reader, today: Date) {
        let count = self.0.entry(today).or_default();
        match reader {
            Reader::User => count.user += 1,
            Reader::Bot => count.bots += 1,
        }
        self.0.retain(|day, _| *day > today.saturating_sub(DAYS.days()));
    }

    /// Takes in what the same bot wrote in another home. One of the two began as a copy of the other, so a day they both know
    /// only counts once.
    pub fn unite(&mut self, other: Self) {
        for (day, count) in other.0 {
            let known = self.0.entry(day).or_default();
            *known = Count { user: known.user.max(count.user), bots: known.bots.max(count.bots) };
        }
    }

    pub fn written(&self, today: Date) -> Written {
        let recent = self.0.iter().filter(|(day, _)| **day > today.saturating_sub(DAYS.days()));
        let month = recent.fold(Count::default(), |sum, (_, it)| Count { user: sum.user + it.user, bots: sum.bots + it.bots });
        Written { today: self.0.get(&today).copied().unwrap_or_default(), month }
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    #[test]
    fn today_and_the_last_thirty_days_count_and_older_ones_go() {
        let (first, mut replies) = (date(2026, 11, 20), Replies::default());
        replies.add(Reader::User, first);
        for reader in [Reader::User, Reader::Bot, Reader::Bot] {
            replies.add(reader, date(2026, 12, 19));
        }
        let today = Count { user: 1, bots: 2 };
        assert_eq!(replies.written(date(2026, 12, 19)), Written { today, month: Count { user: 2, bots: 2 } });
        assert_eq!(replies.written(date(2026, 12, 20)), Written { today: Count::default(), month: today });
        replies.add(Reader::Bot, date(2026, 12, 20));
        let saved = serde_json::to_string(&replies).unwrap();
        assert_eq!(saved, r#"{"2026-12-19":{"user":1,"bots":2},"2026-12-20":{"user":0,"bots":1}}"#);
        assert_eq!(serde_json::from_str::<Replies>(&saved).unwrap(), replies);
    }

    #[test]
    fn a_day_that_two_homes_know_counts_once() {
        let read = |text| serde_json::from_str::<Replies>(text).unwrap();
        let mut here = read(r#"{"2026-12-19":{"user":3,"bots":1}}"#);
        here.unite(read(r#"{"2026-12-19":{"user":3,"bots":2},"2026-12-20":{"user":1,"bots":0}}"#));
        assert_eq!(here, read(r#"{"2026-12-19":{"user":3,"bots":2},"2026-12-20":{"user":1,"bots":0}}"#));
    }
}
