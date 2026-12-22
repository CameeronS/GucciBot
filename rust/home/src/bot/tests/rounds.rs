use super::*;
use guccibot_core::rounds::Source;

#[tokio::test]
async fn editing_a_clock_round_can_restore_an_interval_of_the_same_length() {
    let world = World::start(|_, _| done("unexpected")).await;
    let mut action = json!({
        "do":"saveRound", "id":"first", "name":"Sweep", "source":"activity", "minutes":1440,
        "schedule":{"kind":"daily","hour":13,"minute":45}
    });
    world.act(serde_json::from_value(action.clone()).unwrap());
    let view = world.wait("saved", |v| !v.roster.current().rounds.is_empty()).await;
    let round = &view.roster.current().rounds[0];
    assert_eq!(json!(round.schedule), action["schedule"]);
    action["round"] = json!(round.id);
    action["schedule"] = Value::Null;
    world.act(serde_json::from_value(action).unwrap());
    let view = world.wait("interval", |v| v.roster.current().rounds[0].clock_schedule().is_none()).await;
    let edited = &view.roster.current().rounds[0];
    assert_eq!(edited.id, round.id);
    assert_eq!(edited.minutes, 1440);
}

#[tokio::test]
async fn loading_earlier_round_reports_gets_past_a_damaged_record() {
    let mut world = World::new(|_, _| done("Yes.")).await;
    let row = json!({"at":"2026-01-01T10:00:00Z","name":"Round · Sweep","text":"Earlier report"});
    let damaged = "x".repeat(guccibot_core::brain::PAGE_BYTES + 100);
    write(world.folder.path().join("support/rounds/first.jsonl"), format!("{row}\n{damaged}\n"));
    world.open();
    world.wait("first page", |v| v.can_submit() && v.earlier.is_some()).await;
    world.act(Act::LoadEarlier { id: "first".into() });
    let earlier = world.wait("earlier report", |v| v.earlier.is_none()).await;
    assert_eq!(texts(&earlier), ["Earlier report"]);
}

#[tokio::test]
async fn usage_round_records_local_limits_without_asking_a_bot() {
    let world = World::start(|_, _| done("unexpected")).await;
    write(
        world.folder.path().join("t3home/caches/codex.json"),
        r#"{
        "enabled":true, "instanceId":"codex","displayName":"private",
        "usageLimits":{"checkedAt":"2026-03-04T08:30:00Z","windows":[{"label":"Weekly","usedPercent":90}]}
    }"#,
    );
    let before = world.sent_to("main");
    world.act(Act::SaveRound {
        schedule: None,
        run_in: Default::default(),
        access: Default::default(),
        vault: None,
        id: "first".into(),
        round: None,
        name: "Limits".into(),
        source: Source::Usage,
        threads: Default::default(),
        consent: None,
        minutes: 60,
    });
    let view = world.wait("saved", |v| !v.roster.current().rounds.is_empty()).await;
    world.act(Act::RunRound { id: "first".into(), round: view.roster.current().rounds[0].id.clone() });
    let view = world.wait("report", |v| last(v).starts_with("Plan usage\n\n")).await;
    assert!(last(&view).contains("Weekly, 90% used, 10% left"));
    assert!(!last(&view).contains("private"));
    assert_eq!(world.sent_to("main"), before);
}

#[tokio::test]
async fn paused_round_checks_status_without_sending_anything_and_survives_restart() {
    let mut world = World::start(|_, _| done("hello")).await;
    let before = world.sent_to("main");
    world.act(Act::SaveRound {
        schedule: None,
        run_in: Default::default(),
        access: Default::default(),
        vault: None,
        id: "first".into(),
        round: None,
        name: "Sweep".into(),
        source: Source::Activity,
        threads: Default::default(),
        consent: None,
        minutes: 120,
    });
    let view = world.wait("saved", |v| !v.roster.current().rounds.is_empty()).await;
    let round = view.roster.current().rounds[0].clone();
    world.act(Act::SwitchRound { id: "first".into(), round: round.id.clone(), paused: true });
    world.act(Act::RunRound { id: "first".into(), round: round.id.clone() });
    let view = world.wait("result", |v| v.roster.current().rounds[0].last.is_some()).await;
    let checked = &view.roster.current().rounds[0];
    assert!(checked.paused && checked.result.contains("completed"));
    assert_eq!(last(&view), "Bot activity\n\nLatest turn: completed.");
    assert_eq!(round.next, checked.next);
    assert_eq!(world.sent_to("main"), before);
    world.open();
    let after = world.wait("reopened", View::can_submit).await;
    assert_eq!(after.roster.current().rounds[0], *checked);
    assert_eq!(texts(&after), texts(&view));
    world.act(Act::RemoveRound { id: "first".into(), round: round.id });
    world.wait("removed", |v| v.roster.current().rounds.is_empty()).await;
}

