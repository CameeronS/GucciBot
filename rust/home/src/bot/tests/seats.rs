//! Two devices of one user with the same bots.

use guccibot_core::{orders::ThreadRef, question::Picked, watcher::News};

use super::{super::listening::Call, *};
use crate::{
    speech::{FromDevice, Report, Take},
    view::Attention,
};

const BUSY: &str = "One moment.\n";

fn is_called(view: &View, expected: &str) -> bool {
    name(view) == expected && view.can_submit()
}

impl World {
    /// A phone with this bot's chat open.
    pub(super) async fn phone_at(&self, bot: &str) -> Device {
        let phone = self.other("phone");
        phone.act(switch(bot));
        phone.wait("the phone", |view| view.roster.current().id == bot && view.can_submit()).await;
        phone
    }
}

/// The desk and a phone with the same chat open, or with this bot's.
async fn with_phone(bot: &str, script: impl Fn(&str, &str) -> Reply + Send + 'static) -> (World, Device) {
    let world = World::start(script).await;
    let phone = world.phone_at(bot).await;
    (world, phone)
}

/// Still at it until the test says otherwise.
fn at_work(_: &str, _: &str) -> Reply {
    running(BUSY)
}

fn type_in(device: &Device, bot: &str, text: &str) {
    device.act(Act::Type { bot: bot.into(), text: text.into() });
}

// MARK: Two bots

#[tokio::test]
async fn two_devices_talk_to_two_bots_at_once() {
    let (world, phone) = with_phone("z", at_work).await;
    world.submit("From the desk");
    phone.submit("From the phone");
    let is_thinking = |view: &View| view.phase == Phase::Thinking && view.lines.len() == 2;
    world.see("the desk's bot at work", is_thinking).await;
    phone.see("the phone's bot at work", is_thinking).await;
    // Both are at it now, and neither device shows anything of the other.
    type_in(&world, "first", "Desk draft");
    type_in(&phone, "z", "Phone draft");
    let (desk_view, phone_view) = (world.now().await, phone.now().await);
    assert_eq!((name(&desk_view), texts(&desk_view)), ("GucciBot", vec!["From the desk", BUSY.trim()]));
    assert_eq!((name(&phone_view), texts(&phone_view)), ("Zebra", vec!["From the phone", BUSY.trim()]));
    assert_eq!((desk_view.draft.text.as_str(), phone_view.draft.text.as_str()), ("Desk draft", "Phone draft"));
    assert_eq!((json!(desk_view)["bots"][2]["activity"].clone(), json!(phone_view)["bots"][0]["activity"].clone()), {
        let typing = json!("typing");
        (typing.clone(), typing)
    });

    // One reply ends. The other goes on.
    world.answer(|thread, _| if thread == "main" { done("For the desk.") } else { running(BUSY) });
    let view = world.see("the desk's reply", |view| view.phase == Phase::Ready).await;
    assert_eq!(texts(&view), ["From the desk", "For the desk."]);
    assert_eq!(phone.now().await.phase, Phase::Thinking);
    world.answer(|_, _| done("For the phone."));
    let view = phone.see("the phone's reply", |view| view.phase == Phase::Ready).await;
    assert_eq!((texts(&view), view.draft.text.as_str()), (vec!["From the phone", "For the phone."], "Phone draft"));
    assert_eq!(texts(&world.now().await), ["From the desk", "For the desk."]);
}

#[tokio::test]
async fn a_call_is_only_on_the_device_that_started_it() {
    let (world, phone) = with_phone("z", |_, _| done("Okay.")).await;
    world.call().await;
    let view = phone.now().await;
    assert_eq!((view.phase.clone(), view.is_hands_free, phone.pretend.microphone()), (Phase::Ready, false, None));
    assert_eq!(texts(&phone.say("Hello Zebra").await), ["Hello Zebra", "Okay."]);
    phone.call().await;
    world.act(Act::ToggleMute);
    world.see("the mute", |view| view.is_muted).await;
    assert!(!phone.now().await.is_muted && phone.pretend.microphone() == Some(true));
    phone.act(Act::HangUp);
    phone.see("the end", |view| !view.is_hands_free).await;
    assert!(world.now().await.is_hands_free);
    world.until("the microphone to close", || world.pretend.microphone().is_none()).await;
    world.act(Act::ToggleMute);
    world.until("the microphone", || world.pretend.microphone() == Some(true)).await;
    world.tell("Are you still there?").await;
    world.hears("Okay.").await;
    assert!(phone.pretend.heard().is_empty());
}

#[tokio::test]
async fn each_device_has_its_own_preferences() {
    let (mut world, phone) = with_phone("z", |_, _| done("Okay.")).await;
    phone.act(Act::ChooseTheme { theme: Theme::Dark });
    phone.act(Act::ChoosePause { pause: Pause::Long });
    phone.act(Act::SpeakUp { on: false });
    phone.act(Act::ChooseShortcut { keys: Some("Control+Alt+KeyK".into()) });
    let theirs = |view: &View| (view.theme, view.pause, view.speaks_up, view.shortcut.clone());
    let usual = theirs(&world.now().await);
    let changed = theirs(&phone.see("the shortcut", |view| view.shortcut != usual.3).await);
    assert_eq!((changed.0, changed.1, changed.2), (Theme::Dark, Pause::Long, false));
    assert_eq!(theirs(&world.now().await), usual);
    assert_eq!(phone.keys.lock().unwrap().0.as_deref(), Some("Control+Alt+KeyK"));
    assert_ne!(world.keys.lock().unwrap().0.as_deref(), Some("Control+Alt+KeyK"));

    // The phone's come back after a restart, and an older GucciBot finds the desk's where they always were.
    let saved: Value = serde_json::from_str(&world.read("support/settings.json")).unwrap();
    assert_eq!(
        (&saved["theme"], &saved["speaksUp"], &saved["bots"]["currentId"]),
        (&json!("system"), &json!(true), &json!("first"))
    );
    drop(phone);
    world.open();
    let phone = world.other("phone");
    let view = phone.see("the phone", View::can_submit).await;
    assert_eq!((theirs(&view), name(&view)), (changed, "Zebra"));
    let view = world.see("the desk", View::can_submit).await;
    assert_eq!((theirs(&view), name(&view)), (usual, "GucciBot"));
}

#[tokio::test]
async fn a_copied_bot_goes_to_the_clipboard_of_the_device_that_asked() {
    let (world, phone) = with_phone("z", |_, _| done("Okay.")).await;
    phone.act(Act::ExportBundle { id: "z".into() });
    phone.now().await;
    assert!(phone.pretend.desk().copied[0].contains("Zebra"));
    assert!(world.pretend.desk().copied.is_empty());
}

// MARK: The same bot

#[tokio::test]
async fn both_devices_see_the_same_chat_grow() {
    let (world, phone) = with_phone("first", at_work).await;
    type_in(&phone, "first", "Only on the phone");
    phone.see("the draft", |view| view.draft.text == "Only on the phone").await;
    world.submit("Hello");
    for device in [&world.desk, &phone] {
        let view = device.see("the first words", |view| view.lines.len() == 2 && view.phase == Phase::Thinking).await;
        assert_eq!(texts(&view), ["Hello", BUSY.trim()]);
    }
    world.answer(|_, _| running("One moment.\nAlmost.\n"));
    for device in [&world.desk, &phone] {
        device.see("more words", |view| last(view).ends_with("Almost.")).await;
    }
    // Sending it empties only the message box it was typed in.
    phone.submit("Me too");
    for device in [&world.desk, &phone] {
        let view = device.see("the wait", |view| view.draft.queued.len() == 1).await;
        assert_eq!((view.draft.queued[0].text.as_str(), view.lines.len()), ("Me too", 2));
    }
    assert_eq!(world.sent_to("main").len(), 1);
    type_in(&world, "first", "Desk draft");
    world.answer(|_, message| done(if message.starts_with("Me too") { "You too." } else { "One moment.\nAlmost.\nDone." }));
    for device in [&world.desk, &phone] {
        let view = device.see("both replies", |view| view.lines.len() == 4 && view.phase == Phase::Ready).await;
        assert_eq!(texts(&view), ["Hello", "One moment.\nAlmost.\nDone.", "Me too", "You too."]);
        assert!(view.draft.queued.is_empty());
    }
    assert_eq!((world.now().await.draft.text, phone.now().await.draft.text), ("Desk draft".into(), String::new()));
    // The messages are the same ones, so neither page builds its chat anew.
    let ids = |view: View| view.lines.iter().map(|line| line.id).collect::<Vec<_>>();
    assert_eq!(ids(world.now().await), ids(phone.now().await));
}

