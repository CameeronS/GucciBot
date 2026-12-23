//! What a device and its seat say to each other while the user talks with the bots. Each talk has a number, and so has
//! each message in it. They arrive in their order and each once, or the talk is over on both sides.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::fit;

/// So many messages may wait for one that's still on its way.
const MOST_EARLY: usize = 256;
/// So many bytes too.
const MOST_BYTES_EARLY: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Voice {
    pub talk: u64,
    pub n: u64,
    /// Null for one that only keeps count, such as the first one from each side.
    #[serde(default)]
    pub with: Value,
}

/// One side's count of a talk. While a device moves from one line to another, messages can come on both.
pub struct Count {
    pub talk: u64,
    said: u64,
    heard: u64,
    /// These came before one that should be ahead of them, each with its size.
    early: BTreeMap<u64, (usize, Value)>,
    /// There was no room for one.
    has_lost: bool,
}

impl Count {
    pub fn new(talk: u64) -> Self {
        Self { talk, said: 0, heard: 0, early: BTreeMap::new(), has_lost: false }
    }

    pub fn say(&mut self, with: Value) -> Voice {
        self.said += 1;
        Voice { talk: self.talk, n: self.said - 1, with }
    }

    /// Returns what can be heard now, in its order.
    pub fn hear(&mut self, n: u64, with: Value) -> Vec<Value> {
        let mut ready = vec![];
        if n == self.heard {
            self.heard += 1;
            ready.push(with);
        } else if n > self.heard {
            self.keep(n, with);
        }
        while let Some((_, with)) = self.early.remove(&self.heard) {
            self.heard += 1;
            ready.push(with);
        }
        ready.retain(|with| !with.is_null());
        ready
    }

    fn keep(&mut self, n: u64, with: Value) {
        let size = fit::size(&with);
        let bytes: usize = self.early.values().map(|(size, _)| size).sum();
        if self.early.len() < MOST_EARLY && bytes + size <= MOST_BYTES_EARLY {
            self.early.insert(n, (size, with));
        } else {
            self.has_lost = true;
        }
    }

    /// Whether the other side is there.
    pub fn is_answered(&self) -> bool {
        self.heard > 0
    }

    pub fn has_gap(&self) -> bool {
        self.has_lost || !self.early.is_empty()
    }
}

/// The view without a call or a recording, as those end on the device when the link does. None when it had neither.
pub fn at_rest(view: &Value) -> Option<Value> {
    let is_talking = ["isHandsFree", "isRecording", "isDictating"].iter().any(|field| view[field] == true);
    if !is_talking {
        return None;
    }
    let mut view = view.clone();
    for field in ["isHandsFree", "isMuted", "isHearingSpeech", "isLocked", "isRecording", "isDictating"] {
        view[field] = false.into();
    }
    if view["draft"].is_object() {
        view["draft"]["dictation"] = Value::Null;
    }
    // The bot itself goes on with what it does.
    if view["phase"]["is"] != "thinking" {
        (view["phase"], view["status"], view["mood"]) = (json!({"is": "ready"}), "Ready to chat".into(), "awake".into());
    }
    Some(view)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_come_in_their_order_and_a_lost_one_shows() {
        let (mut from, mut to) = (Count::new(1), Count::new(1));
        let mut words = [Value::Null, json!("a"), json!("b"), json!("c")].map(|with| from.say(with)).into_iter();
        let mut next = || words.next().unwrap();
        let (first, a, b, c) = (next(), next(), next(), next());
        assert!(!to.is_answered());
        assert!(to.hear(first.n, first.with).is_empty() && to.is_answered());
        assert!(to.hear(b.n, b.with.clone()).is_empty() && to.has_gap());
        assert_eq!(to.hear(a.n, a.with), ["a", "b"]);
        assert!(to.hear(b.n, b.with).is_empty() && !to.has_gap(), "each only once");
        assert_eq!(to.hear(c.n, c.with), ["c"]);
        from.say(json!("lost"));
        let then = from.say(Value::Null);
        assert!(to.hear(then.n, then.with).is_empty() && to.has_gap());
    }

    #[test]
    fn only_so_much_waits_for_a_lost_word() {
        let mut to = Count::new(1);
        for n in 1..4 {
            assert!(to.hear(n, json!("a".repeat(400_000))).is_empty());
        }
        // The third had no room, and that shows also when the missing one comes after all.
        assert_eq!(to.hear(0, json!("first")).len(), 3);
        assert!(to.has_gap());
    }

    #[test]
    fn no_call_is_left_in_the_view_without_a_link() {
        let call =
            json!({"phase": {"is": "listening"}, "isHandsFree": true, "isMuted": true, "draft": {"text": "Hi"}, "lines": [1]});
        let view = at_rest(&call).unwrap();
        assert_eq!(
            (&view["phase"]["is"], &view["isHandsFree"], &view["isMuted"]),
            (&json!("ready"), &json!(false), &json!(false))
        );
        assert_eq!((&view["draft"]["text"], &view["lines"]), (&json!("Hi"), &json!([1])));
        assert_eq!(at_rest(&view), None);
        let thinks = json!({"phase": {"is": "thinking"}, "isHandsFree": true});
        assert_eq!(at_rest(&thinks).unwrap()["phase"]["is"], "thinking");
    }
}