#[tokio::test]
async fn overdue_check_reports_a_turn_started_outside_the_app_once() {
    let mut world = World::new(|_, _| done("outside")).await;
    let mut settings: Value = serde_json::from_str(&world.read("support/settings.json")).unwrap();
    let mut round = guccibot_core::rounds::Round::new("Sweep", Source::Activity, 60, 0).unwrap();
    round.finish(0, Ok(("Latest turn: completed.".into(), vec!["main:0".into()], false)));
    settings["bots"]["bots"][0]["rounds"] = json!([round]);
    write(world.folder.path().join("support/settings.json"), settings.to_string());
    world.threads.sent.lock().unwrap().push(("main".into(), "external".into()));
    world.open();
    let view = world.wait("catch up", |v| v.roster.current().rounds[0].last > Some(0)).await;
    assert!(view.roster.current().rounds[0].next > jiff::Timestamp::now().as_millisecond());
    assert_eq!(view.lines.last().unwrap().kind, Kind::News("Round · Sweep".into()));
    assert_eq!(last(&view), "Bot activity\n\nLatest turn: completed.");
    assert_eq!(world.sent_to("main"), ["external"]);
}

#[tokio::test]
async fn read_linked_pr_state_without_waking_the_working_thread() {
    let world = World::start(|_, _| done("unexpected")).await;
    world.bot().run(|bots| {
        bots.state.borrow_mut().labels.push(guccibot_core::label::Label {
            thread: ThreadRef { id: "work".into(), environment: None },
            bot: "Former name".into(),
            owner: Some("first".into()),
        })
    });
    world.act(Act::SaveRound {
        schedule: None,
        run_in: Default::default(),
        access: Default::default(),
        vault: None,
        id: "first".into(),
        round: None,
        name: "Changes".into(),
        source: Source::PullRequests,
        threads: Default::default(),
        consent: None,
        minutes: 60,
    });
    let view = world.wait("created", |v| !v.roster.current().rounds.is_empty()).await;
    world.act(Act::RunRound { id: "first".into(), round: view.roster.current().rounds[0].id.clone() });
    let view = world.wait("read PR links", |v| v.roster.current().rounds[0].last.is_some()).await;
    assert_eq!(view.roster.current().rounds[0].result, "fake/example #42 merged");
    assert_eq!(last(&view), "Linked pull requests\n\nfake/example #42 merged");
    assert!(world.sent_to("work").is_empty());
}

#[tokio::test]
async fn only_this_bots_watched_threads_are_reported() {
    let world = World::start(|_, _| done("unexpected")).await;
    world.threads.start("mine", "My work", None);
    world.threads.start("other", "Other work", None);
    world.bot().run(|bots| {
        let watch = |thread: &str, owner: &str| guccibot_core::watcher::Watch {
            owner: Some(owner.into()),
            thread: ThreadRef { id: thread.into(), environment: None },
            since: jiff::Timestamp::now(),
            told: None,
            has_asked: false,
        };
        bots.state.borrow_mut().watches = Some(json!([watch("mine", "first"), watch("other", "w")]));
    });
    world.act(Act::SaveRound {
        schedule: None,
        run_in: Default::default(),
        access: Default::default(),
        vault: None,
        id: "first".into(),
        round: None,
        name: "Watcher".into(),
        source: Source::Watched,
        threads: Default::default(),
        consent: None,
        minutes: 60,
    });
    let view = world.wait("created", |v| !v.roster.current().rounds.is_empty()).await;
    world.act(Act::RunRound { id: "first".into(), round: view.roster.current().rounds[0].id.clone() });
    let view = world.wait("read watched threads", |v| v.roster.current().rounds[0].last.is_some()).await;
    assert_eq!(view.roster.current().rounds[0].result, "My work: completed");
    assert_eq!(last(&view), "Watched threads\n\nMy work: completed");
    assert!(world.sent_to("mine").is_empty() && world.sent_to("other").is_empty());
}