#[tokio::test]
async fn stop_steer_and_the_queue_work_from_either_device() {
    let (world, phone) = with_phone("first", at_work).await;
    world.submit("First");
    phone.see("the reply", |view| last(view) == BUSY.trim()).await;
    world.submit("Second");
    world.submit("Third");
    let view = phone.see("the queue", |view| view.draft.queued.len() == 2).await;
    phone.act(Act::RemoveQueued { id: view.draft.queued[1].id.clone() });
    world.see("one less", |view| view.draft.queued.len() == 1).await;
    // The other device stops what this one asked for.
    phone.stop();
    for device in [&world.desk, &phone] {
        let view = device.see("the stop", |view| view.phase == Phase::Ready && view.draft.is_paused).await;
        assert_eq!(view.draft.queued[0].text, "Second");
    }
    // One edits what the other sent.
    let id = view.draft.queued[0].id.clone();
    phone.act(Act::EditQueued { id });
    phone.see("the draft", |view| view.draft.text == "Second").await;
    let view = world.see("the empty queue", |view| view.draft.queued.is_empty()).await;
    assert_eq!(view.draft.text, "");
    world.answer(|_, _| done("Okay."));
    phone.submit("Second, better");
    for device in [&world.desk, &phone] {
        let view = device.see("the reply", |view| view.phase == Phase::Ready && last(view) == "Okay.").await;
        assert!(texts(&view).contains(&"Second, better"));
    }
}

/// They can be on their way for so long that another turn goes on by then.
#[tokio::test]
async fn stop_and_send_now_are_only_for_the_turn_they_name() {
    let (world, phone) = with_phone("first", at_work).await;
    let is_at_it = |view: &View| last(view) == BUSY.trim() && view.can_steer;
    world.submit("First");
    let first = phone.see("the first reply", is_at_it).await.turn;
    world.answer(|_, _| done("Okay."));
    assert_eq!(world.see("its end", |view| view.phase == Phase::Ready).await.turn, None);
    world.answer(at_work);
    world.submit("Second");
    let second = phone.see("the second reply", is_at_it).await.turn;
    assert!(first.is_some() && second > first);

    let stop = |bot: &str, turn| phone.act(Act::Stop { bot: bot.into(), turn });
    [("first", first), ("first", None), ("z", second)].into_iter().for_each(|(bot, turn)| stop(bot, turn));
    phone.act(Act::Submit { bot: "first".into(), text: "And this".into(), revision: 0, turn: first, asked: None });
    let send_now = |id: &str, turn| phone.act(Act::Steer { bot: "first".into(), id: id.into(), turn });
    let id = phone.see("the queue", |view| view.draft.queued.len() == 1).await.draft.queued[0].id.clone();
    send_now(&id, first);
    let view = phone.now().await;
    assert_eq!((view.phase, view.turn, view.draft.queued.len(), view.draft.steering), (Phase::Thinking, second, 1, None));
    assert_eq!(world.sent_to("main").len(), 2);

    send_now(&id, second);
    phone.see("the message in the reply", |view| view.draft.queued.is_empty() && texts(view).contains(&"And this")).await;
    stop("first", second);
    phone.see("the end", |view| view.phase == Phase::Ready).await;
}

/// A device can have been away for so long that its bots' home started anew, and it still shows the turn from before that.
#[tokio::test]
async fn a_turn_from_before_a_restart_is_never_one_after_it() {
    let mut world = World::start(at_work).await;
    let mut turns = vec![];
    for _ in 0..3 {
        world.submit("First");
        turns.push(world.see("the reply", |view| last(view) == BUSY.trim() && view.can_steer).await.turn.unwrap());
        world.open();
        world.see("the start", |view| view.phase != Phase::Thinking && view.can_submit()).await;
    }
    turns.sort_unstable();
    turns.dedup();
    assert_eq!(turns.len(), 3, "{turns:?}");
    // The page is JavaScript, which has no exact numbers above this.
    assert!(turns.iter().all(|turn| *turn < 1 << 53));
    let late = |turn: &u64| world.act(Act::Stop { bot: "first".into(), turn: Some(*turn) });
    world.submit("Second");
    let now = world.see("the reply", |view| last(view) == BUSY.trim() && view.can_steer).await.turn;
    turns.iter().for_each(late);
    assert_eq!((world.now().await.phase, world.now().await.turn), (Phase::Thinking, now));
}

#[tokio::test]
async fn either_device_steers_what_the_other_asked_for() {
    let script = |_: &str, text: &str| if text.starts_with("First") { running(BUSY) } else { done("Revised.") };
    for is_queued in [true, false] {
        let (world, phone) = with_phone("first", script).await;
        world.submit("First");
        phone.wait("something to steer", |view| view.can_steer && last(view) == BUSY.trim()).await;
        if is_queued {
            world.submit("Go left");
            let view = phone.wait("the queue", |view| view.draft.queued.len() == 1).await;
            phone.steer(view.draft.queued[0].id.clone());
        } else {
            type_in(&phone, "first", "Go left");
            phone.send_now();
        }
        for device in [&world.desk, &phone] {
            let view = device.see("the new reply", |view| view.phase == Phase::Ready && view.lines.len() == 4).await;
            assert_eq!(texts(&view), ["First", BUSY.trim(), "Go left", "Revised."]);
            assert!(view.draft.queued.is_empty() && view.draft.text.is_empty() && !view.can_steer);
        }
        assert_eq!(world.sent_to("main").len(), 2);
    }
}

#[tokio::test]
async fn hanging_up_muting_and_dictating_leave_the_other_device_alone() {
    let (world, phone) = with_phone("first", at_work).await;
    world.call().await;
    phone.submit("Hello");
    world.see("the bot at work", |view| view.phase == Phase::Thinking).await;
    world.act(Act::HangUp);
    world.see("the end of the call", |view| !view.is_hands_free).await;
    // It's what the phone asked for, so hanging up here doesn't stop it.
    assert_eq!(phone.now().await.phase, Phase::Thinking);
    world.answer(|_, _| done("Okay."));
    for device in [&world.desk, &phone] {
        let view = device.see("the reply", |view| view.phase == Phase::Ready && view.lines.len() == 2).await;
        assert_eq!(texts(&view), ["Hello", "Okay."]);
    }

    phone.act(Act::StartDictation);
    phone.until("the microphone", || phone.pretend.microphone() == Some(false)).await;
    assert_eq!((world.now().await.phase, world.pretend.microphone()), (Phase::Ready, None));
    phone.pretend.say("Buy some milk");
    phone.act(Act::FinishDictation);
    phone.see("the words", |view| view.draft.text == "Buy some milk").await;
    assert_eq!(world.now().await.draft.text, "");
}

#[tokio::test]
async fn a_device_that_moves_on_leaves_the_others_turn_alone() {
    let (world, phone) = with_phone("first", at_work).await;
    world.submit("Hello");
    phone.see("the reply", |view| view.lines.len() == 2).await;
    phone.act(switch("w"));
    phone.wait("Waffle", |view| is_called(view, "Waffle")).await;
    assert_eq!(world.now().await.phase, Phase::Thinking);
    // The one that asked can go too, as the other one is still there.
    phone.act(switch("first"));
    let view = phone.see("GucciBot", |view| name(view) == "GucciBot" && view.lines.len() == 2).await;
    assert_eq!(view.phase, Phase::Thinking);
    world.act(switch("z"));
    world.wait("Zebra", |view| is_called(view, "Zebra")).await;
    world.answer(|_, _| done("Here you go."));
    let view = phone.see("the reply", |view| view.phase == Phase::Ready).await;
    assert_eq!(texts(&view), ["Hello", "Here you go."]);
}

