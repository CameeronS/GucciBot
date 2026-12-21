use super::*;

fn current(world: &World) -> String {
    world.view().roster.current().thread.clone().unwrap()
}

fn delete_archive(world: &World, bot: &str, thread: &str) {
    world.act(serde_json::from_value(json!({"do":"deleteHistory", "bot":bot, "thread":thread, "archived":true})).unwrap());
}

fn click(world: &World, action: &str, bot: &str, thread: &str) {
    world.act(serde_json::from_value(json!({"do":action, "bot":bot, "thread":thread})).unwrap());
}

async fn reset(world: &World, action: &str) -> View {
    let before = current(world);
    click(world, action, &world.view().roster.current().id, &before);
    world
        .wait("new chat", |v| {
            v.can_submit() && v.lines.is_empty() && v.roster.current().thread.as_ref().is_some_and(|id| id != &before)
        })
        .await
}

async fn enable(world: &World) {
    world.act(serde_json::from_value(json!({"do":"autoChats", "bot":"first", "on":true})).unwrap());
    world.wait("auto chats", |v| v.roster.current().auto_chats).await;
}

#[tokio::test]
async fn legacy_chats_are_searchable_only_by_the_owner_and_stay_deleted_after_restart() {
    let mut world = World::start(|_, _| done("Okay.")).await;
    assert!(!world.view().roster.current().auto_chats);
    world.say("violet kite").await;
    let before = world.view().roster.current().clone();
    let new = reset(&world, "newChat").await;
    assert_eq!(json!(new)["bots"][0]["archivedChats"], json!([{"thread":"main","title":"violet kite"}]));
    let bot = new.roster.current();
    assert_eq!((&bot.name, &bot.voice, &bot.job, &bot.rules), (&before.name, &before.voice, &before.job, &before.rules));
    click(&world, "deleteHistory", "first", "main");
    world.say("green boat").await;
    assert!(!world.sent_to(&current(&world))[0].contains("violet kite"));
    reset(&world, "newChat").await;
    world.act(switch("w"));
    world.wait("Waffle", |v| name(v) == "Waffle" && v.can_submit()).await;
    delete_archive(&world, "first", "main");
    world.act(serde_json::from_value(json!({"do":"autoChats", "bot":"first", "on":true})).unwrap());
    world.say("What was in my previous chat about a kite?").await;
    assert!(!world.sent_to(&current(&world))[0].contains("violet kite"));
    world.act(switch("first"));
    world.wait("GucciBot", |v| name(v) == "GucciBot" && v.can_submit()).await;
    world.open();
    world.wait("reopened", View::can_submit).await;
    world.say("What was in my previous chat about a kite?").await;
    assert!(world.sent_to(&current(&world)).last().unwrap().contains("violet kite"));
    assert!(!world.view().roster.current().auto_chats);
    delete_archive(&world, "first", "main");
    world.wait("one remaining", |v| v.roster.current().archived_chats.len() == 1).await;
    assert!(!world.view().lines.is_empty());
    world.open();
    world.wait("reopened", View::can_submit).await;
    world.say("What was in my previous chat about a kite?").await;
    let sent = world.sent_to(&current(&world)).pop().unwrap();
    assert!(!sent.contains("violet kite") && sent.contains("green boat"));
    assert!(!world.read("support/chats/first.json").contains("violet kite"));
    assert_eq!(fs::read_dir(world.folder.path().join("support/history/first")).unwrap().count(), 1);
}

#[tokio::test]
async fn rotation_saves_notes_once_and_keeps_other_chats_and_settings() {
    let mut world = World::start(|_, _| done("Finished the lighthouse.")).await;
    enable(&world).await;
    world.open();
    let reopened = world.wait("reopened", View::can_submit).await;
    assert!(reopened.roster.current().auto_chats);
    assert!(!reopened.roster.get("w").unwrap().auto_chats);
    world.say(&format!("silver bell {}", "x".repeat(65536))).await;
    let v = world.wait("rotated", |v| v.lines.is_empty() && v.can_submit()).await;
    assert_eq!(v.roster.current().archived_chats.len(), 1);
    let next = current(&world);
    world.open();
    world.wait("reopened", View::can_submit).await;
    assert_eq!(current(&world), next);
    world.say("Continue.").await;
    let note = world.sent_to(&next).pop().unwrap();
    assert!(note.contains("silver bell") && note.contains("Finished the lighthouse."));
    world.say("Next.").await;
    assert!(!world.sent_to(&next).last().unwrap().contains("silver bell"));
    reset(&world, "deleteHistory").await;
    world.open();
    let reopened = world.wait("reopened", View::can_submit).await;
    assert!(reopened.lines.is_empty() && reopened.roster.current().auto_chats);
    assert_eq!(reopened.roster.current().archived_chats.len(), 1);
    delete_archive(&world, "first", "main");
    world.wait("erased", |v| v.roster.current().archived_chats.is_empty()).await;
    world.say("Recall the previous chat.").await;
    assert!(!world.sent_to(&current(&world))[0].contains("silver bell"));
    assert_eq!(fs::read_dir(world.folder.path().join("support/history/first")).unwrap().count(), 0);
}

