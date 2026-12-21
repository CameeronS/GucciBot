use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

const MAX_ITEMS: usize = 256;
const NAME_BYTES: usize = 96;
const REASON_BYTES: usize = 240;
const SUMMARY_BYTES: usize = 1024;

#[derive(Clone, PartialEq)]
enum Status {
    Pending,
    Verified,
    Blocked(String),
}

#[derive(Default)]
pub(super) struct Checklist {
    items: BTreeMap<String, Status>,
}

impl Checklist {
    pub(super) fn update(&mut self, arguments: &Value) -> Result<String, String> {
        let fields = arguments.as_object().ok_or("Expected a checklist object.")?;
        if fields.keys().any(|key| !matches!(key.as_str(), "items" | "done" | "blocked")) {
            return Err("Only items, done and blocked are allowed.".into());
        }
        let items = array(arguments, "items")?;
        let done = array(arguments, "done")?;
        let blocked = array(arguments, "blocked")?;

        let mut next = self.items.clone();
        if fields.contains_key("items") {
            if items.is_empty() {
                return Err("The checklist cannot be empty.".into());
            }
            let mut manifest = BTreeMap::new();
            for value in items {
                let name = label(value, NAME_BYTES)?;
                if manifest.insert(name.to_owned(), Status::Pending).is_some() {
                    return Err("Duplicate checklist item.".into());
                }
            }
            if next.is_empty() {
                next = manifest;
            } else if next.keys().ne(manifest.keys()) {
                return Err("The checklist is fixed for this round.".into());
            }
        } else if next.is_empty() {
            return Err("The first update requires items.".into());
        } else if done.is_empty() && blocked.is_empty() {
            return Err("Expected items, done or blocked entries.".into());
        }

        let mut seen = BTreeSet::new();
        let mut record = |name: &str, status: Status| -> Result<(), String> {
            let current = next.get_mut(name).ok_or("Unknown checklist item.")?;
            if !seen.insert(name.to_owned()) {
                return Err("An item can appear only once across done and blocked.".into());
            }
            if *current != Status::Pending && *current != status {
                return Err("A finalized item cannot change status or reason.".into());
            }
            *current = status;
            Ok(())
        };
        for value in done {
            record(label(value, NAME_BYTES)?, Status::Verified)?;
        }
        for entry in blocked {
            if !entry.as_object().is_some_and(|object| object.len() == 2) {
                return Err("A blocker requires exactly item and reason.".into());
            }
            let name = label(&entry["item"], NAME_BYTES)?;
            let reason = label(&entry["reason"], REASON_BYTES)?;
            if !specific(reason) {
                return Err("Expected a specific observed blocker.".into());
            }
            record(name, Status::Blocked(reason.to_owned()))?;
        }
        self.items = next;
        Ok(self.summary().expect("validated nonempty manifest"))
    }

    pub(super) fn summary(&self) -> Option<String> {
        if self.items.is_empty() {
            return None;
        }
        let mut text =
            format!("{}/{} verified, {} pending, {} blocked", self.completed(), self.total(), self.pending(), self.blocked());
        let mut pending = Vec::new();
        let mut reasons = BTreeMap::new();
        for (name, status) in &self.items {
            match status {
                Status::Pending if pending.len() < 3 => pending.push(name.as_str()),
                Status::Blocked(reason) => reasons.entry(reason).or_insert_with(Vec::new).push(name.as_str()),
                _ => {}
            }
        }
        if !pending.is_empty() {
            text.push_str(&format!(". Pending: {}", pending.join(", ")));
            if self.pending() > pending.len() {
                text.push_str(", …");
            }
        }
        for (reason, names) in reasons {
            let count = names.len();
            let examples = names[..count.min(3)].join(", ");
            let more = if count > 3 { ", …" } else { "" };
            let group = format!(". {count} blocked ({examples}{more}): {reason}");
            if text.len() + group.len() + " …".len() > SUMMARY_BYTES {
                text.push_str(" …");
                break;
            }
            text.push_str(&group);
        }
        Some(text)
    }

    pub(super) fn pending(&self) -> usize {
        self.items.values().filter(|s| **s == Status::Pending).count()
    }

    pub(super) fn blocked(&self) -> usize {
        self.items.values().filter(|s| matches!(s, Status::Blocked(_))).count()
    }

    pub(super) fn completed(&self) -> usize {
        self.items.values().filter(|s| **s == Status::Verified).count()
    }

    pub(super) fn total(&self) -> usize {
        self.items.len()
    }
}

fn array<'a>(arguments: &'a Value, key: &str) -> Result<&'a [Value], String> {
    match arguments.get(key) {
        None => Ok(&[]),
        Some(Value::Array(entries)) if entries.len() <= MAX_ITEMS => Ok(entries),
        _ => Err(format!("{key} must be an array of at most {MAX_ITEMS} entries.")),
    }
}

fn label(value: &Value, limit: usize) -> Result<&str, String> {
    value
        .as_str()
        .filter(|s| {
            !s.is_empty()
                && s.len() <= limit
                && s.trim() == *s
                && !s.chars().any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
        })
        .ok_or_else(|| format!("Expected nonempty, trimmed, single-line text up to {limit} bytes."))
}

