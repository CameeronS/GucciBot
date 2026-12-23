//! `phone.js` works on the pages of rust/app/ui from the outside. When what it looks for changes there, this says so.

use std::{fs, path::Path};

fn read(path: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// What's in `phone.js`, and the same thing where the pages have it.
const FOUND: &[(&str, &str, &str)] = &[
    // What it hides.
    (r#"[aria-label="Microphone Settings…"]"#, "parts.js", r#"label="Microphone Settings…""#),
    (r#"[title^="To talk, allow microphone access"]"#, "parts.js", "`To talk, allow microphone access"),
    (r#"[aria-label="Set up ElevenLabs"]"#, "settings.js", r#"? "Set up ElevenLabs""#),
    (r#"[title^="What GucciBot wrote down"]"#, "settings.js", r#"title="What GucciBot wrote down"#),
    // The field for a code.
    ("form.join-home", "homes.js", r#"<form class="join-home""#),
    ("elements.joinCode", "homes.js", r#"name="joinCode""#),
    (r#"querySelector(".primary")"#, "homes.js", r#"<button class="primary""#),
    // The way to it.
    (".reaching-ways button", "first-start.js", r#"<div class="reaching-ways">"#),
    (r#"=== "Devices""#, "first-start.js", ">Devices</button>"),
    (r#"emit("menu", "settings")"#, "main.js", r#"name === "settings""#),
    (".app-settings button", "settings.js", r#""app-settings settings""#),
    (r#"=== "Open Devices""#, "homes.js", ">Open Devices<"),
    // What Android's back button closes.
    (r#"[aria-label="Close Devices"]"#, "homes.js", r#"aria-label="Close Devices""#),
    (".step-back", "first-start.js", r#"class="step-back""#),
    (r#"new Event("cancel""#, "parts.js", "onCancel=${"),
    (r#"key: "Escape""#, "main.js", r#"active && event.key === "Escape""#),
    // Looks.
    (r#"querySelector(".window")"#, "main.js", "<div class=${`window "),
    ("var(--font)", "styles/base.css", "--font:"),
];

#[test]
fn the_pages_have_what_phone_js_looks_for() {
    let script = read("src/phone.js");
    let mut gone = vec![];
    for (here, file, there) in FOUND {
        assert!(script.contains(here), "phone.js no longer has {here}, so take it off this list");
        if !read(&format!("../app/ui/{file}")).contains(there) {
            gone.push(format!("{there} in rust/app/ui/{file}, for {here}"));
        }
    }
    assert!(gone.is_empty(), "change rust/phone/src/phone.js along with the pages: {gone:#?}");
}

/// The pages say what they can't have a phone say, such as "press Esc", by its name in the browser.
#[test]
fn the_pages_know_a_phone() {
    assert!(read("../app/ui/parts.js").contains("isHandheld = /iPhone|iPad|Android/.test(navigator.userAgent)"));
}

/// Both apps show the same pages, with the same rules for what these may load.
#[test]
fn has_the_rules_of_the_app() {
    let config = |path: &str| serde_json::from_str::<serde_json::Value>(&read(path)).unwrap();
    let (phone, app) = (config("tauri.conf.json"), config("../app/tauri.conf.json"));
    assert_eq!(phone["app"]["security"], app["app"]["security"]);
    assert_eq!(phone["app"]["withGlobalTauri"], app["app"]["withGlobalTauri"]);
}