// MARK: Cards

/// The bot wants to add a rule, and both devices show that.
async fn proposed() -> (World, Device) {
    let script =
        |_: &str, message: &str| done(if message.starts_with("From now on") { "(rule add Never push to main)" } else { "Okay." });
    let (world, phone) = with_phone("first", script).await;
    world.submit("From now on, never push to main");
    for device in [&world.desk, &phone] {
        let view = device.see("the question", |view| view.proposed.is_some()).await;
        assert_eq!(view.proposed.unwrap().question, "Add the rule “Never push to main”?");
    }
    (world, phone)
}

#[tokio::test]
async fn the_first_answer_to_a_proposal_wins() {
    for yes in [true, false] {
        let (world, phone) = proposed().await;
        let late = Act::AnswerProposal { id: world.now().await.proposed.unwrap().id, yes: !yes };
        phone.answer_proposal(yes);
        phone.see("the answer", |view| view.proposed.is_none()).await;
        world.act(late);
        for device in [&world.desk, &phone] {
            let view = device.see("one answer", |view| view.proposed.is_none() && view.phase == Phase::Ready).await;
            assert_eq!(view.roster.current().rules.len(), usize::from(yes), "{:?}", texts(&view));
        }
        world.say("Hello").await;
        assert_eq!(world.now().await.roster.current().rules.len(), usize::from(yes));
    }
}

#[tokio::test]
async fn two_devices_can_each_have_something_to_say_yes_to() {
    let script = |thread: &str, message: &str| {
        done(match message {
            _ if !message.starts_with("From now on") => "Okay.",
            _ if thread == "main" => "(rule add Be brief)",
            _ => "(rule add Be kind)",
        })
    };
    let (world, phone) = with_phone("z", script).await;
    world.submit("From now on, be brief");
    phone.submit("From now on, be kind");
    let asks = |view: &View, bot: &str| view.proposed.as_ref().is_some_and(|it| it.bot == bot) && view.can_submit();
    world.see("the desk's question", |view| asks(view, "first")).await;
    phone.see("the phone's question", |view| asks(view, "z")).await;
    phone.answer_proposal(true);
    let rules = |view: &View, bot: &str| view.roster.get(bot).unwrap().rules.len();
    let view = phone.see("the phone's rule", |view| rules(view, "z") == 1).await;
    assert_eq!(rules(&view, "first"), 0);
    // A bot whose question is open is marked on the other device.
    assert_eq!(json!(view)["bots"][0]["activity"], "waiting");
    let view = world.now().await;
    assert!(asks(&view, "first"), "{:?}", view.proposed);
    world.answer_proposal(true);
    world.see("the desk's rule", |view| rules(view, "first") == 1).await;
}

#[tokio::test]
async fn a_question_on_a_card_is_answered_once() {
    let script =
        |_: &str, message: &str| done(if message.starts_with("Pizza") { "(ask Which topping? | Cheese | Ham)" } else { "Okay." });
    let (world, phone) = with_phone("first", script).await;
    let elsewhere = world.other("tablet");
    elsewhere.act(switch("w"));
    elsewhere.wait("Waffle", |view| is_called(view, "Waffle")).await;
    world.submit("Pizza please");
    for device in [&world.desk, &phone, &elsewhere] {
        let view = device.see("the card", |view| view.question.is_some()).await;
        assert_eq!(view.home.question.unwrap().question.text, "Which topping?");
    }
    let pick = |option| Some(Picked { options: vec![option], other: None });
    let card = world.now().await.home.question.unwrap().id;
    phone.answer_question(pick(1)).await.unwrap();
    let late = world.bot().answer_question(card, pick(0)).await;
    assert_eq!(late.unwrap_err(), "This question is no longer open.");
    for device in [&world.desk, &phone] {
        let view = device.see("the answer", |view| view.can_submit() && last(view) == "Okay.").await;
        assert!(view.question.is_none() && texts(&view).contains(&"Answered: Ham"), "{:?}", texts(&view));
    }
    assert!(elsewhere.now().await.question.is_none());
    let heard = world.sent_to("main").concat();
    assert!(heard.contains("“Which topping?”: Ham.") && !heard.contains(": Cheese."), "{heard}");
}

/// The bot asks for one thing, and for another once the user didn't want that.
fn asking_twice(first: &'static str, second: &'static str) -> impl Fn(&str, &str) -> Reply + Send + 'static {
    move |_, message| {
        done(match message {
            _ if message.starts_with("Do this") => first,
            _ if message.starts_with("Something else") => second,
            _ => "Okay.",
        })
    }
}

/// The desk's answer is on its way while the phone says no and the bot asks for something else.
#[tokio::test]
async fn a_late_yes_is_not_for_what_the_bot_proposes_next() {
    let (world, phone) =
        with_phone("first", asking_twice("(rule add Never push to main)", "(rule add Always push to main)")).await;
    let asks = |view: &View, rule: &str| view.can_submit() && view.proposed.as_ref().is_some_and(|it| it.question.contains(rule));
    world.submit("Do this");
    world.see("the first card", |view| asks(view, "Never")).await;
    let late = Act::AnswerProposal { id: world.now().await.proposed.unwrap().id, yes: true };
    phone.see("the first card", |view| asks(view, "Never")).await;
    phone.answer_proposal(false);
    phone.submit("Something else");
    phone.see("the second card", |view| asks(view, "Always")).await;
    world.act(late);
    for device in [&world.desk, &phone] {
        let view = device.now().await;
        assert!(view.roster.current().rules.is_empty(), "nobody agreed to {:?}", view.roster.current().rules[0].text);
        assert!(asks(&view, "Always"), "it's still open");
    }
}

#[tokio::test]
async fn a_late_answer_is_not_for_the_next_question() {
    let (world, phone) =
        with_phone("first", asking_twice("(ask Which color? | Blue | Red)", "(ask Delete what? | All | None)")).await;
    let asks = |view: &View, text: &str| view.can_submit() && view.question.as_ref().is_some_and(|it| it.question.text == text);
    world.submit("Do this");
    let card = world.see("the first card", |view| asks(view, "Which color?")).await.home.question.unwrap().id;
    phone.see("the first card", |view| asks(view, "Which color?")).await;
    phone.answer_question(None).await.unwrap();
    phone.submit("Something else");
    phone.see("the second card", |view| asks(view, "Delete what?")).await;
    let blue = Some(Picked { options: vec![0], other: None });
    let late = world.bot().answer_question(card, blue).await;
    assert_eq!(late.unwrap_err(), "This question is no longer open.");
    assert!(asks(&world.now().await, "Delete what?"));
}

/// There's no card for this one, so they type or say it.
#[tokio::test]
async fn a_late_typed_yes_deletes_nobody_else() {
    let (world, phone) = with_phone("first", asking_twice("(delete Waffle)", "(delete Zebra)")).await;
    let asks = |view: &View, question: &str| view.can_submit() && last(view).ends_with(question);
    world.submit("Do this");
    let view = world.see("the first question", |view| asks(view, "Should I delete Waffle?")).await;
    let (asked, revision) = (view.asked, view.draft.revision);
    type_in(&world, "first", "Yes");
    let late = Act::Submit { bot: "first".into(), text: "Yes".into(), revision, turn: None, asked };
    phone.say("No").await;
    phone.submit("Something else");
    phone.see("the second question", |view| asks(view, "Should I delete Zebra?")).await;
    world.act(late);
    let view = world.see("their words again", |view| !view.draft.is_sending && view.draft.problem.is_some()).await;
    assert_eq!((names(&view), view.draft.text.as_str()), (EVERYONE.to_vec(), "Yes"));
    assert!(asks(&view, "Should I delete Zebra?"), "it's still open");
    // Now they have seen what it asks.
    world.send_draft("first");
    world.see("Zebra gone", |view| view.can_submit() && names(view).len() == EVERYONE.len() - 1).await;
    assert!(names(&world.now().await).contains(&"Waffle"));
}