pub(super) fn specific(reason: &str) -> bool {
    const GENERIC: &str = "a an the is it was i not no yet still just blocked unknown unspecified reason error failed failure
        issue problem something went wrong pending done verified unverified cannot could can t unable to proceed complete verify
        n available other some details stuck for now at this time more information incomplete work remaining task item skipped
        couldn finish didn do that be completed needed need help";
    let mut words = reason.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
    words.clone().count() >= 2
        && words.any(|word| {
            word.chars().count() >= 2 && !GENERIC.split_whitespace().any(|generic| word.eq_ignore_ascii_case(generic))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn coverage_for_32_clubs_counts_only_verified_work() {
        let mut list = Checklist::default();
        assert_eq!(list.summary(), None);
        let clubs: Vec<_> = (1..=32).map(|id| format!("Club {id:02}")).collect();
        let initial = json!({"items": clubs, "done": clubs[..10]});
        let first = list.update(&initial).unwrap();
        assert_eq!(list.update(&initial).unwrap(), first);
        let batch = json!({"done": clubs[10..28], "blocked": [
            {"item": clubs[28], "reason": "Roster returned HTTP 403"},
            {"item": clubs[29], "reason": "Roster returned HTTP 403"}
        ]});
        let summary = list.update(&batch).unwrap();
        assert_eq!(
            summary,
            "28/32 verified, 2 pending, 2 blocked. Pending: Club 31, Club 32. 2 blocked (Club 29, Club 30): Roster returned HTTP 403"
        );
        assert_eq!(list.update(&batch).unwrap(), summary);
        assert_eq!(list.update(&initial).unwrap(), summary);
        list.update(&json!({"done": clubs[30..]})).unwrap();
        assert_eq!((list.completed(), list.pending(), list.blocked(), list.total()), (30, 0, 2, 32));
    }

    #[test]
    fn invalid_first_updates_leave_no_manifest() {
        let mut list = Checklist::default();
        for input in [
            json!(null),
            json!([]),
            json!({}),
            json!({"done":["a"]}),
            json!({"items":[]}),
            json!({"items":["a"], "extra":true}),
            json!({"items":["a"],"done":null}),
            json!({"items":["a"],"blocked":{}}),
            json!({"items":["a","a"]}),
            json!({"items":[1]}),
            json!({"items":[" "]}),
            json!({"items":["a "]}),
            json!({"items":["a\nb"]}),
            json!({"items":["a".repeat(NAME_BYTES+1)]}),
            json!({"items":["a"],"done":["b"]}),
            json!({"items":(0..=MAX_ITEMS).map(|i|i.to_string()).collect::<Vec<_>>()}),
        ] {
            assert!(list.update(&input).is_err(), "{input}");
            assert_eq!(list.total(), 0);
        }
    }

    #[test]
    fn rejected_batches_are_atomic() {
        let mut list = Checklist::default();
        let before =
            list.update(&json!({"items":["a","b","c"],"done":["a"],"blocked":[{"item":"b","reason":"HTTP 404"}]})).unwrap();
        for input in [
            json!({"items":[]}),
            json!({"items":["a","b"]}),
            json!({"items":["a","b","d"]}),
            json!({"done":["c","d"]}),
            json!({"done":["c","c"]}),
            json!({"done":["c","b"]}),
            json!({"done":["c"],"blocked":[{"item":"c","reason":"HTTP 404"}]}),
            json!({"done":["c"],"blocked":[{"item":"a","reason":"HTTP 404"}]}),
            json!({"done":["c"],"blocked":[{"item":"b","reason":"HTTP 500"}]}),
            json!({"blocked":[{"item":"c","reason":"HTTP 404"},{"item":"c","reason":"HTTP 404"}]}),
            json!({"blocked":[{"item":"d","reason":"HTTP 404"}]}),
            json!({"blocked":[{"item":"c","reason":"HTTP 404","extra":0}]}),
            json!({"blocked":[{"item":"c"}]}),
            json!({"blocked":[["c","HTTP 404"]]}),
        ] {
            assert!(list.update(&input).is_err(), "{input}");
            assert_eq!(list.summary().unwrap(), before);
        }
    }

    #[test]
    fn blockers_need_observed_detail() {
        let mut list = Checklist::default();
        list.update(&json!({"items":["x"]})).unwrap();
        for reason in [
            "",
            " ",
            "blocked",
            "N/A",
            "Unknown reason!",
            "Something went wrong",
            "not verified yet",
            "HTTP\t403",
            &"HTTP 403".repeat(40),
        ] {
            assert!(list.update(&json!({"blocked":[{"item":"x","reason":reason}]})).is_err(), "{reason}");
        }
        assert_eq!(list.pending(), 1);
    }

    #[test]
    fn full_manifest_and_unicode_reasons_fit_the_summary_budget() {
        let mut list = Checklist::default();
        let names: Vec<_> = (0..MAX_ITEMS).map(|i| format!("{i:096}")).collect();
        let blocked: Vec<_> = names
            .iter()
            .skip(4)
            .enumerate()
            .map(|(i, name)| json!({"item":name,"reason":format!("{i:03} {}", "é".repeat(118))}))
            .collect();
        let summary = list.update(&json!({"items":names,"blocked":blocked})).unwrap();
        assert!(summary.len() <= SUMMARY_BYTES);
        assert!(summary.starts_with("0/256 verified, 4 pending, 252 blocked"));
        assert!(summary.ends_with('…'));
    }
}
