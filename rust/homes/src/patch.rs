//! What changed between two views.

use json_patch::Patch;
use serde_json::Value;

/// A patch up to this size is never compared with the whole view.
const SMALL: usize = 4096;

fn size(of: &impl serde::Serialize) -> usize {
    serde_json::to_vec(of).map_or(usize::MAX, |json| json.len())
}

/// How to make `after` from `before`, unless sending all of it takes less.
pub fn between(before: &Value, after: &Value) -> Option<Patch> {
    let patch = json_patch::diff(before, after);
    let size_of_patch = size(&patch);
    (size_of_patch <= SMALL || size_of_patch < size(after)).then_some(patch)
}

/// Nothing when it doesn't fit.
pub fn apply(before: &Value, patch: &Patch) -> Option<Value> {
    let mut after = before.clone();
    json_patch::patch(&mut after, patch).ok().map(|()| after)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Numbers that look random and are the same each time.
    struct Dice(u64);

    impl Dice {
        fn roll(&mut self, sides: u64) -> u64 {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) % sides
        }
    }

    fn any(dice: &mut Dice, depth: u64) -> Value {
        const KEYS: [&str; 6] = ["id", "text", "a/b", "~0", "", "0"];
        match dice.roll(if depth == 0 { 4 } else { 6 }) {
            0 => Value::Null,
            1 => json!(dice.roll(3) == 0),
            2 => json!(dice.roll(4)),
            3 => json!(["", "Hello", "Hello there", "ü/~\u{0}"][dice.roll(4) as usize]),
            4 => (0..dice.roll(6)).map(|_| any(dice, depth - 1)).collect(),
            _ => (0..dice.roll(6)).map(|_| (KEYS[dice.roll(6) as usize].to_string(), any(dice, depth - 1))).collect(),
        }
    }

    #[test]
    fn a_patch_gives_exactly_the_new_view() {
        let mut dice = Dice(7);
        let mut before = any(&mut dice, 4);
        for _ in 0..20_000 {
            let after = any(&mut dice, 4);
            let sent = serde_json::to_string(&json_patch::diff(&before, &after)).unwrap();
            let patch: Patch = serde_json::from_str(&sent).unwrap();
            assert_eq!(apply(&before, &patch).as_ref(), Some(&after), "{before} {sent}");
            before = after;
        }
    }

    #[test]
    fn all_of_it_goes_when_that_takes_less() {
        let lines = |from: u64| {
            json!((from..from + 200).map(|n| json!({"id": n, "text": format!("{n} ").repeat(12)})).collect::<Vec<_>>())
        };
        assert!(between(&lines(0), &lines(1)).is_none());
        let mut grown = lines(0);
        grown[199]["text"] = json!("more");
        assert_eq!(between(&lines(0), &grown).unwrap().len(), 1);
    }
}