#[tokio::test]
async fn failed_notes_keep_the_long_chat_active() {
    let world = World::start(|_, _| done("Okay.")).await;
    world.say(&"x".repeat(65536)).await;
    assert_eq!(current(&world), "main");
    enable(&world).await;
    write(world.folder.path().join("support/history"), "blocked");
    let view = world.say("Still here?").await;
    assert!(view.problem.is_some() && view.roster.current().archived_chats.is_empty());
    assert_eq!(current(&world), "main");
    assert_eq!(last(&view), "Okay.");
    assert!(world.server.calls("t3_thread_organize").iter().all(|call| call.args()["action"] != "archive"));
}

#[cfg(feature = "direct")]
#[tokio::test(flavor = "multi_thread")]
async fn direct_deletion_removes_the_local_transcript_across_runners_and_restarts() {
    use crate::view::Runner;
    let mut world = direct::world().await;
    world.say("old violet kite").await;
    direct::run_with(&world, Runner::Claude).await;
    world.say("old red bicycle").await;
    let source = current(&world);
    let path = world.folder.path().join(format!("support/direct/{source}.json"));
    assert!(path.exists());
    reset(&world, "newChat").await;
    world.say("What was in my previous chat?").await;
    let said = world.read("claude.said");
    let recalled = said.lines().find(|line| line.contains("previous chat?")).unwrap();
    assert!(recalled.contains("old violet kite") && recalled.contains("old red bicycle"), "{recalled}");
    delete_archive(&world, "first", &source);
    world.wait("archive removed", |v| v.roster.current().archived_chats.is_empty()).await;
    assert!(!path.exists());
    world.open();
    world.wait("reopened", View::can_submit).await;
    world.say("Recall the previous chat again").await;
    let said = world.read("claude.said");
    let fresh = said.lines().find(|line| line.contains("previous chat again")).unwrap();
    assert!(!fresh.contains("old violet kite") && !fresh.contains("old red bicycle"));
    let live = current(&world);
    assert!(!world.read(&format!("support/direct/{live}.json")).contains("old red bicycle"));
    world.say("green fern").await;
    reset(&world, "deleteHistory").await;
    assert!(!world.folder.path().join(format!("support/direct/{live}.json")).exists());
    world.open();
    let v = world.wait("reopened", View::can_submit).await;
    assert!(v.lines.is_empty());
    assert!(direct::run_with(&world, Runner::T3Code).await.lines.is_empty());
}

#[tokio::test]
async fn a_failed_cache_removal_does_not_report_a_successful_deletion() {
    let world = World::start(|_, _| done("Still here.")).await;
    world.say("Keep until confirmed").await;
    let page = world.folder.path().join("support/pages/first.json");
    fs::remove_file(&page).unwrap();
    fs::create_dir(&page).unwrap();
    click(&world, "deleteHistory", "first", "main");
    let view = world.wait("cache error", |view| view.problem.is_some()).await;
    assert_eq!(view.roster.current().thread.as_deref(), Some("main"));
    assert_eq!(last(&view), "Still here.");
}

#[tokio::test]
async fn a_full_page_rotates_once_and_ignores_a_repeated_request_for_the_old_chat() {
    let world = World::start(|_, _| done("Okay.")).await;
    enable(&world).await;
    for i in 1..guccibot_core::brain::PAGE_TURNS {
        world.say(&format!("Turn {i}")).await;
        assert_eq!(current(&world), "main");
    }
    world.say("Last turn").await;
    let rotated = world.wait("full page rotated", |v| v.can_submit() && v.lines.is_empty()).await;
    assert_eq!(rotated.roster.current().archived_chats.len(), 1);
    click(&world, "newChat", "first", "main");
    let next = world.say("Continue").await;
    assert_eq!(next.roster.current().thread, rotated.roster.current().thread);
    assert_eq!(next.roster.current().archived_chats.len(), 1);
    assert!(world.sent_to(&current(&world)).last().unwrap().contains("Last turn"));
}