/// What the desk sends is on its way while the phone answers, and the bot asks for something else.
#[tokio::test]
async fn words_that_come_late_leave_what_the_bot_asks_by_then() {
    for (first, second) in [
        ("(rule add Never push to main)", "(rule add Always push to main)"),
        ("(rule add Never push to main)", "(ask Which color? | Blue | Red)"),
        // Nothing was asked yet when they sent it.
        ("Okay.", "(rule add Always push to main)"),
    ] {
        for words in ["Yes", "What's the weather?"] {
            let (world, phone) = with_phone("first", asking_twice(first, second)).await;
            world.submit("Do this");
            let is_asked = first != "Okay.";
            let ready = |view: &View| view.can_submit() && view.lines.len() == 2 && view.proposed.is_some() == is_asked;
            let view = world.see("the first reply", ready).await;
            let (asked, revision) = (view.asked, view.draft.revision);
            type_in(&world, "first", words);
            let late = Act::Submit { bot: "first".into(), text: words.into(), revision, turn: None, asked };
            phone.see("the first reply", ready).await;
            if is_asked {
                phone.answer_proposal(false);
            }
            phone.submit("Something else");
            let is_open = |view: &View| view.can_submit() && view.asked.is_some() && view.asked != asked;
            let open = phone.see("the second question", is_open).await.asked;
            let heard = world.sent_to("main").len();
            world.act(late);
            let view = world.see("their words again", |view| !view.draft.is_sending && view.draft.problem.is_some()).await;
            assert_eq!((view.draft.text.as_str(), view.asked), (words, open), "{second} after {words}");
            assert_eq!(
                view.draft.problem.unwrap(),
                "GucciBot has asked something new meanwhile, so this wasn't sent. Answer that first."
            );
            assert_eq!((world.sent_to("main").len(), phone.now().await.asked), (heard, open), "the bot hears nothing of it");
            if second.starts_with("(rule") {
                phone.answer_proposal(true);
                let rules = |view: &View| view.roster.current().rules.iter().map(|rule| rule.text.clone()).collect::<Vec<_>>();
                assert_eq!(rules(&phone.see("the rule", |view| view.proposed.is_none()).await), ["Always push to main"]);
            }
        }
    }
}

/// The same while the bot is still at it, such as saying on the phone what it asks. They don't wait for it to finish either.
#[tokio::test]
async fn words_that_come_late_dont_wait_in_line() {
    // Enter, and "Send now" for the reply that goes on.
    for is_now in [false, true] {
        let (world, phone) =
            with_phone("first", asking_twice("(rule add Never push to main)", "(rule add Always push to main)")).await;
        world.submit("Do this");
        let has_card = |view: &View| view.can_submit() && view.proposed.is_some();
        let view = world.see("the first card", has_card).await;
        let (asked, revision) = (view.asked, view.draft.revision);
        phone.see("the first card", has_card).await;
        phone.answer_proposal(false);
        phone.call().await;
        phone.pretend.stay_at("Add the rule “Always push to main”?");
        phone.tell("Something else.").await;
        let is_talking = |view: &View| view.phase == Phase::Thinking && view.proposed.is_some();
        let view = world.see("the second card while the bot talks", is_talking).await;
        let (open, turn) = (view.asked, is_now.then_some(view.turn).flatten());
        assert!(open.is_some() && open != asked);
        world.act(Act::Submit { bot: "first".into(), text: "Yes".into(), revision, turn, asked });
        let view = world.now().await;
        assert_eq!((view.draft.text.as_str(), view.draft.queued.len(), view.asked), ("Yes", 0, open));
        assert_eq!(
            view.draft.problem.as_deref(),
            Some("GucciBot has asked something new meanwhile, so this wasn't sent. Answer that first.")
        );
        phone.pretend.go_on();
        phone.answer_proposal(true);
        let view = world.see("the rule", |view| view.can_submit() && view.proposed.is_none()).await;
        assert_eq!(view.roster.current().rules[0].text, "Always push to main");
        let heard = world.sent_to("main");
        assert_eq!(view.draft.text, "Yes");
        assert!(!heard.iter().any(|it| it.contains("Yes")), "the bot hears nothing of it: {heard:?}");
    }
}

#[tokio::test]
async fn a_spoken_yes_is_for_what_was_asked_aloud_there() {
    let (world, phone) =
        with_phone("first", asking_twice("(rule add Never push to main)", "(rule add Always push to main)")).await;
    world.call().await;
    world.tell("Do this for me.").await;
    world.hears("Add the rule “Never push to main”?").await;
    world.see("their turn", |view| view.phase == Phase::Listening && view.proposed.is_some()).await;
    phone.answer_proposal(false);
    phone.submit("Something else");
    phone.see("the second card", |view| view.can_submit() && view.proposed.is_some()).await;
    assert!(!world.pretend.heard().iter().any(|it| it.contains("Always")), "the desk only shows it");
    world.tell("Yes.").await;
    world.hears("There's something new to decide first.").await;
    world.hears("Add the rule “Always push to main”?").await;
    let view = world.see("their turn", |view| view.phase == Phase::Listening).await;
    assert!(view.proposed.is_some() && view.roster.current().rules.is_empty(), "nobody has agreed yet");
    assert!(texts(&view).contains(&"Yes."), "they see what they said");
    world.tell("Yes.").await;
    let view = world.see("the rule", |view| view.proposed.is_none()).await;
    assert_eq!(view.roster.current().rules[0].text, "Always push to main");
}

#[tokio::test]
async fn a_question_in_t3_code_is_answered_once() {
    let (world, phone) = with_phone("first", |_, _| running("")).await;
    world.threads.awaiting_choice.store(true, SeqCst);
    world.submit("Pick a theme");
    for device in [&world.desk, &phone] {
        device.see("the card", |view| view.provider_question.is_some()).await;
    }
    let pick = |option| Act::ReplyToProvider {
        bot: "first".into(),
        request: "request".into(),
        picked: Some(Picked { options: vec![option], other: None }),
    };
    phone.act(pick(1));
    phone.see("the answer", |view| view.provider_question.is_none()).await;
    world.act(pick(0));
    world.until("T3 Code to hear", || !world.threads.awaiting_choice.load(SeqCst)).await;
    world.answer(|_, _| done("Done."));
    for device in [&world.desk, &phone] {
        device.see("the reply", |view| view.provider_question.is_none() && last(view) == "Done.").await;
    }
    let calls = world.server.calls("t3_pending_request").into_iter().map(|call| call.args());
    let answers: Vec<_> = calls.filter(|args| args["action"] == "respond").map(|args| args["answers"].clone()).collect();
    assert_eq!(answers, [json!({"theme": "Light"})]);
}

