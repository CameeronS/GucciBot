//! Has a view fit in a frame, whatever is in it. Without that a device would go on showing the one before.

use std::io::{self, Write};

use guccibot_link::MOST_IN_A_FRAME;
use serde_json::{Value, json};

/// The most a view can take. The rest of a frame is for what's around it.
const MOST: usize = MOST_IN_A_FRAME - 1024;
/// Texts are cut to the first of these that's enough.
const LENGTHS: [usize; 4] = [1024 * 1024, 64 * 1024, 4 * 1024, 256];
const REST: &str = "\n\n(The rest is too long to show on this device.)";
const DRAFT: &str = "This draft is too long to show on this device.";

/// The view, with only the start of its longest texts if it's too big otherwise.
pub fn fit(mut view: Value) -> Value {
    if size(&view) <= MOST {
        return view;
    }
    // The page would take the start of a draft for all of it, and send only that. So it's there as a whole or not at all.
    let draft = view.pointer_mut("/draft/text").map(Value::take);
    for most in LENGTHS {
        shorten(&mut view, most);
        if size(&view) <= MOST {
            break;
        }
    }
    let Some(draft) = draft else { return view };
    if size(&view) + size(&draft) <= MOST {
        view["draft"]["text"] = draft;
    } else {
        (view["draft"]["text"], view["draft"]["problem"]) = (json!(""), json!(DRAFT));
    }
    view
}

fn shorten(part: &mut Value, most: usize) {
    match part {
        Value::String(text) if text.len() > most => {
            text.truncate(text.floor_char_boundary(most - REST.len()));
            text.push_str(REST);
        }
        Value::Array(all) => all.iter_mut().for_each(|it| shorten(it, most)),
        Value::Object(all) => all.values_mut().for_each(|it| shorten(it, most)),
        _ => {}
    }
}

/// How long it is as JSON, without making that.
pub fn size(of: &Value) -> usize {
    struct Count(usize);

    impl Write for Count {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0 += bytes.len();
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let mut count = Count(0);
    serde_json::to_writer(&mut count, of).expect("JSON can be written");
    count.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_long_texts_are_cut_and_only_when_they_have_to_be() {
        let fits = json!({"lines": [{"text": "a".repeat(MOST - 100)}], "draft": {"text": "Hm"}});
        assert_eq!(fit(fits.clone()), fits);
        // As JSON each of these takes six bytes.
        let view = json!({"lines": [{"text": "\u{1}".repeat(3_000_000)}, {"text": "ü".repeat(4_000_000)}], "draft": {"text": "Hm"}, "bots": ["max"]});
        let cut = fit(view);
        assert!(size(&cut) <= MOST);
        assert_eq!((&cut["draft"]["text"], &cut["bots"]), (&json!("Hm"), &json!(["max"])));
        for line in cut["lines"].as_array().unwrap() {
            assert!(line["text"].as_str().unwrap().ends_with(REST));
        }
        let many: Vec<Value> = (0..300).map(|_| json!({"text": "a".repeat(60_000)})).collect();
        assert!(size(&fit(json!({"lines": many}))) <= MOST);
    }

    #[test]
    fn a_draft_is_shown_whole_or_not_at_all() {
        let view = |draft: usize| json!({"lines": [{"text": "a".repeat(9_000_000)}], "draft": {"text": "b".repeat(draft), "problem": null}});
        let cut = fit(view(9_000_000));
        assert_eq!(cut["draft"], view(9_000_000)["draft"]);
        assert!(cut["lines"][0]["text"].as_str().unwrap().ends_with(REST));
        assert_eq!(fit(view(MOST))["draft"], json!({"text": "", "problem": DRAFT}));
    }
}
