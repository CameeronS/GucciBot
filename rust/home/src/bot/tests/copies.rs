//! The first start with what GucciBot 0.9.8 saved, on the computer that made the bots and on one with copies of them.

use super::*;

/// Opens what it saved. The round that watches the plan's limits is due on both computers.
async fn opened(old: &str) -> World {
    let mut world = World::new(|_, _| done("Okay.")).await;
    let mut settings: Value = serde_json::from_str(old).unwrap();
    let round = &mut settings["bots"]["bots"][0]["rounds"][0];
    (round["source"], round["next"]) = ("usage".into(), 0.into());
    write(world.folder.path().join("support/settings.json"), settings.to_string());
    write(
        world.folder.path().join("t3home/caches/codex.json"),
        r#"{"enabled": true, "instanceId": "codex",
            "usageLimits": {"checkedAt": "2026-03-04T08:30:00Z", "windows": [{"label": "Weekly", "usedPercent": 90}]}}"#,
    );
    world.open();
    world.wait("the start", |view| view.can_submit() && name(view) == "Overlord").await;
    world
}

fn saved(world: &World) -> Value {
    serde_json::from_str(&world.read("support/settings.json")).unwrap()
}

/// Whether the round that was due has run, once the app has looked for such rounds.
async fn has_run(world: &World) -> bool {
    tokio::time::sleep(Duration::from_secs(4)).await;
    let view = world.view();
    view.roster.get("first").unwrap().rounds[0].last.is_some()
}

/// What this computer changed in T3 Code beyond the bots' own chats.
fn put_away(world: &World) -> usize {
    let calls = |tool| world.server.calls(tool).into_iter().map(|call| call.args());
    let archived = calls("t3_thread_organize").filter(|it| it["action"] == "archive").count();
    archived + calls("t3_project_update").filter(|it| it["archived"] == true || it["title"] == "GucciBot sync").count()
}

#[tokio::test]
async fn the_computer_the_bots_live_on_goes_on_as_before() {
    let world = opened(include_str!("v0.9.8/mac.json")).await;
    let view = world.view();
    let threads: Vec<_> = view.roster.bots().iter().map(|bot| bot.thread.as_deref()).collect();
    assert_eq!(threads, [Some("overlord-on-mac"), Some("egg-on-mac"), Some("potato-on-mac"), None, None]);
    assert_eq!(view.lives_on.keys().collect::<Vec<_>>(), ["bugsy", "w"]);
    assert_eq!(last(&world.say("Hello").await), "Okay.");
    assert!(world.sent_to("overlord-on-mac").last().unwrap().starts_with("Hello"));
    assert!(has_run(&world).await);
    assert_eq!(put_away(&world), 0);
}

#[tokio::test]
async fn a_copy_can_be_talked_to_here_and_leaves_the_rounds_to_its_own_computer() {
    let mut world = opened(include_str!("v0.9.8/pc.json")).await;
    let old: Value = serde_json::from_str(include_str!("v0.9.8/pc.json")).unwrap();
    assert_eq!(world.view().roster.bots().len(), 5);
    let shown = json!(world.view());
    let homes: Vec<_> = shown["bots"].as_array().unwrap().iter().map(|bot| bot["livesOn"].as_str()).collect();
    assert_eq!(homes, [Some("Mac"), None, Some("Mac"), Some("Mac"), Some("another computer")]);

    // In a chat of its own, and not in the Mac's.
    assert_eq!(last(&world.say("Hello").await), "Okay.");
    assert!(world.sent_to("overlord-on-mac").is_empty());
    assert!(world.server.calls("t3_thread_read").iter().all(|call| call.args()["environmentId"].is_null()));
    world.act(Act::RunRound { id: "first".into(), round: "morning-news".into() });
    assert!(!has_run(&world).await);
    assert_eq!(put_away(&world), 0);

    // The next start is no different, and the older version finds what it left.
    world.open();
    world.wait("the next start", |view| view.can_submit() && view.lives_on.len() == 4).await;
    world.act(Act::Delete { id: "potato".into() });
    world.wait("no Potato", |view| view.roster.bots().len() == 4 && view.lives_on.len() == 3).await;
    world.until("the save", || saved(&world)["livesOn"].get("potato").is_none()).await;
    assert!(["sync", "environments", "connectUrl"].iter().all(|key| saved(&world)[*key] == old[*key]));
}