#[tokio::test]
async fn every_background_run_stays_in_the_owners_chat_even_after_removing_the_round() {
    let mut world = World::start(|_, _| done("Yes.")).await;
    world.say("Keep this conversation").await;
    world.act(switch("w"));
    let other = world.wait("Waffle", |v| v.can_submit() && name(v) == "Waffle").await;
    world.act(Act::SaveRound {
        schedule: None,
        run_in: Default::default(),
        access: Default::default(),
        vault: None,
        id: "first".into(),
        round: None,
        name: "Monitor".into(),
        source: Source::Watched,
        threads: Default::default(),
        consent: None,
        minutes: 60,
    });
    let saved = world.wait("saved", |v| !v.roster.get("first").unwrap().rounds.is_empty()).await;
    let round = &saved.roster.get("first").unwrap().rounds[0].id;
    let mut last = None;
    for _ in 0..2 {
        world.act(Act::RunRound { id: "first".into(), round: round.clone() });
        let view = world.wait("checked", |v| v.roster.get("first").unwrap().rounds[0].last > last).await;
        last = view.roster.get("first").unwrap().rounds[0].last;
        assert_eq!(view.lines, other.lines);
    }
    world.act(Act::RemoveRound { id: "first".into(), round: round.clone() });
    world.wait("removed", |v| v.roster.get("first").unwrap().rounds.is_empty()).await;
    world.open();
    let reopened = world.wait("Waffle again", View::can_submit).await;
    assert_eq!(texts(&reopened), texts(&other));
    world.act(switch("first"));
    let back = world.wait("GucciBot", |v| v.can_submit() && name(v) == "GucciBot").await;
    let report = "Watched threads\n\nNo watched threads.";
    assert_eq!(texts(&back), ["Keep this conversation", "Yes.", report, report]);
    assert_ne!(back.lines[2].id, back.lines[3].id);
}

#[tokio::test]
async fn round_reports_reach_the_bot_once_on_the_next_chat_message() {
    let world = World::start(|_, _| done("Got it.")).await;
    let before = world.sent_to("main");
    world.act(Act::SaveRound {
        schedule: None,
        run_in: Default::default(),
        access: Default::default(),
        vault: None,
        id: "first".into(),
        round: None,
        name: "Sweep".into(),
        source: Source::Activity,
        threads: Default::default(),
        consent: None,
        minutes: 60,
    });
    let view = world.wait("saved", |v| !v.roster.current().rounds.is_empty()).await;
    world.act(Act::RunRound { id: "first".into(), round: view.roster.current().rounds[0].id.clone() });
    let view = world.wait("report", |v| v.roster.current().rounds[0].last.is_some()).await;
    assert_eq!(last(&view), "Bot activity\n\nLatest turn: completed.");
    assert_eq!(world.sent_to("main"), before);

    world.say("What happened?").await;
    let first_sent = world.last_sent();
    assert!(first_sent.contains("[Recent rounds]\nReports from your recent scheduled rounds."), "{first_sent}");
    assert!(first_sent.contains("Round · Sweep") && first_sent.contains("Latest turn: completed."), "{first_sent}");

    world.say("Anything else?").await;
    let second_sent = world.last_sent();
    assert!(!second_sent.contains("[Recent rounds]"), "{second_sent}");
}

#[tokio::test]
async fn unseen_round_reports_reach_the_bot_after_restart() {
    let mut world = World::start(|_, _| done("Caught up.")).await;
    let before = world.sent_to("main");
    world.act(Act::SaveRound {
        schedule: None,
        run_in: Default::default(),
        access: Default::default(),
        vault: None,
        id: "first".into(),
        round: None,
        name: "Sweep".into(),
        source: Source::Activity,
        threads: Default::default(),
        consent: None,
        minutes: 60,
    });
    let view = world.wait("saved", |v| !v.roster.current().rounds.is_empty()).await;
    world.act(Act::RunRound { id: "first".into(), round: view.roster.current().rounds[0].id.clone() });
    let view = world.wait("report", |v| v.roster.current().rounds[0].last.is_some()).await;
    assert_eq!(last(&view), "Bot activity\n\nLatest turn: completed.");
    assert_eq!(world.sent_to("main"), before);

    world.open();
    world.wait("reopened", View::can_submit).await;
    world.say("Catch me up").await;
    let first_sent = world.last_sent();
    assert!(first_sent.contains("[Recent rounds]\nReports from your recent scheduled rounds."), "{first_sent}");
    assert!(first_sent.contains("Round · Sweep") && first_sent.contains("Latest turn: completed."), "{first_sent}");

    world.say("And now?").await;
    let second_sent = world.last_sent();
    assert!(!second_sent.contains("[Recent rounds]"), "{second_sent}");
}
