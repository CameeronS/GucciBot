use super::*;
use guccibot_core::rounds::Source;

#[tokio::test]
async fn paused_round_checks_status_without_sending_anything_and_survives_restart() {
    let mut world = World::start(|_, _| done("hello")).await;
    let before = world.sent_to("main");
    world.act(Act::SaveRound {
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
    assert_eq!(round.next, checked.next);
    assert_eq!(world.sent_to("main"), before);
    world.open();
    let after = world.wait("reopened", View::can_submit).await;
    assert_eq!(after.roster.current().rounds[0], *checked);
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
    assert_eq!(last(&view), "Sweep: Latest turn: completed.");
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
    assert!(world.sent_to("mine").is_empty() && world.sent_to("other").is_empty());
}
