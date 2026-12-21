use guccibot_core::notes::{MAX_LABEL_CHARS, MAX_LABELS, MAX_NOTE_BYTES, MAX_NOTES, Notebook};

#[test]
fn empty_folder_lists_nothing_and_saves_without_topic() {
    let dir = tempfile::tempdir().unwrap();
    let book = Notebook::in_folder(dir.path());
    assert!(book.list().unwrap().is_empty());

    let first = book.save(Some("   "), "  Keep build green  ", &[" CI ".into(), "ci".into(), "".into()], 100).unwrap();
    assert_eq!(first.topic, None);
    assert_eq!(first.text, "Keep build green");
    assert_eq!(first.labels, vec!["CI"]);
    assert_eq!(first.updated_at, 100);

    let second = book.save(None, "Second note", &[], 200).unwrap();
    assert_ne!(first.id, second.id);

    let listed = book.list().unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].id, second.id);
    assert_eq!(listed[1].id, first.id);
}

#[test]
fn upsert_by_topic_is_case_insensitive() {
    let dir = tempfile::tempdir().unwrap();
    let book = Notebook::in_folder(dir.path());

    let created = book.save(Some("Release Cadence"), "Ship on Tuesdays.", &["ops".into()], 100).unwrap();
    let updated = book.save(Some("release cadence"), "Ship on Wednesdays.", &["ops".into(), "release".into()], 250).unwrap();

    assert_eq!(updated.id, created.id);
    assert_eq!(updated.topic.as_deref(), Some("release cadence"));
    assert_eq!(updated.text, "Ship on Wednesdays.");
    assert_eq!(updated.labels, vec!["ops", "release"]);
    assert_eq!(updated.updated_at, 250);
    assert_eq!(book.list().unwrap().len(), 1);
}

#[test]
fn find_filters_by_query_and_label_and_clamps_limit() {
    let dir = tempfile::tempdir().unwrap();
    let book = Notebook::in_folder(dir.path());

    book.save(Some("CI"), "Check Linux runner cache.", &["infra".into()], 10).unwrap();
    book.save(Some("Deploy"), "Tag releases with semver.", &["Release".into()], 20).unwrap();
    book.save(None, "Cache busting key changed.", &["infra".into(), "release".into()], 30).unwrap();

    let by_query = book.find(Some("CACHE"), None, 20).unwrap();
    assert_eq!(by_query.len(), 2);
    assert_eq!(by_query[0].updated_at, 30);
    assert_eq!(by_query[1].updated_at, 10);

    let by_label = book.find(None, Some("RELEASE"), 20).unwrap();
    assert_eq!(by_label.len(), 2);
    assert_eq!(by_label[0].updated_at, 30);
    assert_eq!(by_label[1].updated_at, 20);

    let both = book.find(Some("semver"), Some("release"), 20).unwrap();
    assert_eq!(both.len(), 1);
    assert_eq!(both[0].topic.as_deref(), Some("Deploy"));

    let clamped = book.find(None, None, 0).unwrap();
    assert_eq!(clamped.len(), 1);
    assert_eq!(clamped[0].updated_at, 30);
}

#[test]
fn remove_by_id_or_topic_only_writes_when_matched() {
    let dir = tempfile::tempdir().unwrap();
    let book = Notebook::in_folder(dir.path());
    let path = dir.path().join("notes.json");

    assert!(!book.remove("missing").unwrap());
    assert!(!path.exists());

    let one = book.save(None, "One", &[], 1).unwrap();
    book.save(Some("Sprint Goal"), "Finish notebook.", &[], 2).unwrap();

    assert!(book.remove(&one.id).unwrap());
    assert!(!book.remove(&one.id).unwrap());
    assert!(book.remove("sprint goal").unwrap());
    assert!(!book.remove("sprint goal").unwrap());
    assert!(book.list().unwrap().is_empty());
}

#[test]
fn evicts_oldest_when_exceeding_max_notes() {
    let dir = tempfile::tempdir().unwrap();
    let book = Notebook::in_folder(dir.path());

    for i in 0..=(MAX_NOTES + 4) {
        book.save(None, &format!("Note {i}"), &[], i as i64).unwrap();
    }

    let listed = book.list().unwrap();
    assert_eq!(listed.len(), MAX_NOTES);
    assert_eq!(listed.first().unwrap().updated_at, (MAX_NOTES + 4) as i64);
    assert_eq!(listed.last().unwrap().updated_at, 5);
}

#[test]
fn validates_text_topic_and_labels() {
    let dir = tempfile::tempdir().unwrap();
    let book = Notebook::in_folder(dir.path());

    assert!(book.save(None, "   ", &[], 1).is_err());
    assert!(book.save(None, &"x".repeat(MAX_NOTE_BYTES + 1), &[], 1).is_err());
    assert!(book.save(Some(&"t".repeat(MAX_LABEL_CHARS + 1)), "ok", &[], 1).is_err());
    assert!(book.save(None, "ok", &[String::from("l").repeat(MAX_LABEL_CHARS + 1)], 1).is_err());

    let too_many: Vec<String> = (0..=MAX_LABELS).map(|i| format!("l{i}")).collect();
    assert!(book.save(None, "ok", &too_many, 1).is_err());

    // Duplicates that collapse within MAX_LABELS are accepted.
    let mut with_dupes: Vec<String> = (0..MAX_LABELS).map(|i| format!("l{i}")).collect();
    with_dupes.push("L0".into());
    assert_eq!(book.save(None, "ok", &with_dupes, 1).unwrap().labels.len(), MAX_LABELS);
}
