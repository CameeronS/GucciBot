use super::*;

async fn busy() -> World {
    let world = World::start(|_, _| running("One moment.\n")).await;
    world.submit("First");
    let view = world.wait("the reply", |view| last(view) == "One moment.").await;
    assert_eq!(json!(view)["canSubmit"], true);
    world
}

fn resume() -> Act {
    Act::ResumeQueue { bot: "first".into() }
}

#[tokio::test]
async fn the_queue_drains_in_order_without_touching_the_next_draft() {
    let world = busy().await;
    world.submit("Second");
    world.submit("Third");
    world.act(Act::Type { bot: "first".into(), text: "Still writing".into() });
    let view = world.wait("both queued", |view| view.draft.queued.len() == 2).await;
    assert_eq!(view.draft.queued[0].text, "Second");
    assert_eq!(view.draft.queued[1].text, "Third");
    assert_eq!(world.sent_to("main").len(), 1);
    world.answer(|_, _| done("Okay."));
    let done = world.wait("all three", |view| view.can_submit() && view.lines.len() == 6).await;
    assert_eq!(texts(&done), ["First", "Okay.", "Second", "Okay.", "Third", "Okay."]);
    assert_eq!(done.draft.text, "Still writing");
    assert_eq!(done.draft.revision, view.draft.revision);
    assert!(done.draft.queued.is_empty());
    assert_eq!(world.sent_to("main").len(), 3);
}

#[tokio::test]
async fn what_is_sent_is_what_the_user_saw_and_only_once() {
    let world = busy().await;
    let revision = world.view().draft.revision;
    let send = |bot: &str, text: &str, revision| {
        world.act(Act::Submit { bot: bot.into(), text: text.into(), revision, turn: None, asked: None });
    };
    world.act(Act::Type { bot: "first".into(), text: "The start of".into() });
    // On a slow link they can press Enter again before the page shows that it's gone.
    send("first", "The start of it, and the end", revision);
    send("first", "The start of it, and the end", revision);
    world.act(Act::Type { bot: "first".into(), text: "Next".into() });
    send("first", "The start of it, and the end", revision);
    let view = world.see("the queue", |view| view.draft.text == "Next").await;
    let queued: Vec<&str> = view.draft.queued.iter().map(|it| it.text.as_str()).collect();
    assert_eq!(queued, ["The start of it, and the end"]);
    // It's for the bot whose chat they were in.
    send("z", "For Zebra", 0);
    assert_eq!(world.now().await.draft, view.draft);
}

#[tokio::test]
async fn edit_and_remove_use_the_message_id_and_keep_its_images_and_thread() {
    let world = busy().await;
    world.wait("the threads", |view| !view.contacts.is_empty()).await;
    world.act(Act::TalkTo { thread: Some(ThreadRef { id: "dash".into(), environment: None }) });
    let picture = support::image("a.png");
    world.bot().attach(vec![Attachment { name: "pasted".into(), data: picture.data.to_vec() }]).await;
    world.wait("the image", |view| !view.draft.is_importing() && view.draft.images.len() == 1).await;
    world.submit("Look");
    world.act(Act::TalkTo { thread: None });
    world.submit("Remove this");
    let view = world.wait("both queued", |view| view.draft.queued.len() == 2).await;
    let first = &view.draft.queued[0];
    assert_eq!(json!(first)["contact"]["name"], "Dashboard");
    assert_eq!(world.bot().image(&first.images[0].id), Some(("image/png", picture.data.clone())));

    let edit = Act::EditQueued { id: first.id.clone() };
    world.act(Act::Type { bot: "first".into(), text: "Busy".into() });
    world.act(edit.clone());
    world.act(Act::RemoveQueued { id: view.draft.queued[1].id.clone() });
    let view = world.wait("one remains", |view| view.draft.queued.len() == 1).await;
    assert_eq!(view.draft.text, "Busy");
    assert_eq!(view.draft.queued[0].id, first.id);

    world.act(Act::Type { bot: "first".into(), text: " ".into() });
    world.act(edit.clone());
    let view = world.wait("the draft", |view| view.draft.text == "Look").await;
    assert_eq!(view.contact, first.contact);
    assert_eq!(view.draft.images, first.images);
    world.submit("Look again");
    world.act(Act::TalkTo { thread: None });
    world.act(edit);
    world.wait("the edit", |view| view.draft.queued.len() == 1 && view.contact.is_none()).await;
    world.answer(|_, _| done("Okay."));
    let view = world.wait("the edited reply", |view| view.can_submit() && view.lines.len() == 4).await;
    assert_eq!(texts(&view), ["First", "Okay.", "Look again", "Okay."]);
    assert_eq!(world.server.calls("t3_thread_send_attachments").len(), 1);
    assert!(world.last_sent().contains("[Talking to]\n\"Dashboard\" [dash]"));
    assert!(view.contact.is_none());
}

