//! Going from one chat to another.

use super::*;

/// The user is with Zebra, and T3 Code takes its time to say what's in GucciBot's chat.
async fn slow() -> World {
    let world = World::start(|_, _| done("Okay.")).await;
    world.say("Hello").await;
    world.act(switch("z"));
    world.wait("Zebra", |view| name(view) == "Zebra" && view.can_submit()).await;
    world.threads.held.lock().unwrap().push("main".into());
    world
}

async fn open(world: &World) -> View {
    world.act(switch("first"));
    world.wait("the switch", |view| name(view) == "GucciBot").await
}

async fn opened(world: &World) -> View {
    world.threads.held.lock().unwrap().clear();
    world.wait("GucciBot's chat", |view| name(view) == "GucciBot" && view.can_submit()).await
}

#[tokio::test(flavor = "multi_thread")]
async fn opening_a_chat_leaves_the_rest_of_the_window_as_it_is() {
    let world = slow().await;
    let before = json!(world.view());
    world.changes.lock().unwrap().clear();
    open(&world).await;
    assert_eq!(texts(&opened(&world).await), ["Hello", "Okay."]);
    for view in world.views() {
        let view = json!(view);
        for part in ["isUsable", "canSubmit", "mood", "status"] {
            assert_eq!(view[part], before[part], "{part} while {}", view["phase"]);
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_sent_while_a_chat_opens_goes_out_once_it_is_there() {
    let world = slow().await;
    open(&world).await;
    world.submit("One more thing");
    let view = world.wait("the message", |view| view.draft.text.is_empty() && view.draft.revision > 0).await;
    assert_eq!(texts(&view), ["Hello", "Okay."]);
    opened(&world).await;
    let view = world.wait("the reply", |view| view.can_submit() && view.lines.len() == 4).await;
    assert_eq!(texts(&view), ["Hello", "Okay.", "One more thing", "Okay."]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_last_chat_the_user_picked_is_the_one_that_opens() {
    let world = slow().await;
    open(&world).await;
    world.act(switch("w"));
    world.act(switch("z"));
    world.wait("Zebra", |view| name(view) == "Zebra" && view.can_submit()).await;
    world.threads.held.lock().unwrap().clear();
    let view = world.say("Hi Zebra").await;
    assert_eq!((name(&view), texts(&view)), ("Zebra", vec!["Hi Zebra", "Okay."]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_sent_while_a_chat_opens_goes_before_the_ones_that_were_stopped() {
    let world = World::start(|_, _| running("One moment.\n")).await;
    world.submit("First");
    world.wait("the reply", |view| last(view) == "One moment.").await;
    world.submit("Second");
    world.act(switch("z"));
    world.wait("Zebra", |view| name(view) == "Zebra" && view.can_submit()).await;
    world.threads.held.lock().unwrap().push("main".into());
    world.answer(|_, _| done("Okay."));
    open(&world).await;
    world.submit("Before that");
    world.wait("the queue", |view| view.draft.queued.len() == 2).await;
    world.threads.held.lock().unwrap().clear();
    world.wait("all of them", |view| view.can_submit() && view.draft.queued.is_empty() && world.sent_to("main").len() == 3).await;
    let sent = world.sent_to("main");
    assert!(sent[1].contains("Before that") && sent[2].contains("Second"), "{sent:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chat_that_was_opened_twice_ignores_the_first_answer() {
    let world = slow().await;
    world.threads.held.lock().unwrap().clear();
    world.threads.is_late.store(true, SeqCst);
    *world.threads.late.lock().unwrap() = Some("main".into());
    open(&world).await;
    world.until("the first read", || world.threads.late.lock().unwrap().is_none()).await;
    world.act(switch("z"));
    world.wait("Zebra", |view| name(view) == "Zebra" && view.can_submit()).await;
    open(&world).await;
    opened(&world).await;
    world.answer(|_, message| if message.contains("Count") { running("One. Two.\n") } else { done("Okay.") });
    world.submit("Count to ten");
    world.wait("the reply", |view| last(view) == "One. Two.").await;
    world.changes.lock().unwrap().clear();
    world.threads.is_late.store(false, SeqCst);
    tokio::time::sleep(Duration::from_millis(300)).await;
    world.answer(|_, message| done(if message.contains("Count") { "One. Two. Three." } else { "Okay." }));
    let view = world.wait("the whole reply", |view| view.can_submit()).await;
    assert_eq!(texts(&view), ["Hello", "Okay.", "Count to ten", "One. Two. Three."]);
    assert!(world.views().iter().all(|view| view.lines.len() == 4));
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_changed_while_a_chat_opens_leave_it_opening() {
    let world = slow().await;
    open(&world).await;
    world.changes.lock().unwrap().clear();
    world.act(Act::ChooseVoice { name: world.view().voices.iter().find(|it| *it != "Harper").unwrap().clone() });
    world.act(Act::ChangeJob { id: "first".into(), job: "Bakes".into() });
    world.wait("the job", |view| view.roster.current().job == "Bakes").await;
    assert_eq!(texts(&opened(&world).await), ["Hello", "Okay."]);
    assert!(world.views().iter().all(|view| view.phase.is_usable() && view.phase != Phase::Speaking));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_conversation_stays_empty_when_the_old_one_was_still_opening() {
    let world = slow().await;
    open(&world).await;
    world.act(Act::NewConversation);
    world.wait("a clean start", |view| view.can_submit() && world.read("t3.log").matches("thread start").count() == 2).await;
    world.changes.lock().unwrap().clear();
    opened(&world).await;
    let view = world.say("Hello again").await;
    assert_eq!(texts(&view), ["Hello again", "Okay."]);
    assert!(world.views().iter().all(|view| !texts(view).contains(&"Hello")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bot_deleted_while_its_chat_opens_starts_no_conversation() {
    let world = slow().await;
    open(&world).await;
    world.act(Act::Delete { id: "first".into() });
    world.wait("another bot", |view| !names(view).contains(&"GucciBot") && view.can_submit()).await;
    world.until("the old chat put away", || !world.server.calls("t3_thread_organize").is_empty()).await;
    world.threads.held.lock().unwrap().clear();
    world.say("Hi").await;
    assert_eq!(world.read("t3.log").matches("thread start").count(), 2, "only for Zebra and Waffle");
}
