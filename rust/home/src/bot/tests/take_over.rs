//! Taking over on a Mac from the Swift app: its settings, which it kept in UserDefaults, and its folder.

use std::{path::Path, process::Command};

use guccibot_core::watcher::Watch;
use uuid::Uuid;

use super::*;
use crate::{
    bot::{settings::Settings, shortcut},
    swift::Saved,
};

/// Saved by the Swift app's own code, with `TakeOverTests.swift`.
const SAVED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../parity/swift-defaults.plist");

fn take_over(file: &Path, swift: &Path) {
    Settings::take_over(file, || Saved::open(swift).map(|it| it.settings()));
}

#[test]
fn the_swift_apps_settings_carry_over() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("settings.json");
    take_over(&file, Path::new(SAVED));
    let saved = Settings::load(&file);
    let roster = saved.bots.unwrap();
    let (first, max) = (&roster.bots()[0], roster.current());
    assert_eq!((first.id.as_str(), first.name.as_str(), first.voice.as_str()), ("first", "Overlord", "Zoey"));
    assert_eq!((first.thread.as_deref(), first.taught.as_deref()), (Some("t1"), Some("10 ")));
    assert_eq!((first.placed.as_deref(), first.shown.as_deref()), (Some("t1"), Some("t1 Overlord face-1a2b3c4d.png")));
    assert_eq!((max.name.as_str(), max.job.as_str(), max.voice.as_str(), max.color), ("Max", "Cook", "Alfie", 1));
    assert_eq!((max.thread.as_deref(), max.model.as_deref()), (Some("t2"), Some("claudeAgent/claude-opus-5-5")));
    assert_eq!((saved.pause, saved.speaks_up, saved.shows_in_tray), (Some(Pause::Long), Some(false), Some(false)));
    assert_eq!((saved.shortcut.as_deref(), saved.group.as_deref()), (Some("Shift+Super+KeyK"), Some("a-group")));
    let watches: Vec<Watch> = serde_json::from_value(saved.watches.unwrap()).unwrap();
    assert_eq!(watches[0].thread, ThreadRef { id: "t3".into(), environment: Some("e1".into()) });

    // Only the first time: after that the app has settings of its own.
    write(file.clone(), "{}");
    take_over(&file, Path::new(SAVED));
    assert_eq!(fs::read_to_string(&file).unwrap(), "{}");
}

#[test]
fn what_doesnt_fit_is_left_to_the_defaults() {
    let folder = tempfile::tempdir().unwrap();
    let (file, swift) = (folder.path().join("settings.json"), folder.path().join("swift.plist"));
    let saved = || Saved::read(&format!("dev.guccibot.test-{}", Uuid::new_v4())).map(|it| it.settings());
    Settings::take_over(&file, saved);
    assert!(!file.exists(), "nothing to take over");

    let plutil = |args: &[&str]| assert!(Command::new("plutil").args(args).arg(&swift).status().unwrap().success(), "{args:?}");
    plutil(&["-create", "xml1"]);
    // The way the Swift app kept its only bot, before there could be several, and what it can't have saved.
    for (key, kind, value) in [("name", "-string", "Overlord"), ("voice", "-string", "Zoey"), ("thread", "-string", "t9")] {
        plutil(&["-insert", key, kind, value]);
    }
    for (key, kind, value) in [("replyPause", "-float", "1.5"), ("hotkey", "-data", "AP8="), ("showInMenuBar", "-bool", "YES")] {
        plutil(&["-insert", key, kind, value]);
    }
    take_over(&file, &swift);
    let saved = Settings::load(&file);
    let roster = saved.bots.unwrap();
    let first = roster.current();
    assert_eq!(roster.bots().len(), 1);
    assert_eq!((first.id.as_str(), first.name.as_str(), first.voice.as_str()), ("first", "Overlord", "Zoey"));
    assert_eq!((first.thread.as_deref(), first.model.as_deref()), (Some("t9"), None));
    assert_eq!((saved.pause, saved.shortcut, saved.shows_in_tray, saved.speaks_up), (None, None, Some(true), None));
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 2, "nothing put aside as broken");
}

#[test]
fn the_swift_apps_keys_are_written_the_web_way() {
    assert_eq!(shortcut::from_carbon(0x31, 0x1800).as_deref(), Some(shortcut::STANDARD));
    assert_eq!(shortcut::from_carbon(0x60, 0).as_deref(), Some("F5"));
    assert_eq!(shortcut::from_carbon(0x7E, 0x1B00).as_deref(), Some("Control+Alt+Shift+Super+ArrowUp"));
    assert_eq!(shortcut::from_carbon(0x1D, 0x100).as_deref(), Some("Super+Digit0"));
    // The key between Shift and Z on some keyboards, which this app doesn't take.
    assert_eq!(shortcut::from_carbon(0x0A, 0x1000), None);
}

#[tokio::test]
async fn the_swift_apps_bots_carry_over() {
    let mut world = World::new(|_, _| done("Okay.")).await;
    let support = world.folder.path().join("support");
    let file = support.join("settings.json");
    fs::remove_file(&file).unwrap();
    take_over(&file, Path::new(SAVED));
    let max = Settings::load(&file).bots.unwrap().current().id.clone();
    // The icons and faces, where the Swift app keeps them.
    let picture = support::image("a.png").data;
    let faces = [format!("icon-{max}.png"), format!("bots/{max}/face-0.png"), "brain/face-1a2b3c4d.png".into()];
    for name in faces.into_iter().chain(["icon.png".into()]) {
        write(support.join(name), &picture);
    }
    world.threads.sent.lock().unwrap().push(("t2".into(), "Hello".into()));

    world.open();
    let view = world.wait("the start", View::can_submit).await;
    assert_eq!((name(&view), names(&view), texts(&view)), ("Max", vec!["Overlord", "Max"], vec!["Hello", "Okay."]));
    assert_eq!((view.icons.len(), world.bot().icon(&max).as_deref()), (2, Some(&picture[..])));
    assert_eq!(view.model, "claudeAgent/claude-opus-5-5");
    assert_eq!((view.pause, view.speaks_up, view.shows_in_tray), (Pause::Long, false, false));
    assert_eq!(view.shortcut, ["⇧", "⌘", "K"]);
    assert_eq!(world.keys.lock().unwrap().0.as_deref(), Some("Shift+Super+KeyK"));
    // It keeps waiting for the thread the Swift app was waiting for.
    let looked = || world.server.calls("t3_thread_read").iter().any(|call| call.args()["threadId"] == "t3");
    world.until("a look at the watched thread", looked).await;
    assert!(world.read("support/settings.json").contains("a-group"));
}