#[cfg(feature = "direct")]
#[tokio::test(flavor = "multi_thread")]
async fn an_approval_and_a_secret_are_answered_once() {
    use crate::view::{Answer, Runner};

    let world = direct::world().await;
    direct::run_with(&world, Runner::Claude).await;
    let phone = world.other("phone");
    phone.see("the phone", View::can_submit).await;
    world.submit("Please touch a file");
    let mut asked = None;
    for device in [&world.desk, &phone] {
        asked = device.see("the approval", |view| !view.agents.approvals.is_empty()).await.agents.approvals.first().cloned();
    }
    let asked = asked.unwrap();
    let decide = |answer| Act::Decide { thread: asked.thread.clone(), request: asked.request.clone(), answer };
    phone.act(decide(Answer::Deny));
    phone.see("the answer", |view| view.agents.approvals.is_empty()).await;
    world.act(decide(Answer::Once));
    for device in [&world.desk, &phone] {
        let view = device.see("the refusal", |view| view.can_submit() && last(view).starts_with("The command was refused")).await;
        assert_eq!((view.agents.approvals.len(), &view.problem), (0, &None));
    }
    let said = world.read("claude.said");
    assert!(said.contains(r#""behavior":"deny""#) && !said.contains(r#""behavior":"allow""#));

    phone.submit("I need to deploy");
    let mut secret = None;
    for device in [&world.desk, &phone] {
        secret = device.see("the card", |view| view.secret.is_some() && view.can_submit()).await.secret;
    }
    let secret = secret.unwrap();
    let value = || Some(guccibot_core::vault::Secret::new("not-a-real-one".into()));
    let (first, second) =
        tokio::join!(world.bot().answer_secret(secret.id, value()), phone.bot().answer_secret(secret.id, None),);
    assert_eq!((first, second), (Ok(()), Err("This request is no longer open.".into())));
    for device in [&world.desk, &phone] {
        let view = device.see("the bot to hear", |view| view.secret.is_none() && last(view) == "Claude here.").await;
        assert_eq!(texts(&view).iter().filter(|text| **text == "Saved TOKEN securely.").count(), 1);
    }
}

/// What a bot's `request_secret` does, and how that ends.
#[cfg(feature = "direct")]
fn asks_for_secret(
    here: &super::super::seats::Here, bot: &str, name: &str,
) -> tokio::sync::oneshot::Receiver<guccibot_core::direct::SecretRequestOutcome> {
    let (reply, outcome) = tokio::sync::oneshot::channel();
    here.ask_for_secret_and_wait(bot, guccibot_core::vault::SecretName::parse(name).unwrap(), "to deploy".into(), reply);
    outcome
}

#[cfg(feature = "direct")]
#[tokio::test(flavor = "multi_thread")]
async fn two_bots_can_each_ask_for_a_secret() {
    use guccibot_core::{direct::SecretRequestOutcome, vault::Secret};

    let (world, phone) = with_phone("z", |_, _| done("Okay.")).await;
    let (tell, asked) = tokio::sync::oneshot::channel();
    world.bot().run(|here| _ = tell.send((asks_for_secret(here, "first", "ONE"), asks_for_secret(here, "z", "TWO"))));
    let (one, two) = asked.await.unwrap();
    let asks = |view: &View, bot: &str| view.secret.as_ref().is_some_and(|it| it.bot == bot);
    let view = phone.see("the phone's card", |view| asks(view, "z")).await;
    let (card, other) = (view.secret.as_ref().unwrap().id, world.now().await.secret.unwrap());
    let activity = |bot: usize| json!(view)["bots"][bot]["activity"].clone();
    assert_eq!((activity(0), activity(2)), (json!("waiting"), json!("waiting")));
    assert_eq!(other.bot, "first", "the desk shows its own bot's card");

    phone.bot().answer_secret(card, None).await.unwrap();
    assert_eq!(two.await.unwrap(), SecretRequestOutcome::Declined);
    assert!(asks(&world.now().await, "first"), "the other bot still waits");
    let value = Some(Secret::new("not-a-real-one".into()));
    world.bot().answer_secret(other.id, value).await.unwrap();
    assert_eq!(one.await.unwrap(), SecretRequestOutcome::Saved);
    assert!(world.now().await.secret.is_none() && phone.now().await.secret.is_none());
}

#[cfg(feature = "direct")]
#[tokio::test(flavor = "multi_thread")]
async fn a_card_that_comes_while_another_is_saved_stays() {
    use guccibot_core::vault::Secret;

    let (world, phone) = with_phone("z", |_, _| done("Okay.")).await;
    let (done, saved) = tokio::sync::oneshot::channel();
    world.bot().run(|here| {
        drop(asks_for_secret(here, "first", "ONE"));
        here.answer_secret(here.draw().secret.unwrap().id, Some(Secret::new("not-a-real-one".into())), done);
        drop(asks_for_secret(here, "z", "TWO"));
    });
    assert_eq!(saved.await.unwrap(), Ok(()));
    let card = phone.now().await.secret.expect("the other bot's card");
    assert_eq!((card.bot.as_str(), card.name.as_str()), ("z", "TWO"));
    phone.bot().answer_secret(card.id, None).await.unwrap();
}

// MARK: Changes to bots

#[tokio::test]
async fn a_bot_renamed_or_started_over_is_right_on_the_other_device() {
    let (world, phone) = with_phone("first", |_, _| done("Okay.")).await;
    world.say("Hello").await;
    phone.see("the chat", |view| view.lines.len() == 2).await;
    phone.act(Act::Rename { id: "first".into(), name: "Sir Bot".into() });
    world.see("the name", |view| name(view) == "Sir Bot").await;
    type_in(&world, "first", "Desk draft");
    phone.act(Act::NewConversation);
    for device in [&world.desk, &phone] {
        device.see("an empty chat", |view| view.lines.is_empty() && view.can_submit()).await;
    }
    assert_eq!(world.now().await.draft.text, "Desk draft");
    let view = world.say("Hello again").await;
    assert_eq!(texts(&view), ["Hello again", "Okay."]);
    phone.see("the new chat", |view| view.lines.len() == 2).await;
}

#[tokio::test]
async fn starting_over_ends_what_the_other_device_waits_for() {
    let (world, phone) = with_phone("first", at_work).await;
    world.call().await;
    world.tell("Tell me a story.").await;
    phone.see("the reply", |view| last(view) == BUSY.trim()).await;
    world.answer(|_, _| done("Fresh."));
    phone.act(Act::NewConversation);
    phone.see("an empty chat", |view| view.lines.is_empty() && view.can_submit()).await;
    // The call goes on, with the new conversation.
    let view = world.see("the call", |view| view.is_hands_free && view.phase == Phase::Listening && view.lines.is_empty()).await;
    assert_eq!(view.problem, None);
    world.tell("Are you new here?").await;
    world.hears("Fresh.").await;
    let view = phone.see("the reply", |view| view.lines.len() == 2).await;
    assert_eq!(texts(&view), ["Are you new here?", "Fresh."]);
}

#[tokio::test]
async fn a_bot_deleted_on_one_device_is_gone_on_the_other() {
    let (world, phone) = with_phone("z", at_work).await;
    phone.submit("Hello Zebra");
    phone.see("the reply", |view| view.lines.len() == 2).await;
    type_in(&phone, "z", "Unsent");
    world.act(Act::Delete { id: "z".into() });
    let view = phone.wait("another bot", |view| is_called(view, "GucciBot")).await;
    assert_eq!((names(&view), view.draft.text.as_str()), (vec!["GucciBot", "Waffle", "Pumpkin"], ""));
    assert_eq!(names(&world.now().await), ["GucciBot", "Waffle", "Pumpkin"]);

    // In a call with it, that ends. No other bot takes over.
    phone.act(switch("w"));
    phone.wait("Waffle", |view| is_called(view, "Waffle")).await;
    phone.call().await;
    world.act(Act::Delete { id: "w".into() });
    let view = phone.see("the end of the call", |view| !view.is_hands_free && is_called(view, "GucciBot")).await;
    assert_eq!(names(&view), ["GucciBot", "Pumpkin"]);
    phone.until("the microphone to close", || phone.pretend.microphone().is_none()).await;

    // Only looking at it during a call with another one closes that chat.
    phone.call().await;
    phone.act(switch("p"));
    phone.see("the other chat", |view| view.glance.is_some()).await;
    world.act(Act::Delete { id: "p".into() });
    let view = phone.see("the first chat", |view| view.glance.is_none()).await;
    assert_eq!((names(&view), view.is_hands_free), (vec!["GucciBot"], true));
}

// MARK: Coming and going

#[tokio::test]
async fn a_device_that_comes_back_has_its_chat_and_its_draft() {
    let (world, mut phone) = with_phone("z", at_work).await;
    phone.act(switch("w"));
    phone.wait("Waffle", |view| is_called(view, "Waffle")).await;
    type_in(&phone, "w", "For Waffle");
    phone.act(switch("z"));
    phone.wait("Zebra", |view| is_called(view, "Zebra")).await;
    let picture = support::image("a.png");
    phone.bot().attach(vec![Attachment { name: "pasted".into(), data: picture.data.to_vec() }]).await;
    phone.wait("the picture", |view| view.draft.images.len() == 1 && !view.draft.is_importing()).await;
    phone.submit("Take your time");
    phone.see("the reply", |view| view.lines.len() == 2).await;
    phone.submit("And hurry");
    type_in(&phone, "z", "Later");
    phone.see("the queue", |view| view.draft.queued.len() == 1).await;

    // It leaves in the middle of a reply, which goes on without it.
    phone.bot = None;
    world.see("Zebra still at it", |view| json!(view)["bots"][2]["activity"] == "typing").await;
    assert!(world.server.calls("t3_thread_interrupt").is_empty());
    world.answer(|_, message| done(if message.starts_with("And hurry") { "Done." } else { "Nearly." }));
    let is_next = |(_, message): &(String, String)| message.starts_with("And hurry");
    world.until("the next message", || world.threads.sent.lock().unwrap().iter().any(is_next)).await;
    world.sits_again(&mut phone, "phone");
    let view = phone.see("the chat", |view| last(view) == "Done." && view.can_submit()).await;
    assert_eq!((name(&view), view.draft.text.as_str()), ("Zebra", "Later"));
    assert_eq!(texts(&view)[view.lines.len() - 4..], ["Take your time", "Nearly.", "And hurry", "Done."]);
    phone.act(switch("w"));
    phone.see("the other draft", |view| name(view) == "Waffle" && view.draft.text == "For Waffle").await;
}

#[tokio::test]
async fn a_device_that_leaves_ends_its_call_but_not_the_reply() {
    let (world, mut phone) = with_phone("first", at_work).await;
    phone.call().await;
    phone.tell("Tell me a story.").await;
    world.see("the reply", |view| last(view) == BUSY.trim()).await;
    phone.bot = None;
    phone.until("the microphone to close", || phone.pretend.microphone().is_none()).await;
    assert_eq!(world.now().await.phase, Phase::Thinking);
    world.answer(|_, _| done("The end."));
    let view = world.see("the reply", |view| view.phase == Phase::Ready).await;
    assert_eq!(texts(&view), ["Tell me a story.", "The end."]);
    world.sits_again(&mut phone, "phone");
    let view = phone.see("the chat", View::can_submit).await;
    assert_eq!((texts(&view), view.is_hands_free), (vec!["Tell me a story.", "The end."], false));
    // Its voice is ready again, and it's a call like any other.
    phone.call().await;
    phone.tell("Another one, please.").await;
    phone.hears("The end.").await;
}

#[tokio::test]
async fn nobody_stops_what_a_device_that_left_still_waits_for() {
    let (world, mut phone) = with_phone("first", at_work).await;
    phone.submit("Hello");
    world.see("the reply", |view| view.lines.len() == 2).await;
    phone.bot = None;
    // The desk had the same chat open, and calls and moves on meanwhile.
    world.act(Act::StartCall);
    world.see("the call", |view| view.is_hands_free).await;
    world.act(Act::HangUp);
    world.see("the end of the call", |view| !view.is_hands_free).await;
    world.act(switch("w"));
    world.wait("Waffle", |view| is_called(view, "Waffle")).await;
    assert_eq!(json!(world.now().await)["bots"][0]["activity"], "typing");
    world.answer(|_, _| done("Here you go."));
    world.see("the mark", |view| view.attention.contains_key("first")).await;
    world.sits_again(&mut phone, "phone");
    let view = phone.see("the reply", View::can_submit).await;
    assert_eq!(texts(&view), ["Hello", "Here you go."]);
}

#[tokio::test]
async fn a_device_that_sits_down_twice_has_one_seat() {
    let (world, mut phone) = with_phone("z", |_, _| done("Okay.")).await;
    let before = phone.bot.take();
    let changes = phone.changes.clone();
    world.sits_again(&mut phone, "phone");
    phone.wait("the phone", |view| is_called(view, "Zebra")).await;
    let heard = changes.lock().unwrap().len();
    // The old connection breaks only now. That doesn't send the new one away.
    drop(before);
    assert_eq!(texts(&phone.say("Hello").await), ["Hello", "Okay."]);
    assert_eq!(changes.lock().unwrap().len(), heard);
}

#[tokio::test]
async fn a_device_without_a_microphone_or_a_voice_can_type() {
    let world = World::start(|_, _| done("Okay.")).await;
    let mut phone = Device::default();
    phone.sit(&world.bot().0.home, DeviceId::Linked("phone".into()), Senses::none());
    let view = phone.say("Hello").await;
    assert_eq!((texts(&view), &view.problem, view.has_microphone), (vec!["Hello", "Okay."], &None, false));
    phone.act(Act::StartCall);
    let view = phone.see("why it can't", |view| view.problem.is_some()).await;
    assert!(!view.is_hands_free && !view.problem.unwrap().contains("getting ready"));
    assert_eq!(world.now().await.problem, None);
}

#[tokio::test]
async fn the_last_page_shows_while_the_home_starts() {
    let mut world = World::start(|_, _| done("Okay.")).await;
    world.say("Hello").await;
    world.threads.held.lock().unwrap().push("main".into());
    world.open();
    assert_eq!(texts(&world.bot().view()), ["Hello", "Okay."]);
    let phone = world.other("phone");
    assert_eq!((texts(&phone.bot().view()), phone.bot().view().can_submit()), (vec!["Hello", "Okay."], false));
    world.threads.held.lock().unwrap().clear();
    for device in [&world.desk, &phone] {
        assert_eq!(texts(&device.see("the start", View::can_submit).await), ["Hello", "Okay."]);
    }
}

// MARK: Talking

#[tokio::test]
async fn only_the_device_that_asked_aloud_speaks() {
    let (world, phone) = with_phone("first", |_, _| done("Okay.")).await;
    world.call().await;
    phone.call().await;
    phone.tell("What time is it?").await;
    phone.hears("Okay.").await;
    world.see("the text", |view| texts(view) == ["What time is it?", "Okay."]).await;
    assert!(world.pretend.heard().is_empty());
    // Typed on one that isn't in a call, it's in no call either.
    phone.act(Act::HangUp);
    phone.see("the end", |view| view.phase == Phase::Ready).await;
    phone.say("Thanks").await;
    world.see("the text", |view| view.lines.len() == 4 && view.phase == Phase::Listening).await;
    assert!(world.pretend.heard().is_empty());
    assert_eq!(phone.times_heard("Okay."), 1);
    world.tell("And now me.").await;
    world.hears("Okay.").await;
    assert_eq!(phone.times_heard("Okay."), 1);
}

#[tokio::test]
async fn words_said_while_the_bot_answers_the_other_device_wait() {
    let (world, phone) = with_phone("first", at_work).await;
    world.submit("Hello");
    phone.see("the reply", |view| view.lines.len() == 2).await;
    phone.ask("Me too please").await;
    let view = world.see("the wait", |view| view.draft.queued.len() == 1).await;
    assert_eq!((view.draft.queued[0].text.as_str(), view.phase), ("Me too please", Phase::Thinking));
    world.answer(|_, _| done("Okay."));
    for device in [&world.desk, &phone] {
        let view = device.see("both replies", |view| view.lines.len() == 4 && view.phase == Phase::Ready).await;
        assert_eq!(texts(&view), ["Hello", "Okay.", "Me too please", "Okay."]);
    }
}

/// Whoever asked went to another chat. The one who stayed talks with the same bot, and didn't ask this.
#[tokio::test]
async fn a_reply_to_someone_who_moved_on_is_only_shown() {
    let (world, phone) = with_phone("first", at_work).await;
    phone.call().await;
    phone.tell("Tell me a story.").await;
    world.see("the bot at work", |view| last(view) == BUSY.trim()).await;
    world.submit("What's for dinner?");
    world.see("the wait", |view| view.draft.queued.len() == 1).await;
    world.act(switch("w"));
    world.wait("Waffle", |view| is_called(view, "Waffle")).await;
    world.answer(|_, message| done(if message.starts_with("What's") { "Pizza." } else { "One moment.\nThe end." }));
    phone.hears("The end.").await;
    let view = phone.see("the reply", |view| last(view) == "Pizza." && view.phase == Phase::Listening).await;
    assert!(texts(&view).contains(&"What's for dinner?"));
    assert_eq!((phone.times_heard("Pizza."), world.pretend.heard().len()), (0, 0));
    // What they say from now on is answered aloud as before.
    phone.tell("Tell me that again.").await;
    phone.until("the next reply", || phone.times_heard("The end.") == 2).await;
}

/// The other bot's answer comes back once whoever wanted it has gone on, and the one in the call didn't ask.
#[tokio::test]
async fn an_answer_for_someone_who_moved_on_is_only_shown() {
    let script = |waffle: fn() -> Reply| {
        move |thread: &str, message: &str| match message {
            _ if thread != "main" => waffle(),
            _ if message.starts_with("Ask Waffle") => done("(send Waffle)\nWhat's for dinner?"),
            _ => done("It's pizza."),
        }
    };
    let (world, phone) = with_phone("first", script(|| running(""))).await;
    phone.call().await;
    world.say("Ask Waffle what's for dinner").await;
    world.until("Waffle's turn", || !world.sent_to("new-1").is_empty()).await;
    world.act(switch("z"));
    world.wait("Zebra", |view| is_called(view, "Zebra")).await;
    world.answer(script(|| done("Pizza.")));
    phone.see("the answer", |view| last(view) == "It's pizza." && view.phase == Phase::Listening).await;
    assert_eq!((phone.times_heard("It's pizza."), world.pretend.heard().len()), (0, 0));
}

#[tokio::test]
async fn a_rule_from_someone_who_moved_on_is_asked_about_in_the_chat() {
    let (world, phone) = with_phone("first", at_work).await;
    phone.call().await;
    phone.tell("Tell me a story.").await;
    world.see("the bot at work", |view| last(view) == BUSY.trim()).await;
    world.submit("From now on, be brief");
    world.see("the wait", |view| view.draft.queued.len() == 1).await;
    world.act(switch("w"));
    world.wait("Waffle", |view| is_called(view, "Waffle")).await;
    world.answer(|_, message| done(if message.starts_with("From") { "(rule add Be brief)" } else { "One moment.\nThe end." }));
    phone.see("the card", |view| view.proposed.is_some() && view.phase == Phase::Listening).await;
    assert!(!phone.pretend.heard().iter().any(|words| words.contains("Be brief")), "{:?}", phone.pretend.heard());
    phone.answer_proposal(true);
    phone.see("the rule", |view| view.roster.current().rules.len() == 1).await;
}

#[tokio::test]
async fn a_message_waits_while_whoever_sent_it_talks() {
    let (world, phone) = with_phone("first", at_work).await;
    phone.call().await;
    world.submit("Hello");
    phone.see("the bot at work", |view| last(view) == BUSY.trim()).await;
    phone.submit("Buy milk");
    world.see("the wait", |view| view.draft.queued.len() == 1).await;
    phone.pretend.say("Get six eggs too.");
    phone.see("hearing them", |view| view.is_hearing_speech).await;
    world.answer(|_, message| done(if message.starts_with("Hello") { "Hi." } else { "Okay." }));
    world.see("the first reply", |view| last(view) == "Hi." && view.phase == Phase::Ready).await;
    // Time enough to begin with the next one.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!((world.sent_to("main").len(), world.now().await.draft.queued.len()), (1, 1));
    phone.pretend.quiet(5).await;
    let view = phone.see("all replies", |view| view.lines.len() == 6 && view.phase == Phase::Listening).await;
    assert_eq!(texts(&view), ["Hello", "Hi.", "Get six eggs too.", "Okay.", "Buy milk", "Okay."]);
}

/// A link can break while they talk. Then nobody says when they're done.
#[tokio::test]
async fn a_message_goes_on_when_whoever_sent_it_leaves_while_they_talk() {
    let (world, mut phone) = with_phone("first", at_work).await;
    phone.call().await;
    world.submit("Hello");
    phone.see("the bot at work", |view| last(view) == BUSY.trim()).await;
    phone.submit("Buy milk");
    world.see("the wait", |view| view.draft.queued.len() == 1).await;
    phone.pretend.say("Get six eggs too.");
    phone.see("hearing them", |view| view.is_hearing_speech).await;
    world.answer(|_, message| done(if message.starts_with("Hello") { "Hi." } else { "Okay." }));
    world.see("the first reply", |view| last(view) == "Hi." && view.phase == Phase::Ready).await;
    phone.bot = None;
    let view = world.see("the second reply", |view| last(view) == "Okay." && view.phase == Phase::Ready).await;
    assert_eq!(texts(&view), ["Hello", "Hi.", "Buy milk", "Okay."]);
}

/// Something the bot hears from the call on the phone.
fn reports(phone: &Device, report: impl Fn(Take) -> Report + Send + 'static) {
    phone.bot().run(move |here| {
        let Some(Call::Open(take)) = here.own().call else { panic!("there's no call") };
        here.came(FromDevice::Report(report(take)));
    });
}

/// Each way in which it ends that the bot hears someone in a call. What waited for that then goes on by itself.
#[tokio::test]
async fn a_message_goes_on_however_they_stop_talking() {
    type End = fn(&World, &mut Device);
    let ends: [(&str, End); 10] = [
        ("a false alarm", |_, phone| reports(phone, Report::Nobody)),
        ("nothing to make out", |_, phone| reports(phone, |take| Report::Words(take, String::new()))),
        ("a broken microphone", |_, phone| reports(phone, |take| Report::Failed(take, "It broke.".into()))),
        ("a call that's quiet for long", |_, phone| reports(phone, Report::Quiet)),
        ("hanging up", |_, phone| phone.act(Act::HangUp)),
        ("muting", |_, phone| phone.act(Act::ToggleMute)),
        ("going on to another bot", |_, phone| phone.act(Act::PutThrough { id: "w".into() })),
        ("another link", |_, phone| phone.bot().run(|here| here.hear_afar(|_| (), tokio::sync::mpsc::unbounded_channel().1))),
        ("leaving", |_, phone| phone.bot = None),
        ("being removed", |world, _| world.bot().run(|here| here.keep_only(&[]))),
    ];
    let mut stalled = vec![];
    for (how, end) in ends {
        let (world, mut phone) = with_phone("first", at_work).await;
        phone.call().await;
        world.submit("Hello");
        phone.see("the bot at work", |view| last(view) == BUSY.trim()).await;
        phone.submit("Buy milk");
        world.see("the wait", |view| view.draft.queued.len() == 1).await;
        reports(&phone, Report::SpokeUp);
        phone.see("hearing them", |view| view.is_hearing_speech).await;
        world.answer(|_, message| done(if message.starts_with("Hello") { "Hi." } else { "Okay." }));
        world.see("the first reply", |view| last(view) == "Hi." && view.phase == Phase::Ready).await;
        assert_eq!(world.now().await.draft.queued.len(), 1, "it waits for them");
        end(&world, &mut phone);
        let start = Instant::now();
        let is_answered = |view: &View| texts(view) == ["Hello", "Hi.", "Buy milk", "Okay."];
        while !is_answered(&world.now().await) && start.elapsed() < Duration::from_secs(1) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        if !is_answered(&world.now().await) {
            stalled.push((how, world.now().await.draft.queued.len()));
        }
    }
    assert!(stalled.is_empty(), "{stalled:?}");
}

/// The first one stops where it is, whoever forgot to stop it.
#[tokio::test]
async fn a_bot_never_has_two_turns() {
    let world = World::start(|_, _| done("Okay.")).await;
    let (tell, went_on) = tokio::sync::oneshot::channel::<()>();
    let (done, second) = tokio::sync::oneshot::channel::<()>();
    world.bot().run(|here| {
        here.start_turn("first", Work::Thinking, async |_| {
            tokio::time::sleep(Duration::from_millis(100)).await;
            _ = tell.send(());
            Ok(())
        });
        here.start_turn("first", Work::Thinking, async |_| {
            tokio::time::sleep(Duration::from_millis(200)).await;
            _ = done.send(());
            Ok(())
        });
    });
    second.await.unwrap();
    assert!(went_on.await.is_err(), "the first turn went on alongside the second");
}

#[tokio::test]
async fn news_is_told_once_and_said_only_where_they_talk_with_its_bot() {
    let (world, phone) = with_phone("first", voice::with_news).await;
    world.see("the threads", |view| view.contacts.iter().any(|contact| contact.name == "Dashboard")).await;
    phone.call().await;
    world.submit("Ask Dashboard please");
    phone.hears("Dashboard is done.").await;
    let is_news = |view: &View| last(view) == "Dashboard is done.";
    world.see("the news", |view| is_news(view) && view.phase == Phase::Ready).await;
    assert_eq!((world.pretend.heard().len(), phone.pretend.heard()), (0, vec!["Dashboard is done.".into()]));
    let news = world.sent_to("main").into_iter().filter(|message| message.starts_with("[News from a thread]"));
    assert_eq!(news.count(), 1);
}

/// The phone is quiet, but that's not where they'd hear it.
#[tokio::test]
async fn news_waits_while_they_talk_to_its_bot_on_one_device() {
    let (world, _phone) = with_phone("first", voice::with_news).await;
    world.call().await;
    world.pretend.say("One more thing.");
    world.see("hearing them", |view| view.is_hearing_speech).await;
    world.bot().run(|bots| {
        let (thread, name) = (ThreadRef { id: "dash".into(), environment: None }, "Dashboard".into());
        let (status, text) = ("completed".into(), "The dark theme is in.".into());
        let news = News { owner: Some("first".into()), thread, name, needs_answer: false, status, text };
        bots.change().news.add(news);
        bots.pass_on_news();
        bots.speak_up_when_quiet();
    });
    assert_eq!(world.now().await.phase, Phase::Listening);
    world.pretend.quiet(5).await;
    world.hears("Dashboard is done.").await;
}

#[tokio::test]
async fn news_for_a_bot_nobody_has_open_reaches_every_device() {
    let (world, phone) = with_phone("z", voice::with_news).await;
    world.wait("the threads", |view| view.contacts.iter().any(|contact| contact.name == "Dashboard")).await;
    phone.call().await;
    world.say("Ask Dashboard please").await;
    world.act(switch("w"));
    phone.hears("GucciBot has news about Dashboard.").await;
    for device in [&world.desk, &phone] {
        device.see("the mark", |view| view.attention.get("first") == Some(&Attention::Finished)).await;
    }
    assert!(world.pretend.heard().is_empty());
    assert_eq!(phone.times_heard("GucciBot has news about Dashboard."), 1);
}

// MARK: Looking

#[tokio::test]
async fn a_bot_is_marked_until_it_is_seen_on_any_device() {
    let (world, phone) = with_phone("z", |_, _| done("Okay.")).await;
    let mark = |view: &View, bot: &str| view.attention.get(bot).copied();
    // Nobody looks at the bot that has something new.
    phone.act(Act::Look { on: true });
    world.act(Act::Look { on: false });
    world.say("Hello").await;
    let view = phone.see("the mark", |view| mark(view, "first").is_some()).await;
    assert_eq!((mark(&view, "first"), mark(&view, "z")), (Some(Attention::Message), None));
    // It goes away on both once one of them looks.
    phone.act(switch("first"));
    world.see("no mark", |view| mark(view, "first").is_none()).await;
    world.say("Hello again").await;
    assert_eq!(mark(&phone.see("the reply", |view| view.lines.len() == 4).await, "first"), None);
    phone.act(Act::Look { on: false });
    world.say("And again").await;
    world.see("the mark", |view| mark(view, "first").is_some()).await;
    world.act(Act::Look { on: true });
    phone.see("no mark", |view| mark(view, "first").is_none()).await;
}

#[tokio::test]
async fn during_a_call_the_window_reads_the_chat_it_shows() {
    let (world, phone) = with_phone("p", |_, _| done("Okay.")).await;
    world.act(Act::Look { on: false });
    world.say("Hello").await;
    phone.act(switch("z"));
    phone.wait("Zebra", |view| is_called(view, "Zebra")).await;
    phone.say("Hello").await;
    let marks = |view: &View| view.attention.keys().cloned().collect::<Vec<_>>();
    world.see("both marks", |view| marks(view) == ["first", "z"]).await;
    world.call().await;
    world.act(switch("z"));
    world.act(Act::Look { on: true });
    let view = world.see("one mark less", |view| marks(view) == ["first"]).await;
    assert_eq!((name(&view), view.glance.as_ref().unwrap().bot.as_str()), ("GucciBot", "z"));
    // They see one and hear the other, so neither gets a new mark.
    phone.say("Hello again").await;
    world.tell("Hello to you.").await;
    world.hears("Okay.").await;
    assert_eq!(marks(&world.now().await), ["first"]);
}

// MARK: Settings

/// What v0.9.8 saved, with everything the user can set.
#[tokio::test]
async fn settings_from_before_there_were_seats_stay_as_they_were() {
    let mut world = World::new(|_, _| done("Okay.")).await;
    let mut before: Value = serde_json::from_str(&world.read("support/settings.json")).unwrap();
    before["bots"]["currentId"] = "z".into();
    let likes = json!({"pause": "long", "speed": 1.15, "speaksUp": false, "showsInTray": false, "theme": "dark",
        "appIcon": "bot", "keepsReady": false, "alerts": "quiet", "shortcut": "Control+Alt+KeyK", "attention": {"w": "question"}});
    before.as_object_mut().unwrap().extend(likes.as_object().unwrap().clone());
    before["fromTomorrow"] = json!({"a": 1});
    write(world.folder.path().join("support/settings.json"), before.to_string());
    world.open();
    let view = world.see("the start", View::can_submit).await;
    assert_eq!((name(&view), view.pause, view.theme, view.app_icon), ("Zebra", Pause::Long, Theme::Dark, AppIcon::Bot));
    assert!(!view.speaks_up && !view.shows_in_tray && !view.keeps_ready);
    assert_eq!(world.keys.lock().unwrap().0.as_deref(), Some("Control+Alt+KeyK"));

    let phone = world.other("phone");
    phone.see("the phone", View::can_submit).await;
    phone.act(switch("w"));
    phone.wait("Waffle", |view| is_called(view, "Waffle")).await;
    phone.act(Act::ChooseTheme { theme: Theme::Light });
    phone.see("the theme", |view| view.theme == Theme::Light).await;
    // An older GucciBot finds everything where it was.
    let after: Value = serde_json::from_str(&world.read("support/settings.json")).unwrap();
    for (key, value) in likes.as_object().unwrap().iter().filter(|(key, _)| *key != "attention") {
        assert_eq!(&after[key], value, "{key}");
    }
    assert_eq!((&after["bots"]["currentId"], &after["fromTomorrow"]), (&json!("z"), &json!({"a": 1})));
    assert_eq!((&after["seats"]["phone"]["bot"], &after["seats"]["phone"]["theme"]), (&json!("w"), &json!("light")));
}