#[tokio::test]
async fn stop_pauses_until_a_new_send_or_resume_and_a_switch_cannot_redirect_it() {
    let world = busy().await;
    world.submit("Second");
    world.stop();
    let stopped = world.wait("the pause", |view| view.can_submit() && view.draft.is_paused).await;
    assert_eq!(stopped.draft.queued[0].text, "Second");
    world.answer(|_, _| done("Okay."));
    world.act(switch("z"));
    let other = world.wait("Zebra", |view| name(view) == "Zebra" && view.can_submit()).await;
    assert!(other.draft.queued.is_empty());
    world.act(resume());
    world.act(switch("first"));
    let view = world.wait("the paused queue", |view| name(view) == "GucciBot" && view.can_submit()).await;
    assert_eq!(view.draft.queued, stopped.draft.queued);
    assert!(view.draft.is_paused);
    assert_eq!(world.sent_to("main").len(), 1);
    world.submit("Before that");
    world.wait("the queue", |view| view.can_submit() && view.draft.queued.is_empty()).await;
    let sent = world.sent_to("main");
    assert_eq!(sent.len(), 3);
    assert!(sent[1].starts_with("Before that") && sent[2].starts_with("Second"));
}

#[tokio::test]
async fn late_actions_from_another_chat_cannot_send_the_current_draft_or_queue() {
    let world = busy().await;
    world.submit("Second");
    world.act(Act::Type { bot: "first".into(), text: "Still private".into() });
    world.send_draft("z");
    world.stop();
    let stopped = world.wait("the pause", |view| view.can_submit() && view.draft.is_paused).await;
    assert_eq!(stopped.draft.queued.len(), 1);
    assert_eq!(stopped.draft.text, "Still private");
    world.answer(|_, _| done("Okay."));
    world.act(Act::ResumeQueue { bot: "z".into() });
    world.send_draft("z");
    world.act(Act::RemoveQueued { id: stopped.draft.queued[0].id.clone() });
    let view = world.wait("the removal", |view| view.can_submit() && view.draft.queued.is_empty()).await;
    assert_eq!(view.draft.text, "Still private");
    assert_eq!(world.sent_to("main").len(), 1);
}

#[tokio::test]
async fn a_failed_queued_send_can_resume_without_losing_the_draft() {
    let world = busy().await;
    world.submit("Second");
    world.submit("Third");
    world.act(Act::Type { bot: "first".into(), text: "Later".into() });
    let before = world.wait("the queue", |view| view.draft.queued.len() == 2).await;
    world.threads.is_failing.store(true, SeqCst);
    world.answer(|_, _| done("Okay."));
    let failed = world.wait("the failure", |view| view.can_submit() && view.draft.is_paused).await;
    assert_eq!(failed.draft.queued, before.draft.queued);
    assert_eq!(failed.draft.text, "Later");
    assert!(failed.problem.is_some());
    world.threads.is_failing.store(false, SeqCst);
    world.act(resume());
    let view = world.wait("the retry", |view| view.can_submit() && view.lines.len() == 6).await;
    assert_eq!(texts(&view), ["First", "Okay.", "Second", "Okay.", "Third", "Okay."]);
    assert_eq!(view.draft.text, "Later");
}

#[tokio::test]
async fn a_queued_yes_never_confirms_deletion() {
    let world = busy().await;
    world.submit("Yes");
    world.wait("queued", |view| view.draft.queued.len() == 1).await;
    world.answer(|_, _| done("(delete Waffle)"));
    world.wait("the question", |view| view.can_submit() && view.draft.is_paused).await;
    world.act(resume());
    world.submit("No");
    let view = world.wait("the refusal", |view| view.can_submit() && view.draft.revision == 3).await;
    assert_eq!(names(&view), EVERYONE);
    assert_eq!(view.draft.queued[0].text, "Yes");
    assert!(view.draft.is_paused);
}

