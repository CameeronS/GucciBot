//! What a device had the home do, so that nothing happens twice when it asks again after a lost connection.

use std::collections::{BTreeSet, VecDeque};

use crate::{say, words::Answer};

/// Answers that may not have arrived. A device has far fewer things open at once.
const MOST_KEPT: usize = 256;

/// A device counts what it sends, and sends in that order. Whatever has a number up to `last` was here before.
pub struct Ledger {
    /// Which run of the device it's about. The next one counts from the start.
    pub run: u64,
    last: u64,
    running: BTreeSet<u64>,
    done: VecDeque<Answer>,
}

pub enum Entry {
    New,
    /// Its answer comes when it's done.
    Running,
    Done(Answer),
}

impl Ledger {
    pub fn new(run: u64) -> Self {
        Self { run, last: 0, running: BTreeSet::new(), done: VecDeque::new() }
    }

    pub fn begin(&mut self, id: u64) -> Entry {
        if id > self.last {
            self.last = id;
            self.running.insert(id);
            return Entry::New;
        }
        if self.running.contains(&id) {
            return Entry::Running;
        }
        let done = self.done.iter().find(|answer| answer.id == id).cloned();
        Entry::Done(done.unwrap_or_else(|| Answer::new(id, Err(say::unsure("the other computer")))))
    }

    pub fn finish(&mut self, answer: &Answer) {
        self.running.remove(&answer.id);
        self.done.push_back(answer.clone());
        if self.done.len() > MOST_KEPT {
            self.done.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn nothing_begins_twice() {
        let mut ledger = Ledger::new(1);
        assert!(matches!(ledger.begin(3), Entry::New));
        assert!(matches!(ledger.begin(3), Entry::Running));
        ledger.finish(&Answer::new(3, Ok(json!("done"))));
        assert!(matches!(ledger.begin(3), Entry::Done(answer) if answer.ok == "done"));
        // An older one that comes late, after the device gave up on it.
        assert!(matches!(ledger.begin(2), Entry::Done(answer) if answer.problem.is_some()));
        assert!(matches!(ledger.begin(4), Entry::New));
    }

    #[test]
    fn it_doesnt_grow_forever() {
        let mut ledger = Ledger::new(1);
        for id in 1..1000 {
            assert!(matches!(ledger.begin(id), Entry::New));
            ledger.finish(&Answer::new(id, Ok(json!(null))));
        }
        assert_eq!((ledger.done.len(), ledger.running.len()), (MOST_KEPT, 0));
    }
}
