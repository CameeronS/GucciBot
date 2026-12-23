//! What a device had the home do, so that nothing happens twice when it asks again after a lost connection.

use std::collections::{BTreeSet, VecDeque};

use guccibot_link::{MOST_IN_A_FRAME, Packed};

use crate::{
    say,
    words::{Answer, random_number},
};

/// Answers that may not have arrived. A device has far fewer things open at once.
const MOST_KEPT: usize = 256;
/// The same in bytes. The last one is always kept.
const MOST_BYTES_KEPT: usize = MOST_IN_A_FRAME;

/// A device counts what it sends, and sends in that order. Whatever has a number up to `last` was here before.
pub struct Ledger {
    /// Picked at random, so the device can tell this one from any before it. They end with the home, and with each run of the
    /// device.
    pub id: u64,
    /// Which run of the device it's about. The next one counts from the start.
    pub run: u64,
    last: u64,
    running: BTreeSet<u64>,
    done: VecDeque<(u64, Packed)>,
}

pub enum Entry {
    New,
    /// Its answer comes when it's done.
    Running,
    Done(Packed),
}

impl Ledger {
    pub fn new(run: u64) -> Self {
        Self { id: random_number(), run, last: 0, running: BTreeSet::new(), done: VecDeque::new() }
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
        let done = self.done.iter().find(|(known, _)| *known == id).map(|(_, answer)| answer.clone());
        Entry::Done(done.unwrap_or_else(|| Answer::new(id, Err(say::unsure("the other computer"))).pack()))
    }

    pub fn finish(&mut self, id: u64, answer: Packed) {
        self.running.remove(&id);
        self.done.push_back((id, answer));
        let bytes = |done: &VecDeque<(u64, Packed)>| done.iter().map(|(_, answer)| answer.size()).sum::<usize>();
        while self.done.len() > MOST_KEPT || self.done.len() > 1 && bytes(&self.done) > MOST_BYTES_KEPT {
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
        let done = Answer::new(3, Ok(json!("done"))).pack();
        ledger.finish(3, done.clone());
        assert!(matches!(ledger.begin(3), Entry::Done(answer) if answer == done));
        // An older one that comes late, after the device gave up on it.
        let unsure = Answer::new(2, Err(say::unsure("the other computer"))).pack();
        assert!(matches!(ledger.begin(2), Entry::Done(answer) if answer == unsure));
        assert!(matches!(ledger.begin(4), Entry::New));
    }

    #[test]
    fn no_two_are_the_same() {
        assert_ne!(Ledger::new(1).id, Ledger::new(1).id);
    }

    #[test]
    fn it_doesnt_grow_forever() {
        let mut ledger = Ledger::new(1);
        for id in 1..1000 {
            assert!(matches!(ledger.begin(id), Entry::New));
            ledger.finish(id, Answer::new(id, Ok(json!(null))).pack());
        }
        assert_eq!((ledger.done.len(), ledger.running.len()), (MOST_KEPT, 0));
        for id in 1000..1005 {
            ledger.begin(id);
            ledger.finish(id, Answer::new(id, Ok(json!("a".repeat(5_000_000)))).pack());
        }
        assert_eq!(ledger.done.len(), 3);
    }
}
