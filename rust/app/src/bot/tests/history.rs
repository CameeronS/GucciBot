use super::*;
use crate::view::Earlier;

async fn long_chat() -> World {
    let mut world = World::new(|_, _| done("Yes.")).await;
    let file = "support/settings.json";
    let mut settings: Value = serde_json::from_str(&world.read(file)).unwrap();
    let waffle = &mut settings["bots"]["bots"][1];
    (waffle["thread"], waffle["taught"]) = ("paged".into(), lesson("").into());
    write(world.folder.path().join(file), settings.to_string());
    world.threads.sent.lock().unwrap().extend((1..=90).map(|i| ("paged".into(), format!("Question {i}"))));
    world.open();
    world.wait("the start", View::can_submit).await;
    world.act(switch("w"));
    world.wait("Waffle's page", |view| name(view) == "Waffle" && view.can_submit() && view.earlier.is_some()).await;
    world
}

#[tokio::test(flavor = "multi_thread")]
async fn earlier_turns_appear_once_and_the_latest_page_survives_a_restart() {
    let mut world = long_chat().await;
    let first = world.view();
    assert!(first.lines.len() < 60 && last(&first) == "Yes.");
    let mut page = first.clone();
    while page.earlier.is_some() {
        world.act(Act::LoadEarlier { id: "w".into() });
        let after = world.wait("older turns", |view| view.lines.len() > page.lines.len()).await;
        assert!(after.lines.ends_with(&page.lines));
        page = after;
    }
    let questions: Vec<_> = (1..=90).map(|i| format!("Question {i}")).collect();
    assert_eq!(texts(&page).into_iter().step_by(2).collect::<Vec<_>>(), questions);
    assert!(world.server.calls("t3_thread_read").iter().any(|call| call.args()["beforePosition"].is_number()));

    world.act(switch("first"));
    world.wait("back to GucciBot", |view| name(view) == "GucciBot" && view.can_submit()).await;
    world.open();
    world.wait("reopened", View::can_submit).await;
    world.threads.held.lock().unwrap().push("paged".into());
    world.threads.sent.lock().unwrap().push(("paged".into(), "New message".into()));
    world.act(switch("w"));
    let cached = world.wait("the saved page", |view| name(view) == "Waffle" && !view.lines.is_empty()).await;
    assert_eq!(texts(&cached), texts(&first));
    world.threads.held.lock().unwrap().clear();
    let new = world.wait("fresh messages", |view| texts(view).contains(&"New message")).await;
    assert_eq!(
        new.lines.iter().find(|line| line.text == "Question 90").unwrap().id,
        cached.lines.iter().find(|line| line.text == "Question 90").unwrap().id
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn starting_over_does_not_show_the_saved_conversation_again() {
    let world = long_chat().await;
    world.act(Act::NewConversation);
    world.wait("a new chat", |view| view.can_submit() && view.lines.is_empty() && view.earlier.is_none()).await;
    world.act(switch("first"));
    world.wait("GucciBot", |view| name(view) == "GucciBot" && view.can_submit()).await;
    let before = world.views().len();
    world.act(switch("w"));
    world.wait("Waffle", |view| name(view) == "Waffle" && view.can_submit()).await;
    assert!(world.views()[before..].iter().all(|view| view.lines.is_empty() && view.earlier.is_none()));
}

#[tokio::test(flavor = "multi_thread")]
async fn retry_uses_the_same_cursor_and_a_late_page_cannot_land_in_another_chat() {
    let world = long_chat().await;
    let earlier = || world.act(Act::LoadEarlier { id: "w".into() });
    let requests = || {
        world.server.calls("t3_thread_read").iter().filter_map(|call| call.args()["beforePosition"].as_i64()).collect::<Vec<_>>()
    };
    world.threads.is_failing.store(true, SeqCst);
    while requests().is_empty() {
        let before = world.view();
        earlier();
        world
            .wait("the next page or retry", |view| view.lines.len() > before.lines.len() || view.earlier == Some(Earlier::Failed))
            .await;
    }
    let failed = world.wait("retry", |view| view.earlier == Some(Earlier::Failed)).await;
    world.threads.is_failing.store(false, SeqCst);
    world.threads.held.lock().unwrap().push("paged".into());
    earlier();
    earlier();
    let loading = world.wait("retrying", |view| view.earlier == Some(Earlier::Loading)).await;
    assert_eq!(loading.lines, failed.lines);
    world.act(switch("first"));
    world.wait("GucciBot", |view| name(view) == "GucciBot" && view.can_submit()).await;
    world.threads.held.lock().unwrap().clear();
    let view = world.say("Hi").await;
    assert_eq!(texts(&view), ["Hi", "Yes."]);
    assert_eq!(view.earlier, None);
    let attempts = requests();
    assert_eq!(attempts, [attempts[0], attempts[0]]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_completed_reply_is_visible_while_its_thread_is_unavailable() {
    let world = World::start(|_, _| done("Just finished.")).await;
    world.say("Status?").await;
    world.act(switch("w"));
    world.wait("Waffle", |view| name(view) == "Waffle" && view.can_submit()).await;
    world.threads.held.lock().unwrap().push("main".into());
    world.act(switch("first"));
    let view = world.wait("the saved reply", |view| name(view) == "GucciBot").await;
    world.threads.held.lock().unwrap().clear();
    assert_eq!(texts(&view), ["Status?", "Just finished."]);
}

#[tokio::test]
async fn loading_another_chat_during_a_call_leaves_the_callers_lines_alone() {
    let world = long_chat().await;
    world.act(switch("first"));
    world.wait("GucciBot", |view| name(view) == "GucciBot" && view.can_submit()).await;
    world.act(Act::StartCall);
    let caller = world.wait("the call", |view| view.phase == Phase::Listening).await;
    world.act(switch("w"));
    let opened = world.wait("looking at Waffle", |view| view.shown().id == "w" && view.earlier == Some(Earlier::Ready)).await;
    let recent = opened.glance.unwrap().lines.unwrap();
    world.act(Act::LoadEarlier { id: "w".into() });
    let older = world
        .wait("Waffle's earlier turns", |view| {
            view.glance.as_ref().and_then(|glance| glance.lines.as_ref()).is_some_and(|lines| lines.len() > recent.len())
        })
        .await;
    assert_eq!(name(&older), "GucciBot");
    assert_eq!(older.lines, caller.lines);
    assert!(older.glance.unwrap().lines.unwrap().ends_with(&recent));
    world.act(switch("first"));
    let back = world.wait("back to the call", |view| view.glance.is_none()).await;
    assert_eq!(back.earlier, None);
}

#[tokio::test]
async fn reconnect_replaces_the_cached_timeline_without_replaying_tools() {
    let mut world = World::start(|_, _| done("Build complete.")).await;
    let live = world.say("Check my build").await;
    assert_eq!(texts(&live), ["Check my build", "", "Build complete."]);
    let timeline = &json!(live)["lines"][1]["kind"];
    assert_eq!(timeline["name"].as_array().unwrap().len(), 1);
    assert_eq!(timeline["name"][0]["status"], "succeeded");
    assert!(!world.read("support/pages/first.json").contains("HIDDEN"));
    world.answer(|_, _| done("Refreshed."));
    world.open();
    let fresh = world.wait("new snapshot", |view| last(view) == "Refreshed.").await;
    assert_eq!(texts(&fresh), ["Check my build", "", "Refreshed."]);
    assert_eq!(&json!(fresh)["lines"][1]["kind"], timeline);
    assert_eq!(world.sent_to("main").len(), 1);
    assert!(world.pretend.heard().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn archive_includes_turns_before_the_latest_page() {
    let world = long_chat().await;
    assert!(!texts(&world.view()).contains(&"Question 1"));
    world.act(Act::NewChat { bot: "w".into(), thread: "paged".into() });
    let view = world.wait("archived", |v| v.can_submit() && v.lines.is_empty()).await;
    assert_eq!(view.roster.current().archived_chats[0].title, "Question 1");
    let file = fs::read_dir(world.folder.path().join("support/history/w")).unwrap().next().unwrap().unwrap().path();
    let chat: Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    assert_eq!(chat["messages"].as_array().unwrap().len(), 180);
    assert_eq!(chat["messages"][178]["User"], "Question 90");
}