#[tokio::test]
async fn resume_rechecks_for_a_question_that_arrived_after_stop() {
    let world = busy().await;
    world.submit("Second");
    world.stop();
    world.wait("the pause", |view| view.can_submit() && view.draft.is_paused).await;
    world.threads.start("main", "Main", None);
    world.threads.started.lock().unwrap()[0]["pendingRequestCount"] = 1.into();
    world.act(resume());
    let view = world.wait("the question", |view| view.can_submit() && view.draft.is_paused && view.problem.is_some()).await;
    assert_eq!(view.draft.queued[0].text, "Second");
    assert_eq!(world.sent_to("main").len(), 1);
    world.threads.started.lock().unwrap().clear();
    world.answer(|_, _| done("Okay."));
    world.act(resume());
    world.wait("the reply", |view| view.can_submit() && view.draft.queued.is_empty()).await;
    assert_eq!(world.sent_to("main").len(), 2);
}

#[tokio::test]
async fn send_now_follows_the_run_t3_code_returns_and_keeps_the_draft() {
    let world = World::start(|_, text| if text.starts_with("First") { running("One moment.\n") } else { done("Revised.") }).await;
    world.submit("First");
    world.wait("can steer", |view| view.can_steer).await;
    world.submit("Change direction");
    let view = world.wait("the queue", |view| view.draft.queued.len() == 1).await;
    world.act(Act::Type { bot: "first".into(), text: "Still writing".into() });
    world.steer(view.draft.queued[0].id.clone());
    let view = world.wait("the replacement run", View::can_submit).await;
    assert_eq!(texts(&view), ["First", "One moment.", "Change direction", "Revised."]);
    assert_eq!(view.draft.text, "Still writing");
    assert!(view.draft.queued.is_empty() && !view.can_steer);
    assert_eq!(world.sent_to("main").len(), 2);
    assert_eq!(world.server.sends().last().unwrap().args()["mode"], "auto");
    assert!(world.last_sent().starts_with("Change direction\n\n[Typed message]"));
}

#[tokio::test]
async fn an_unconfirmed_steer_is_never_sent_again() {
    let world = busy().await;
    world.wait("can steer", |view| view.can_steer).await;
    world.threads.is_failing.store(true, SeqCst);
    world.act(Act::Type { bot: "first".into(), text: "Change direction".into() });
    world.send_now();
    let view = world.wait("uncertain delivery", |view| view.draft.problem.is_some()).await;
    assert!(view.draft.problem.unwrap().contains("may have arrived"));
    assert!(view.draft.queued.is_empty());
    world.threads.is_failing.store(false, SeqCst);
    world.answer(|_, _| done("Okay."));
    world.wait("the original reply", View::can_submit).await;
    let attempts = world
        .server
        .sends()
        .into_iter()
        .filter(|request| request.args()["message"].as_str().unwrap().starts_with("Change direction"))
        .count();
    assert_eq!(attempts, 1);
}

#[tokio::test]
async fn without_a_connection_even_a_steer_waits_for_the_reply() {
    let world = World::start(|_, _| done("Quick.")).await;
    world.threads.is_signed_out.store(true, SeqCst);
    write(world.folder.path().join("t3.hold"), "");
    world.submit("First");
    let view = world.wait("the command", |view| last(view) == "Thinking.").await;
    assert!(!view.can_steer && !view.is_connected);
    world.act(Act::Type { bot: "first".into(), text: "Wait for me".into() });
    world.send_now();
    world.wait("the queue", |view| view.draft.queued.len() == 1).await;
    assert!(!world.read("t3.said").contains("Wait for me"));
    fs::remove_file(world.folder.path().join("t3.hold")).unwrap();
    world.wait("both replies", |view| view.can_submit() && view.lines.len() == 4).await;
    assert_eq!(world.read("t3.said").matches("Wait for me").count(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_during_a_steer_preserves_only_the_unsent_messages() {
    let world = busy().await;
    world.wait("can steer", |view| view.can_steer).await;
    world.submit("Keep this");
    world.threads.is_slow.store(true, SeqCst);
    world.act(Act::Type { bot: "first".into(), text: "In flight".into() });
    world.send_now();
    world
        .until("the provider received the steer", || world.server.sends().iter().any(|request| request.args()["mode"] == "auto"))
        .await;
    world.stop();
    let view = world.wait("the pause", |view| view.can_submit() && view.draft.is_paused).await;
    world.threads.is_slow.store(false, SeqCst);
    assert_eq!(view.draft.queued.len(), 1);
    assert_eq!(view.draft.queued[0].text, "Keep this");
    assert!(view.draft.problem.unwrap().contains("may have arrived"));
    world.answer(|_, _| done("Okay."));
    world.act(resume());
    world.wait("the remaining reply", |view| view.can_submit() && view.draft.queued.is_empty()).await;
    assert_eq!(
        world
            .server
            .sends()
            .iter()
            .filter(|request| request.args()["message"].as_str().unwrap().starts_with("In flight"))
            .count(),
        1
    );
}
