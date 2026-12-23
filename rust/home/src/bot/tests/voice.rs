//! Talks to the real app and listens to it, with everything that makes or hears a sound made up.

use std::rc::Rc;

use guccibot_core::brain::Heard;

use super::{
    super::{Answer, mouth::Mouth, shortcut},
    pretend::{COUGH, FAR, NEAR},
    *,
};
use crate::view::Attention;

fn is_listening(view: &View) -> bool {
    view.phase == Phase::Listening && !view.is_hearing_speech
}

impl Device {
    /// The view as it is right now. The screens get it a moment later.
    pub(super) async fn now(&self) -> View {
        let (tell, told) = tokio::sync::oneshot::channel();
        self.bot().run(move |here| _ = tell.send(here.draw()));
        told.await.unwrap()
    }

    pub(super) async fn see(&self, what: &str, is_true: impl Fn(&View) -> bool) -> View {
        let start = Instant::now();
        loop {
            let view = self.now().await;
            if is_true(&view) {
                return view;
            }
            assert!(start.elapsed() < Duration::from_secs(15), "{what}: {:?} {:?} {:?}", view.phase, texts(&view), view.problem);
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }

    pub(super) async fn press(&self) {
        self.act(Act::Talk);
        self.until("the microphone", || self.pretend.microphone() == Some(false)).await;
    }

    /// Holds the hotkey while saying this.
    pub(super) async fn ask(&self, words: &str) {
        self.press().await;
        self.pretend.say(words);
        self.act(Act::SendRecording);
    }

    pub(super) async fn ready(&self) -> View {
        let view = self.see("ready", |view| view.phase == Phase::Ready).await;
        self.until("the microphone to close", || self.pretend.microphone().is_none()).await;
        view
    }

    pub(super) async fn call(&self) {
        self.act(Act::StartCall);
        self.see("the call", is_listening).await;
        assert_eq!(self.pretend.microphone(), Some(true));
    }

    /// Says this in a call, and is quiet until it's clear that they're done.
    pub(super) async fn tell(&self, words: &str) {
        self.pretend.say(words);
        self.pretend.quiet(5).await;
    }

    pub(super) async fn hears(&self, words: &str) {
        self.until(&format!("hearing “{words}”"), || self.pretend.has_heard(words)).await;
    }

    pub(super) fn levels(&self) -> Vec<Option<f32>> {
        let changes = self.changes.lock().unwrap();
        changes.iter().filter_map(|change| if let Change::Level(level) = change { Some(*level) } else { None }).collect()
    }

    pub(super) fn times_heard(&self, words: &str) -> usize {
        self.pretend.heard().iter().filter(|it| *it == words).count()
    }
}

// MARK: Hold-to-talk

#[tokio::test]
async fn typed_and_spoken_usage_questions_get_fresh_private_reports_and_only_the_reply_is_heard() {
    let world = World::start(|_, message| {
        if !message.starts_with("[From Usage]") {
            done("(usage)")
        } else if message.contains("45% left") {
            done("You have 45 percent left.")
        } else {
            done("You have 8 percent left.")
        }
    })
    .await;
    let save = |used| {
        write(
            world.folder.path().join("t3home/caches/codex.json"),
            json!({
                "enabled":true, "instanceId":"codex","displayName":"private",
                "usageLimits":{"checkedAt":"2026-03-04T08:30:00Z","windows":[{"label":"Weekly","usedPercent":used}]}
            })
            .to_string(),
        )
    };
    save(55);
    world.submit("How much usage is left?");
    let view = world.see("the written reply", |view| last(view) == "You have 45 percent left." && view.can_submit()).await;
    assert_eq!(texts(&view), ["How much usage is left?", "You have 45 percent left."]);
    assert!(!world.last_sent().contains("private"));
    assert!(world.pretend.heard().is_empty());
    save(92);
    world.call().await;
    world.tell("What about now?").await;
    world.hears("You have 8 percent left.").await;
    let view = world.see("the call resumes", is_listening).await;
    assert!(world.last_sent().contains("8% left"));
    assert_eq!(world.pretend.heard(), ["You have 8 percent left."]);
    assert_eq!(
        texts(&view),
        ["How much usage is left?", "You have 45 percent left.", "What about now?", "You have 8 percent left."]
    );
}

#[tokio::test]
async fn holding_the_hotkey_gets_a_written_reply() {
    let world = World::start(|_, _| done("It's four. Time for tea.")).await;
    world.press().await;
    assert_eq!(world.see("listening", is_listening).await.status(), "Listening…");
    // Pressing it again, as with a key that repeats, changes nothing.
    world.act(Act::Talk);
    world.pretend.say("What time is it?");
    world.until("the levels", || world.levels().len() > 5).await;
    world.act(Act::SendRecording);
    world.see("the reply", |view| view.lines.len() == 2).await;
    let view = world.ready().await;
    assert_eq!(texts(&view), ["What time is it?", "It's four. Time for tea."]);
    // Only a call is out loud.
    assert!(world.pretend.heard().is_empty());
    assert_eq!(view.attention.get("first"), Some(&Attention::Message));
    assert!(world.last_sent().starts_with("What time is it?"), "{}", world.last_sent());
    assert_eq!(world.pretend.microphone(), None);
    let levels = world.levels();
    assert!(levels.iter().flatten().all(|level| *level > 0.9));
    assert_eq!((levels.iter().filter(|level| level.is_none()).count(), levels.last()), (1, Some(&None)));
    assert_eq!(world.changes.lock().unwrap().iter().filter(|change| matches!(change, Change::Heard)).count(), 1);
}

#[tokio::test]
async fn a_tap_or_a_recording_without_words_does_nothing() {
    let world = World::start(|_, _| done("Hm?")).await;
    // The key is up again before the microphone is even open.
    world.act(Act::Talk);
    world.act(Act::SendRecording);
    world.ready().await;
    // Much later, or it would be a double tap.
    tokio::time::sleep(Duration::from_millis(350)).await;
    world.press().await;
    world.pretend.say_as("Oops", NEAR, 1);
    world.act(Act::SendRecording);
    world.ready().await;
    world.until("the microphone to close", || world.pretend.microphone().is_none()).await;
    world.press().await;
    world.pretend.say_as("Ahem", NEAR, COUGH);
    world.pretend.feed(&[0.0; crate::voice::BLOCK]);
    world.act(Act::SendRecording);
    world.ready().await;
    // How long that one was says nothing about the next, also when both keys arrive at once.
    world.bot().run(|bots| {
        bots.talk();
        bots.send_recording();
    });
    let view = world.ready().await;
    assert_eq!((view.lines.len(), view.problem, world.sent_to("main").len()), (0, None, 0));
    assert!(world.pretend.heard().is_empty() && world.pretend.microphone().is_none());
}

#[tokio::test]
async fn the_first_and_the_last_word_are_not_cut_off() {
    let world = World::start(|_, _| done("Okay.")).await;
    world.until("the microphone to be kept ready", || world.pretend.desk().stands_by).await;
    world.pretend.say_early("Please");
    world.press().await;
    world.pretend.say("remember the");
    world.bot().act(Act::SendRecording);
    world.see("thinking", |view| view.phase == Phase::Thinking).await;
    // They're still on the last word as they let go.
    world.pretend.say_as("milk", NEAR, 1);
    world.pretend.hush();
    world.see("the answer", |view| view.lines.len() == 2).await;
    assert_eq!(texts(&world.ready().await), ["Please remember the milk", "Okay."]);
    assert_eq!(world.pretend.microphone(), None);

    // They let go by accident, and go right on.
    world.press().await;
    world.pretend.say("And then");
    world.bot().act(Act::SendRecording);
    world.see("thinking", |view| view.phase == Phase::Thinking).await;
    world.act(Act::Talk);
    world.see("listening", is_listening).await;
    world.pretend.say("buy some bread");
    world.act(Act::SendRecording);
    world.see("the answer", |view| view.lines.len() == 4).await;
    assert_eq!(texts(&world.ready().await)[2..], ["And then buy some bread", "Okay."]);

    // A microphone that says nothing more doesn't hold it up.
    world.press().await;
    world.pretend.say("Thanks a lot");
    world.bot().act(Act::SendRecording);
    world.see("the answer", |view| view.lines.len() == 6).await;
    // And a call can start before the recording is over.
    world.ready().await;
    world.press().await;
    world.pretend.say("Call me back");
    world.bot().act(Act::SendRecording);
    world.bot().act(Act::StartCall);
    world.see("the answer", |view| view.lines.len() == 8).await;
    world.see("the call", is_listening).await;
    assert_eq!(world.pretend.microphone(), Some(true));
}

#[tokio::test]
async fn two_taps_record_until_the_next_one() {
    let world = World::start(|_, _| done("Okay.")).await;
    let tap_twice = async || {
        // Both keys at once, however slow this computer is.
        world.bot().run(|bots| (0..2).for_each(|_| (bots.talk(), bots.send_recording()).1));
        let view = world.see("a locked recording", |view| view.is_locked).await;
        assert!(view.is_recording() && view.status() == "Recording…");
        world.until("the microphone", || world.pretend.microphone() == Some(false)).await;
    };
    tap_twice().await;
    world.pretend.say("Look, no hands");
    world.act(Act::Talk);
    world.act(Act::SendRecording);
    world.see("the answer", |view| view.lines.len() == 2).await;
    let view = world.ready().await;
    assert_eq!((texts(&view), view.is_locked), (vec!["Look, no hands", "Okay."], false));
    // The button works too, and Escape calls it off.
    tap_twice().await;
    world.pretend.say("Once more please");
    world.act(Act::SendRecording);
    world.see("the answer", |view| view.lines.len() == 4).await;
    world.ready().await;
    tap_twice().await;
    world.pretend.say("Never mind this");
    world.act(Act::CancelRecording);
    assert!(!world.ready().await.is_locked);
    world.until("the microphone to close", || world.pretend.microphone().is_none()).await;
    world.press().await;
    world.pretend.say("Nor this one");
    world.act(Act::CancelRecording);
    world.ready().await;
    world.act(Act::SendRecording);
    // A call takes over from it.
    tap_twice().await;
    world.act(Act::StartCall);
    world.until("the call", || world.pretend.microphone() == Some(true)).await;
    world.act(Act::CancelRecording);
    let view = world.see("the call", is_listening).await;
    assert_eq!((view.is_locked, view.lines.len(), world.sent_to("main").len()), (false, 4, 2));
}

#[tokio::test]
async fn the_microphone_is_only_kept_ready_when_the_user_wants_that() {
    let mut world = World::start(|_, _| done("Okay.")).await;
    let stands_by = async |world: &World, is_on: bool| {
        world.until("the microphone to change", || world.pretend.desk().stands_by == is_on).await;
    };
    stands_by(&world, true).await;
    world.call().await;
    world.act(Act::ToggleMute);
    stands_by(&world, false).await;
    world.act(Act::ToggleMute);
    world.until("the microphone", || world.pretend.microphone() == Some(true)).await;
    world.act(Act::HangUp);
    stands_by(&world, true).await;
    // The bots of another home have it now, whatever happens here.
    world.bot().go_elsewhere(true);
    stands_by(&world, false).await;
    world.act(Act::KeepReady { on: false });
    world.see("the change", |view| !view.keeps_ready).await;
    world.act(Act::KeepReady { on: true });
    world.see("the change back", |view| view.keeps_ready).await;
    assert!(!world.pretend.desk().stands_by);
    world.bot().go_elsewhere(false);
    stands_by(&world, true).await;
    world.act(Act::KeepReady { on: false });
    stands_by(&world, false).await;
    world.open();
    world.see("the start", View::can_submit).await;
    assert!(!world.now().await.keeps_ready && !world.pretend.desk().stands_by);
    world.ask("Does it still work?").await;
    world.see("the answer", |view| last(view) == "Okay.").await;
}

#[tokio::test]
async fn cutting_in_tells_the_bot_what_was_really_heard() {
    let world = World::start(|_, message| {
        done(if message.starts_with("Tell me a story") { "Once upon a time. There was a bot. The end." } else { "Okay." })
    })
    .await;
    world.call().await;
    world.pretend.stay_at("There was a bot.");
    world.tell("Tell me a story.").await;
    world.hears("There was a bot.").await;
    world.see("the whole story", |view| last(view).ends_with("The end.")).await;
    world.pretend.say("Not that one.");
    let view = world.see("silence", |view| view.is_hearing_speech && last(view).ends_with('…')).await;
    assert_eq!(last(&view), "Once upon a time. There was a bot. …");
    world.pretend.go_on();
    world.pretend.quiet(5).await;
    world.hears("Okay.").await;
    assert!(world.last_sent().contains("The user heard your last reply up to: \"Once upon a time. There was a bot.\""));
    assert!(!world.pretend.has_heard("The end."));
}

#[tokio::test]
async fn nothing_counts_as_heard_before_it_makes_a_sound() {
    let world = World::start(|_, message| done(if message.starts_with("Hi there bot") { "Hello you." } else { "Okay." })).await;
    world.call().await;
    world.pretend.wait_before("Hello you.");
    world.tell("Hi there bot.").await;
    world.see("the words", |view| view.phase == Phase::Speaking).await;
    world.act(Act::Stop);
    let view = world.see("listening", is_listening).await;
    assert_eq!(last(&view), "Hello you.");
    world.tell("What was that?").await;
    world.hears("Okay.").await;
    assert!(world.last_sent().contains("The user heard none of your last reply."));
    assert!(!world.pretend.has_heard("Hello you."));
}

#[tokio::test]
async fn words_after_a_breath_belong_to_the_ones_before() {
    let world = World::start(|_, message| if message.contains("Paris") { done("Sunny.") } else { running("") }).await;
    world.ask("How's the weather").await;
    world.see("thinking", |view| view.phase == Phase::Thinking && view.lines.len() == 1).await;
    world.ask("In Paris I mean").await;
    world.see("the answer", |view| last(view) == "Sunny.").await;
    assert_eq!(texts(&world.ready().await), ["How's the weather In Paris I mean", "Sunny."]);
    // After Stop it's a new thought.
    world.ask("And what about").await;
    world.see("thinking", |view| view.phase == Phase::Thinking && view.lines.len() == 3).await;
    world.act(Act::Stop);
    world.ready().await;
    world.ask("Is Paris big?").await;
    world.see("the answer", |view| view.lines.len() == 5).await;
    assert_eq!(texts(&world.ready().await)[2..], ["And what about", "Is Paris big?", "Sunny."]);
}

#[tokio::test]
async fn a_long_wait_in_a_call_is_not_silent() {
    let mut world =
        World::new(|_, message| if message.starts_with("Think hard please") { running("") } else { done("Done.") }).await;
    world.second = Duration::from_millis(40);
    world.open();
    world.see("the start", View::can_submit).await;
    world.submit("Think hard please");
    world.see("thinking", |view| view.lines.len() == 1).await;
    tokio::time::sleep(world.second * 9).await;
    assert!(world.pretend.heard().is_empty(), "typed words get a written answer");
    world.act(Act::Stop);
    world.ready().await;
    world.ask("Think hard please").await;
    world.see("thinking", |view| view.lines.len() == 2).await;
    tokio::time::sleep(world.second * 9).await;
    assert!(world.pretend.heard().is_empty(), "so do spoken words outside a call");
    world.act(Act::Stop);
    world.ready().await;
    world.call().await;
    world.tell("Think hard please.").await;
    world.hears("Still on it.").await;
    world.act(Act::Stop);
    world.see("listening", is_listening).await;
    tokio::time::sleep(world.second * 9).await;
    assert_eq!(world.pretend.heard(), ["Still on it."]);
}

#[tokio::test]
async fn a_fault_is_said_aloud_only_in_a_call() {
    let world = World::start(|_, _| ("".into(), "failed")).await;
    world.ask("Do the impossible").await;
    let view = world.see("the problem", |view| view.problem.is_some() && view.phase == Phase::Ready).await;
    assert!(view.problem.unwrap().starts_with("The brain stopped before it finished."));
    assert!(world.pretend.heard().is_empty());
    world.ready().await;
    world.call().await;
    world.tell("Do the impossible.").await;
    world.hears("Sorry, something went wrong.").await;
    let view = world.ready().await;
    assert!(view.problem.unwrap().starts_with("The brain stopped before it finished."));
    assert!(!view.is_hands_free);

    world.pretend.desk().no_microphone = Some("I couldn't open the microphone.".into());
    world.act(Act::Talk);
    world.see("the problem", |view| view.problem.as_deref() == Some("I couldn't open the microphone.")).await;
    world.pretend.desk().no_microphone = None;
    world.press().await;
    world.pretend.lose_microphone();
    let view = world.see("the problem", |view| view.problem.as_deref().is_some_and(|it| it.contains("lost"))).await;
    assert_eq!(view.phase, Phase::Ready);
}

// MARK: Dictation

#[tokio::test]
async fn dictated_words_go_into_the_draft() {
    let mut world = World::new(|_, _| done("Okay.")).await;
    world.second = Duration::from_millis(50);
    world.open();
    world.see("the start", View::can_submit).await;
    world.act(Act::Type { bot: "first".into(), text: "Dear Ann,".into() });
    world.act(Act::StartDictation);
    world.until("the microphone", || world.pretend.microphone() == Some(false)).await;
    let view = world.see("dictating", |view| view.phase.is_dictating()).await;
    assert_eq!((view.draft.dictation.as_deref(), view.status().as_str()), (Some(""), "Dictating…"));
    world.pretend.say("thanks for the");
    world.see("a preview", |view| view.draft.dictation.as_deref() == Some("thanks for the")).await;
    // The hotkey must never send it.
    world.act(Act::Talk);
    world.act(Act::SendRecording);
    world.pretend.say("lovely flowers.");
    world.see("a longer preview", |view| view.draft.dictation.as_deref() == Some("thanks for the lovely flowers.")).await;
    world.pretend.say("See you soon.");
    world.act(Act::FinishDictation);
    let view = world.ready().await;
    assert_eq!(view.draft.text, "Dear Ann, thanks for the lovely flowers. See you soon.");
    assert_eq!((view.draft.dictation, view.draft.revision, view.draft.problem), (None, 1, None));
    assert_eq!((view.lines.len(), world.pretend.microphone(), world.levels().last()), (0, None, Some(&None)));
    world.act(Act::Submit { bot: "first".into(), asked: None });
    world.see("the answer", |view| last(view) == "Okay.").await;
    assert!(world.pretend.heard().is_empty());
}

#[tokio::test]
async fn saying_at_tags_a_bot_wherever_they_talk() {
    let mut world = World::new(|_, _| done("Okay.")).await;
    world.second = Duration::from_millis(50);
    world.open();
    world.see("the start", View::can_submit).await;
    world.act(Act::StartDictation);
    world.until("the microphone", || world.pretend.microphone() == Some(false)).await;
    world.pretend.say("Ask at Waffle");
    world.see("a preview", |view| view.draft.dictation.as_deref() == Some("Ask @Waffle")).await;
    world.pretend.say("or at Zebra.");
    world.act(Act::FinishDictation);
    assert_eq!(world.ready().await.draft.text, "Ask @Waffle or @Zebra.");
    world.ask("At Pumpkin is late").await;
    world.see("the answer", |view| texts(view) == ["@Pumpkin is late", "Okay."]).await;
    assert!(world.last_sent().contains("\n- @Pumpkin: the bot named Pumpkin"), "{}", world.last_sent());
    world.ready().await;
    world.call().await;
    world.tell("Tell at Waffle.").await;
    world.see("the answer in a call", |view| texts(view)[2..] == ["Tell @Waffle.", "Okay."]).await;
    // What they type stays as it is.
    world.act(Act::HangUp);
    world.ready().await;
    world.act(Act::Type { bot: "first".into(), text: "Meet at Waffle".into() });
    world.act(Act::Submit { bot: "first".into(), asked: None });
    world.see("the typed words", |view| texts(view)[4..] == ["Meet at Waffle", "Okay."]).await;
}

#[tokio::test]
async fn dictation_can_be_called_off_or_go_wrong() {
    let mut world = World::new(|_, _| done("Okay.")).await;
    world.second = Duration::from_millis(50);
    world.open();
    world.see("the start", View::can_submit).await;
    let start = async || {
        world.ready().await;
        world.act(Act::StartDictation);
        world.until("the microphone", || world.pretend.microphone() == Some(false)).await;
    };
    world.act(Act::Type { bot: "first".into(), text: "Hi ".into() });
    start().await;
    world.pretend.say("never mind this");
    world.see("a preview", |view| view.draft.dictation.as_deref() == Some("never mind this")).await;
    world.act(Act::CancelDictation);
    let view = world.ready().await;
    assert_eq!((view.draft.text.as_str(), view.draft.dictation, view.draft.revision), ("Hi ", None, 0));
    world.until("the microphone to close", || world.pretend.microphone().is_none()).await;

    start().await;
    world.act(Act::FinishDictation);
    let view = world.see("no words", |view| view.draft.problem.is_some()).await;
    assert_eq!(view.draft.problem.as_deref(), Some("I didn’t hear any words. Try dictating again."));

    start().await;
    world.pretend.say("half of it");
    world.see("a preview", |view| view.draft.dictation.as_deref() == Some("half of it")).await;
    world.pretend.desk().is_deaf = true;
    world.act(Act::FinishDictation);
    let view = world.ready().await;
    assert_eq!(view.draft.text, "Hi half of it");
    assert_eq!(view.draft.problem.as_deref(), Some("I couldn’t finish transcribing. Check the preview before sending."));
    world.pretend.desk().is_deaf = false;

    // Without a microphone there's still everything up to there.
    start().await;
    world.pretend.say("and more");
    world.pretend.lose_microphone();
    world.see("the words", |view| view.draft.text == "Hi half of it and more").await;

    world.pretend.desk().no_microphone = Some("I couldn't open the microphone.".into());
    world.act(Act::StartDictation);
    let view = world.see("the problem", |view| view.draft.problem.is_some()).await;
    assert_eq!((view.draft.problem.as_deref(), view.problem), (Some("I couldn't open the microphone."), None));
    world.pretend.desk().no_microphone = None;

    // Switching bots drops it too.
    world.ready().await;
    start().await;
    world.act(switch("w"));
    world.see("Waffle", |view| name(view) == "Waffle" && view.phase == Phase::Ready).await;
    world.until("the microphone to close", || world.pretend.microphone().is_none()).await;
}

// MARK: Calls

#[tokio::test]
async fn a_call_goes_on_for_several_turns() {
    let world =
        World::start(|_, message| done(if message.starts_with("How are you?") { "Fine, thanks." } else { "Bye for now." })).await;
    world.call().await;
    world.pretend.say("How are you?");
    let view = world.see("hearing them", |view| view.is_hearing_speech).await;
    assert_eq!((view.status().as_str(), view.can_submit()), ("Hearing you…", false));
    world.pretend.quiet(5).await;
    world.hears("Fine, thanks.").await;
    world.see("listening again", is_listening).await;
    // Typed words get a spoken answer too, and a cough none at all.
    world.submit("Got to go");
    world.hears("Bye for now.").await;
    world.see("listening again", is_listening).await;
    world.pretend.say_as("Ahem", NEAR, COUGH);
    world.pretend.quiet(8).await;
    world.tell("I said bye.").await;
    world.until("the last answer", || world.times_heard("Bye for now.") == 2).await;
    let view = world.see("listening again", is_listening).await;
    let said = ["How are you?", "Fine, thanks.", "Got to go", "Bye for now.", "I said bye.", "Bye for now."];
    assert_eq!(texts(&view), said);
    world.act(Act::HangUp);
    let view = world.ready().await;
    assert!(!view.is_hands_free);
    world.until("the microphone to close", || world.pretend.microphone().is_none()).await;
    assert_eq!(world.levels().last(), Some(&None));
}

#[tokio::test]
async fn only_a_person_who_means_it_cuts_in() {
    let story = "Long ago there lived a bear. He loved honey.";
    let world = World::start(move |_, message| done(if message.starts_with("A story please.") { story } else { "Okay." })).await;
    world.call().await;
    world.pretend.stay_at("He loved honey.");
    world.tell("A story please.").await;
    world.hears("He loved honey.").await;
    // A faint TV doesn't even make it talk softly.
    world.pretend.say_as("Stop the car right now!", FAR, 6);
    world.pretend.quiet(1).await;
    assert!(!world.pretend.desk().is_low);
    world.pretend.quiet(4).await;
    // Nor does it listen to itself or to a nod, but it's careful meanwhile.
    for words in ["There lived a bear, he loved", "Uh-huh."] {
        world.pretend.say(words);
        world.until("a soft voice", || world.pretend.desk().is_low).await;
        world.pretend.quiet(5).await;
        assert!(!world.pretend.desk().is_low, "{words}");
        assert_eq!(world.now().await.phase, Phase::Speaking, "{words}");
    }
    world.pretend.say("Stop, that's enough.");
    let view = world.see("silence", |view| view.is_hearing_speech).await;
    assert_eq!((view.phase.clone(), last(&view)), (Phase::Listening, story));
    world.pretend.quiet(5).await;
    world.hears("Okay.").await;
    assert!(world.last_sent().contains(&format!("The user heard your last reply up to: \"{story}\"")));
    assert_eq!(world.sent_to("main").len(), 2);
}

#[tokio::test]
async fn words_for_someone_else_leave_no_trace() {
    let world = World::start(|_, message| done(if message.starts_with("Dinner") { "(not for me)" } else { "Okay." })).await;
    world.call().await;
    world.tell("Dinner is ready, kids!").await;
    world.until("the words", || world.sent_to("main").len() == 1).await;
    let view = world.see("listening", |view| is_listening(view) && view.lines.is_empty()).await;
    assert_eq!((view.problem, world.pretend.heard().len()), (None, 0));
    world.tell("Can you set a timer?").await;
    world.hears("Okay.").await;
}

#[tokio::test]
async fn an_unfinished_sentence_gets_more_time() {
    let world = World::start(|_, _| done("Calling Bob.")).await;
    world.call().await;
    world.pretend.say("I want you to");
    // Over a second is enough for anything else.
    world.pretend.quiet(6).await;
    assert!(world.now().await.is_hearing_speech);
    world.tell("call Bob.").await;
    world.hears("Calling Bob.").await;
    assert_eq!(texts(&world.now().await), ["I want you to call Bob.", "Calling Bob."]);
    world.see("listening again", is_listening).await;
    world.act(Act::ChoosePause { pause: Pause::Long });
    world.see("the pause", |view| view.pause == Pause::Long).await;
    world.tell("Thank you very much.").await;
    assert!(world.now().await.is_hearing_speech);
    world.pretend.quiet(4).await;
    world.until("the answer", || world.times_heard("Calling Bob.") == 2).await;
}

#[tokio::test]
async fn muting_lets_go_of_the_microphone() {
    let world = World::start(|_, message| done(if message.contains("story") { "One. Two." } else { "Okay." })).await;
    world.call().await;
    world.pretend.say("Nobody should");
    world.see("hearing them", |view| view.is_hearing_speech).await;
    world.act(Act::ToggleMute);
    let view = world.see("mute", |view| view.is_muted).await;
    assert_eq!((view.is_hands_free, view.status().as_str(), view.is_hearing_speech), (true, "Microphone muted", false));
    world.until("the microphone to close", || world.pretend.microphone().is_none()).await;
    // It still talks, and typing works.
    world.pretend.stay_at("One.");
    world.submit("Type me a story");
    world.hears("One.").await;
    world.act(Act::ToggleMute);
    world.until("the microphone", || world.pretend.microphone() == Some(true)).await;
    world.pretend.go_on();
    world.hears("Two.").await;
    let view = world.see("listening", is_listening).await;
    assert!(!view.is_muted);
    world.tell("Can you hear me?").await;
    world.hears("Okay.").await;
    assert!(!texts(&world.now().await).concat().contains("Nobody"));
    world.act(Act::HangUp);
    world.ready().await;
}

#[tokio::test]
async fn five_quiet_minutes_end_a_call() {
    let mut world = World::new(|_, _| done("Okay.")).await;
    world.second = Duration::from_millis(3);
    world.open();
    world.see("the start", View::can_submit).await;
    for is_muted in [false, true] {
        let start = Instant::now();
        world.act(Act::StartCall);
        world.see("the call", |view| view.is_hands_free && view.phase == Phase::Listening).await;
        if is_muted {
            world.act(Act::ToggleMute);
        }
        let view = world.see("the end", |view| !view.is_hands_free).await;
        assert!(start.elapsed() > world.second * 300);
        assert_eq!(view.problem.as_deref(), Some("I turned hands-free off after five quiet minutes."));
        assert!(!view.is_muted);
        world.until("the microphone to close", || world.pretend.microphone().is_none()).await;
        world.act(Act::DismissProblem);
        world.see("ready", |view| view.problem.is_none() && view.phase == Phase::Ready).await;
    }
}

#[tokio::test]
async fn a_microphone_that_fails_ends_the_call() {
    let world = World::start(|_, _| done("Okay.")).await;
    let ends = async |count: usize| {
        world.until("the apology", || world.times_heard("Sorry, something went wrong.") == count).await;
        let view = world.see("the end", |view| view.phase == Phase::Ready && !view.is_hands_free).await;
        assert!(!view.is_muted && !view.is_hearing_speech && view.problem.is_some());
        world.until("the microphone to close", || world.pretend.microphone().is_none()).await;
        assert_eq!(last(&world.say("Still there?").await), "Okay.");
    };
    // While they're talking.
    world.call().await;
    world.pretend.say("Are you still");
    world.see("hearing them", |view| view.is_hearing_speech).await;
    world.pretend.lose_microphone();
    ends(1).await;
    // After a mute.
    world.call().await;
    world.act(Act::ToggleMute);
    world.see("mute", |view| view.is_muted).await;
    world.pretend.desk().no_microphone = Some("I couldn't open the microphone.".into());
    world.act(Act::ToggleMute);
    ends(2).await;
    // Right away.
    world.act(Act::StartCall);
    ends(3).await;
    world.pretend.desk().no_microphone = None;
    // The ears give up.
    world.call().await;
    world.pretend.desk().is_deaf = true;
    world.pretend.say("Can you hear me?");
    ends(4).await;
}

#[tokio::test]
async fn a_panic_in_a_call_ends_it() {
    let world = World::start(|_, _| done("Okay.")).await;
    world.call().await;
    world.pretend.desk().panics = true;
    world.pretend.say("Break down please");
    let view = world.see("trouble", |view| matches!(view.phase, Phase::Broken(_))).await;
    assert!(!view.is_hands_free && !view.is_hearing_speech);
    world.until("the microphone to close", || world.pretend.microphone().is_none()).await;
    world.pretend.desk().panics = false;
    world.act(Act::TryAgain);
    world.see("a new start", View::can_submit).await;
    world.call().await;
    world.tell("Are you back?").await;
    world.hears("Okay.").await;
}

#[tokio::test]
async fn another_bot_takes_over_the_call_with_its_own_voice() {
    let mut world =
        World::new(|thread, _| done(if thread == "main" { "(switch Waffle)\nHere's Waffle." } else { "Waffle here." })).await;
    let settings = world.read("support/settings.json");
    write(
        world.folder.path().join("support/settings.json"),
        settings.replace(r#""name":"Waffle","voice":"Harper""#, r#""name":"Waffle","voice":"Zoey""#),
    );
    world.open();
    world.see("the start", View::can_submit).await;
    world.call().await;
    world.tell("Put Waffle on please.").await;
    world.hears("Here's Waffle.").await;
    world.see("Waffle", |view| name(view) == "Waffle" && is_listening(view)).await;
    world.tell("Hello Waffle, how's it going?").await;
    world.hears("Waffle here.").await;
    let made = world.pretend.desk().made.clone();
    assert_eq!(made, [("Here's Waffle.".into(), "Harper".into()), ("Waffle here.".into(), "Zoey".into())]);
    world.see("listening", is_listening).await;
}

/// The bot whose chat the window shows, and what's in it.
fn window(view: &View) -> (&str, Vec<&str>) {
    let lines = view.glance.as_ref().map_or(&view.lines, |glance| glance.lines.as_ref().unwrap());
    (&view.shown().name, lines.iter().map(|line| line.text.as_str()).collect())
}

impl World {
    /// Opens another bot's chat during a call.
    async fn glance(&self, id: &str) -> View {
        self.act(switch(id));
        self.see("the other chat", |view| view.glance.as_ref().is_some_and(|it| it.bot == id && it.lines.is_some())).await
    }

    /// The app, whose bots each say their own name, with a conversation Waffle had before.
    async fn with_waffle() -> Self {
        let mut world = Self::new(|thread, _| done(if thread == "main" { "GucciBot here." } else { "Waffle here." })).await;
        let settings = world.read("support/settings.json");
        let waffle = r#""name":"Waffle""#;
        assert!(settings.contains(waffle));
        let settings = settings.replace(waffle, r#""name":"Waffle","thread":"waffle""#);
        write(world.folder.path().join("support/settings.json"), settings);
        world.threads.sent.lock().unwrap().push(("waffle".into(), "Hi Waffle".into()));
        world.open();
        world.see("the start", View::can_submit).await;
        world
    }
}

#[tokio::test]
async fn opening_another_bots_chat_leaves_the_call_where_it_is() {
    let world = World::with_waffle().await;
    world.call().await;
    world.bot().run(|bots| bots.notice("w", Attention::Finished));
    let view = world.see("news from Waffle", |view| view.attention.contains_key("w")).await;
    assert_eq!((window(&view).0, view.glance.is_none()), ("GucciBot", true), "news by itself changes nothing");

    // They open it while GucciBot talks, and it goes on.
    world.pretend.stay_at("GucciBot here.");
    world.tell("Are you still there?").await;
    world.hears("GucciBot here.").await;
    let view = world.glance("w").await;
    assert_eq!((name(&view), window(&view)), ("GucciBot", ("Waffle", vec!["Hi Waffle", "Waffle here."])));
    assert_eq!((view.attention.contains_key("w"), view.phase), (false, Phase::Speaking));
    world.pretend.go_on();
    world.see("listening", is_listening).await;

    world.tell("And are you now?").await;
    world.until("the answer", || world.times_heard("GucciBot here.") == 2).await;
    let view = world.see("listening", is_listening).await;
    assert_eq!(texts(&view), ["Are you still there?", "GucciBot here.", "And are you now?", "GucciBot here."]);
    assert_eq!(window(&view), ("Waffle", vec!["Hi Waffle", "Waffle here."]));
    assert_eq!((world.pretend.heard(), world.sent_to("waffle").len()), (vec!["GucciBot here.".to_string(); 2], 1));

    // Back in GucciBot's chat everything they said is there.
    world.act(switch("first"));
    let view = world.see("GucciBot", |view| view.glance.is_none()).await;
    assert_eq!((window(&view).0, view.lines.len(), view.is_hands_free), ("GucciBot", 4, true));
}

#[tokio::test]
async fn the_call_moves_only_when_they_choose_that() {
    let world = World::with_waffle().await;
    world.call().await;
    world.glance("w").await;
    world.act(Act::PutThrough { id: "w".into() });
    world.see("Waffle", |view| name(view) == "Waffle" && view.glance.is_none() && is_listening(view)).await;
    assert_eq!(world.pretend.microphone(), Some(true));
    world.tell("Hello Waffle, how's it going?").await;
    world.hears("Waffle here.").await;
    assert_eq!((world.pretend.heard(), world.sent_to("main").len()), (vec!["Waffle here.".to_string()], 0));
}

#[tokio::test]
async fn after_the_call_they_talk_to_the_bot_they_see() {
    let mut world = World::with_waffle().await;
    world.call().await;
    world.glance("w").await;
    world.act(Act::HangUp);
    let view = world.see("Waffle", |view| name(view) == "Waffle" && view.phase == Phase::Ready).await;
    assert_eq!((window(&view), view.is_hands_free), (("Waffle", vec!["Hi Waffle", "Waffle here."]), false));
    world.until("the microphone to close", || world.pretend.microphone().is_none()).await;
    // A call started there is with that bot.
    world.call().await;
    world.tell("Hello Waffle, how's it going?").await;
    world.hears("Waffle here.").await;
    assert!(world.sent_to("main").is_empty());

    // A call that ends by itself still says why.
    world.second = Duration::from_millis(3);
    world.open();
    world.see("the start", View::can_submit).await;
    world.act(Act::StartCall);
    world.see("the call", |view| view.is_hands_free).await;
    world.act(switch("first"));
    let view = world.see("the end", |view| !view.is_hands_free && view.phase == Phase::Ready).await;
    assert_eq!(name(&view), "GucciBot");
    assert_eq!(view.problem.as_deref(), Some("I turned hands-free off after five quiet minutes."));
}

#[tokio::test]
async fn an_answer_for_the_bot_they_only_look_at_is_shown_and_not_said() {
    let world = World::start(with_news).await;
    world.act(switch("z"));
    world.see("Zebra", |view| name(view) == "Zebra" && view.phase == Phase::Ready).await;
    world.call().await;
    world.glance("first").await;
    // GucciBot asked Waffle something before they moved on, and now hears back.
    world.bot().run(|bots| {
        bots.change().answers.add(Answer::new("first", "Waffle", "Say hi.".into(), Heard::Answer));
        bots.look_again();
        bots.speak_up_when_quiet();
    });
    let view = world.see("the answer", |view| window(view).1.contains(&"Waffle answered: “Say hi.”")).await;
    assert_eq!((name(&view), is_listening(&view), world.pretend.heard().len()), ("Zebra", true, 0));
    // It tells them itself once they talk to it.
    world.act(Act::PutThrough { id: "first".into() });
    world.hears("Waffle says hi.").await;
}

#[tokio::test]
async fn nothing_in_the_window_touches_the_chat_behind_it() {
    let world = World::with_waffle().await;
    world.call().await;
    world.tell("Are you still there?").await;
    world.hears("GucciBot here.").await;
    world.see("listening", is_listening).await;
    world.glance("w").await;
    world.act(Act::NewConversation);
    world.bot().attach(vec![Attachment { name: "a.png".into(), data: vec![] }]).await;
    let view = world.see("the call", is_listening).await;
    assert_eq!((texts(&view).len(), &view.draft.problem, view.draft.is_importing()), (2, &None, false));
    // A new bot doesn't take the call either.
    world.act(Act::Make { name: "Max".into(), job: String::new(), voice: String::new(), appearance: None });
    let view = world.see("Max", |view| view.shown().name == "Max").await;
    assert_eq!((name(&view), view.is_hands_free), ("GucciBot", true));
}

#[tokio::test]
async fn deleting_a_bot_never_hands_its_call_to_another() {
    let world = World::with_waffle().await;
    world.call().await;
    world.glance("w").await;
    // The one they look at: they're back with the one they talk to.
    world.act(Act::Delete { id: "w".into() });
    let view = world.see("GucciBot", |view| view.glance.is_none()).await;
    assert_eq!((window(&view).0, is_listening(&view), names(&view)), ("GucciBot", true, vec!["GucciBot", "Zebra", "Pumpkin"]));
    // The one they talk to: the call is over.
    world.act(Act::Delete { id: "first".into() });
    let view = world.see("Zebra", |view| name(view) == "Zebra" && view.phase == Phase::Ready).await;
    assert_eq!((view.is_hands_free, names(&view)), (false, vec!["Zebra", "Pumpkin"]));
    world.until("the microphone to close", || world.pretend.microphone().is_none()).await;
}

// MARK: Speaking up

pub(super) fn with_news(_: &str, message: &str) -> Reply {
    done(match message {
        _ if message.starts_with("[News from a thread]") => "Dashboard is done.",
        _ if message.starts_with("[Answer from another bot]") => "Waffle says hi.",
        _ if message.starts_with("Ask Dashboard please") => "(tell dash)\nAdd a dark theme.",
        _ if message.starts_with("Ask Waffle please") => "(send Waffle)\nSay hi.",
        _ => "Okay.",
    })
}

/// The user hangs up while the bot is still writing its reply to the news.
#[tokio::test(flavor = "multi_thread")]
async fn hanging_up_while_the_news_is_answered_still_carries_out_its_orders() {
    let world = World::start(|thread, message| {
        done(match message {
            _ if thread == "dash" => "The dark theme is in.",
            _ if message.starts_with("[News from a thread]") => {
                "(send Waffle)
Dashboard has its dark theme."
            }
            _ if message.starts_with("Ask Dashboard please") => {
                "(tell dash)
Add a dark theme."
            }
            _ => "Okay.",
        })
    })
    .await;
    world.see("the threads", |view| view.contacts.iter().any(|contact| contact.name == "Dashboard")).await;
    world.call().await;
    world.tell("Ask Dashboard please.").await;
    world.hears("Sent to Dashboard.").await;
    world.threads.held.lock().unwrap().push("main".into());
    world.until("the news", || world.sent_to("main").iter().any(|message| message.starts_with("[News from a thread]"))).await;
    world.see("the answer coming", |view| view.phase == Phase::Thinking).await;
    world.act(Act::HangUp);
    world.see("the end of the call", |view| !view.is_hands_free).await;
    world.threads.held.lock().unwrap().clear();
    let is_sent = |message: &String| {
        message.starts_with(
            "[Message from another bot]
GucciBot: Dashboard has its dark theme.",
        )
    };
    world.until("the message for Waffle", || world.sent_to("new-1").iter().any(is_sent)).await;
}

#[tokio::test]
async fn news_is_told_once_and_only_when_nobody_talks() {
    let world = World::start(with_news).await;
    world.see("the threads", |view| view.contacts.iter().any(|contact| contact.name == "Dashboard")).await;
    world.call().await;
    world.tell("Ask Dashboard please.").await;
    world.hears("Sent to Dashboard.").await;
    world.see("listening", is_listening).await;
    // It finishes while they're talking.
    world.pretend.say("By the way.");
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert!(world.now().await.is_hearing_speech);
    world.pretend.wait_before("Dashboard is done.");
    world.pretend.quiet(5).await;
    world.hears("Okay.").await;
    world.see("the news", |view| last(view) == "Dashboard is done." && view.phase == Phase::Speaking).await;
    // They cut in before it made a sound, so it comes up again.
    world.pretend.say("One more thing.");
    world.see("hearing them", |view| view.is_hearing_speech).await;
    world.pretend.go_on();
    world.pretend.quiet(5).await;
    world.hears("Dashboard is done.").await;
    let view = world.see("listening", is_listening).await;
    assert_eq!(texts(&view).iter().filter(|text| **text == "Dashboard is done.").count(), 2);
    assert_eq!(world.times_heard("Dashboard is done."), 1);
    world.tell("Anything else?").await;
    world.until("the answer", || world.times_heard("Okay.") == 3).await;
    world.see("listening", is_listening).await;
    assert_eq!(world.times_heard("Dashboard is done."), 1);
}

#[tokio::test]
async fn news_is_only_said_in_a_call_and_when_the_user_wants_that() {
    let world = World::start(with_news).await;
    world.ask("Ask Dashboard please").await;
    world.see("the news", |view| last(view) == "Dashboard is done." && view.can_submit()).await;
    assert!(world.pretend.heard().is_empty());
    world.ready().await;
    world.act(Act::SpeakUp { on: false });
    world.call().await;
    world.tell("Ask Dashboard please.").await;
    let is_news = |view: &View| texts(view).iter().filter(|it| **it == "Dashboard is done.").count() == 2;
    world.see("the news again", |view| is_news(view) && is_listening(view)).await;
    assert_eq!(world.pretend.heard(), ["Sent."]);
}

#[tokio::test]
async fn an_answer_from_another_bot_is_only_said_in_a_call() {
    let world = World::start(with_news).await;
    world.say("Ask Waffle please").await;
    world.see("the answer", |view| last(view) == "Waffle says hi." && view.can_submit()).await;
    world.ask("Ask Waffle please").await;
    let is_answer = |view: &View| texts(view).iter().filter(|it| **it == "Waffle says hi.").count() == 2;
    world.see("the next answer", |view| is_answer(view) && view.can_submit()).await;
    assert!(world.pretend.heard().is_empty());
    world.ready().await;
    world.call().await;
    world.tell("Ask Waffle please").await;
    world.pretend.quiet(4).await;
    world.hears("Waffle says hi.").await;
    world.see("listening", is_listening).await;
    assert_eq!(world.pretend.heard(), ["Sent to Waffle.", "Waffle says hi."]);
}

#[tokio::test]
async fn what_does_not_work_is_said_aloud_in_a_call() {
    let world = World::start(|_, message| {
        done(match message {
            _ if message.starts_with("[Order not carried out]") => "My mistake.",
            _ if message.starts_with("Call nobody please") => "(switch Nobody)",
            _ if message.starts_with("Change your voice please") => "(voice Alfie)",
            _ => "Okay.",
        })
    })
    .await;
    world.ask("Call nobody please").await;
    let view = world.see("the retry", |view| last(view) == "My mistake." && view.can_submit()).await;
    assert_eq!((view.problem.as_deref(), world.pretend.heard().len()), (Some("There's no bot called Nobody."), 0));
    world.ready().await;
    world.call().await;
    world.tell("Call nobody please.").await;
    world.until("the retry", || world.times_heard("My mistake.") == 1).await;
    assert_eq!(world.pretend.heard(), ["Sorry, I couldn't find Nobody.", "My mistake."]);
    world.see("listening", is_listening).await;
    world.act(Act::HangUp);
    world.ready().await;
    // They asked to hear the new voice, so they do outside a call too.
    world.ask("Change your voice please").await;
    world.hears("How's this?").await;
    world.ready().await;
    world.act(Act::ChooseVoice { name: "Zoey".into() });
    world.hears("Hi, I'm Zoey.").await;
    world.ready().await;
    let made = world.pretend.desk().made.clone();
    assert_eq!(made[2..], [("How's this?".into(), "Alfie".into()), ("Hi, I'm Zoey.".into(), "Zoey".into())]);
}

// MARK: Speed

fn speed(multiple: f64) -> Speed {
    Speed::try_from(multiple).unwrap()
}

#[tokio::test]
async fn a_bot_changes_its_own_speed_but_not_by_changing_another_ones() {
    let world = World::start(|_, message| {
        done(match message {
            _ if message.starts_with("Faster please") => "(speed 1.5)",
            _ if message.starts_with("Faster still") => "(speed 3)",
            _ if message.starts_with("Make a slow bot") => "(new bot Sloth)\n(speed 0.7)\nDone.",
            _ => "Okay.",
        })
    })
    .await;
    // Typed, so the rest of the reply is written, but they asked to hear this.
    world.submit("Faster please");
    world.hears("How's this?").await;
    let view = world.ready().await;
    assert_eq!(view.roster.current().speed, Some(speed(1.5)));
    assert_eq!(world.pretend.length_of("How's this?"), Some(1_600));
    world.call().await;
    world.tell("Faster still.").await;
    world.hears("Sorry, I can't talk at that speed.").await;
    world.hears("Okay.").await;
    world.see("listening", is_listening).await;
    let asked = world.sent_to("main").into_iter().find(|it| it.starts_with("Faster still")).unwrap();
    assert!(asked.contains("[Your voice]\nHarper, at 1.5× speed"), "so it knows where a bit faster goes on from");
    assert!(world.last_sent().contains("3 is no speed. They go from 0.7 to 1.5."));
    world.tell("Make a slow bot.").await;
    world.hears("Done.").await;
    let view = world.see("listening", is_listening).await;
    assert_eq!(view.roster.named("Sloth").unwrap().speed, Some(speed(0.7)));
    assert_eq!(view.roster.current().speed, Some(speed(1.5)));
    assert_eq!(world.pretend.length_of("Done."), Some(1_600));
}

#[tokio::test]
async fn a_bot_talks_at_everyones_speed_until_it_has_its_own() {
    let world = World::start(|_, _| done("Okay.")).await;
    world.ready().await;
    world.act(Act::ChooseSpeed { speed: speed(1.5) });
    world.hears("Hi, I'm Harper.").await;
    world.ready().await;
    assert_eq!(world.pretend.length_of("Hi, I'm Harper."), Some(1_600));
    world.act(Act::ChooseBotSpeed { speed: Some(speed(0.7)) });
    world.until("a slower sample", || world.pretend.length_of("Hi, I'm Harper.") == Some(3_429)).await;
    world.ready().await;
    world.act(Act::ChooseBotSpeed { speed: None });
    world.until("everyone's speed again", || world.pretend.length_of("Hi, I'm Harper.") == Some(1_600)).await;
    let view = world.ready().await;
    assert_eq!((view.speed, view.roster.current().speed), (speed(1.5), None));
    world.call().await;
    world.tell("Hello.").await;
    world.hears("Okay.").await;
    world.see("listening", is_listening).await;
    assert_eq!(world.pretend.length_of("Okay."), Some(1_600));
}

// MARK: Deleting by voice

#[tokio::test]
async fn a_spoken_yes_deletes_unless_they_stop_it() {
    let world =
        World::start(|_, message| done(if message.starts_with("Delete Waffle please") { "(delete Waffle)" } else { "Okay." }))
            .await;
    let question = "Should I delete Waffle?";
    world.call().await;
    world.tell("Delete Waffle please").await;
    world.pretend.quiet(4).await;
    world.hears(question).await;
    world.see("listening", is_listening).await;
    // A yes on TV doesn't count, and "yeah" isn't clear enough.
    world.pretend.say_as("Yes, do it.", FAR, 4);
    world.pretend.quiet(5).await;
    world.tell("Yeah, maybe later.").await;
    world.see("the next answer", is_listening).await;
    assert_eq!(names(&world.now().await), EVERYONE);
    world.tell("Delete Waffle please").await;
    world.pretend.quiet(4).await;
    world.until("the question", || world.times_heard(question) == 2).await;
    world.see("listening", is_listening).await;
    // Cutting in on "Okay" still stops it.
    world.pretend.stay_at("Okay, deleting Waffle.");
    world.tell("Yes.").await;
    world.hears("Okay, deleting Waffle.").await;
    world.tell("No, wait, stop!").await;
    world.hears("Okay.").await;
    world.see("listening", is_listening).await;
    assert_eq!(names(&world.now().await), EVERYONE);
    assert!(world.last_sent().contains("Deleting Waffle wasn't carried out."));
    world.pretend.go_on();
    world.tell("Delete Waffle please").await;
    world.pretend.quiet(4).await;
    world.until("the question", || world.times_heard(question) == 3).await;
    world.see("listening", is_listening).await;
    world.tell("Yes.").await;
    world.see("the goodbye", |view| names(view) == ["GucciBot", "Zebra", "Pumpkin"]).await;
}

#[tokio::test]
async fn no_answer_to_the_question_is_a_no() {
    let mut world =
        World::new(|_, message| done(if message.starts_with("Delete Waffle please") { "(delete Waffle)" } else { "Okay." }))
            .await;
    world.second = Duration::from_millis(30);
    world.open();
    world.see("the start", View::can_submit).await;
    world.call().await;
    world.tell("Delete Waffle please").await;
    world.pretend.quiet(4).await;
    world.hears("Should I delete Waffle?").await;
    world.see("listening", is_listening).await;
    tokio::time::sleep(world.second * 40).await;
    world.tell("Yes.").await;
    world.hears("Okay.").await;
    assert_eq!(names(&world.now().await), EVERYONE);
    assert!(world.last_sent().contains("The user didn't answer."));
}

#[tokio::test]
async fn a_spoken_choice_answers_the_question_read_aloud() {
    let world = World::start(|_, message| {
        done(if message.starts_with("Ask me") { "(ask Which color? | Blue | Green)" } else { "Okay." })
    })
    .await;
    world.call().await;
    world.tell("Ask me").await;
    world.pretend.quiet(4).await;
    world.until("both options", || world.pretend.heard().join(" ").contains("Blue. 2, Green")).await;
    world.see("listening", is_listening).await;
    world.tell("The second one.").await;
    world.hears("Okay.").await;
    assert!(world.last_sent().contains("Which color?”: Green"));
    assert!(world.now().await.question.is_none());
}

/// GucciBot asks this in a call and has heard the answer, but hasn't replied yet.
pub(super) async fn answered_in_a_call(question: &'static str) -> World {
    let world = World::start(move |_, message| match message {
        _ if message.starts_with("[The user's answer]") => running(""),
        _ if message.starts_with("Ask me") => (format!("(ask {question} | Blue | Green)"), "completed"),
        _ => done("Okay."),
    })
    .await;
    world.call().await;
    world.tell("Ask me").await;
    world.pretend.quiet(4).await;
    world.until("both options", || world.pretend.heard().join(" ").contains("Blue. 2, Green")).await;
    world.see("listening", is_listening).await;
    world.tell("The second one.").await;
    world.until("the answer", || world.last_sent().starts_with("[The user's answer]")).await;
    world
}

pub(super) fn green(_: &str, message: &str) -> Reply {
    done(if message.starts_with("[The user's answer]") { "Green it is." } else { "Okay." })
}

/// All they heard so far is that it's running a command.
#[tokio::test]
async fn a_reply_to_their_answer_they_cut_off_before_it_started_comes_up_again() {
    let world = answered_in_a_call("Check my build?").await;
    world.hears("Running a command.").await;
    world.pretend.say("One more thing.");
    world.see("hearing them", |view| view.is_hearing_speech).await;
    world.answer(green);
    world.pretend.quiet(5).await;
    world.hears("Green it is.").await;
    world.see("listening", is_listening).await;
    assert_eq!((world.times_heard("Okay."), world.times_heard("Green it is.")), (1, 1));
}

#[tokio::test]
async fn a_reply_to_their_answer_they_talk_over_before_it_makes_a_sound_comes_up_again() {
    let world = answered_in_a_call("Which color?").await;
    world.pretend.wait_before("Green it is.");
    world.answer(green);
    world.see("the reply", |view| last(view) == "Green it is." && view.phase == Phase::Speaking).await;
    world.pretend.say("One more thing.");
    world.see("hearing them", |view| view.is_hearing_speech).await;
    world.pretend.go_on();
    world.pretend.quiet(5).await;
    world.hears("Green it is.").await;
    world.see("listening", is_listening).await;
    assert_eq!((world.times_heard("Okay."), world.times_heard("Green it is.")), (1, 1));
}

/// They didn't talk over it but went elsewhere, so the reply is in the chat for when they're back.
#[tokio::test]
async fn moving_the_call_to_another_bot_and_back_does_not_send_their_answer_again() {
    let world = answered_in_a_call("Which color?").await;
    world.act(Act::PutThrough { id: "w".into() });
    world.see("Waffle", |view| name(view) == "Waffle" && is_listening(view)).await;
    world.act(Act::PutThrough { id: "first".into() });
    world.see("GucciBot", |view| name(view) == "GucciBot" && view.phase != Phase::Opening).await;
    world.answer(green);
    world.see("the reply", |view| last(view) == "Green it is." && is_listening(view)).await;
    let is_answer = |message: &&String| message.starts_with("[The user's answer]");
    assert_eq!(world.sent_to("main").iter().filter(is_answer).count(), 1);
}

/// The repeated reply orders the same again, and Waffle hears of it once.
#[tokio::test]
async fn orders_in_a_reply_they_talk_over_are_not_carried_out_twice() {
    let world = answered_in_a_call("Which color?").await;
    world.pretend.say("One more thing.");
    world.see("hearing them", |view| view.is_hearing_speech).await;
    world.answer(|thread, message| {
        done(match message {
            _ if thread != "main" => "Sure.",
            _ if message.starts_with("[The user's answer]") => "Green it is.\n(send Waffle)\nPaint it green.",
            _ => "Okay.",
        })
    });
    world.pretend.quiet(5).await;
    world.hears("Green it is.").await;
    world.hears("Okay.").await;
    let waffle = || world.sent_to("new-1");
    world.until("the message for Waffle", || !waffle().is_empty()).await;
    world.until("Waffle's answer", || world.sent_to("main").iter().any(|m| m.starts_with("[Answer from another bot]"))).await;
    world.see("listening", is_listening).await;
    assert_eq!(waffle().len(), 1, "{:?}", waffle());
}

/// It couldn't put them through while they talked.
#[tokio::test]
async fn a_reply_that_comes_up_again_still_puts_them_through() {
    let world = answered_in_a_call("Which color?").await;
    world.pretend.say("One more thing.");
    world.see("hearing them", |view| view.is_hearing_speech).await;
    world.answer(|_, message| {
        done(if message.starts_with("[The user's answer]") { "Waffle knows.\n(switch Waffle)" } else { "Okay." })
    });
    world.pretend.quiet(5).await;
    world.hears("Waffle knows.").await;
    let view = world.see("Waffle", |view| name(view) == "Waffle").await;
    assert_eq!(view.problem, None);
}

/// Waffle's answer waits in line when the call ends, and GucciBot is busy with their words.
#[tokio::test]
async fn nothing_is_said_after_they_hang_up() {
    let world = World::start(|_, message| match message {
        _ if message.starts_with("[Answer from another bot]") => done("Waffle has eggs."),
        _ => running(""),
    })
    .await;
    world.call().await;
    world.tell("Think about it.").await;
    world.until("their words", || world.last_sent().starts_with("Think about it.")).await;
    world.bot().run(|bots| bots.change().answers.add(Answer::new("first", "Waffle", "Eggs.".into(), Heard::Answer)));
    world.act(Act::HangUp);
    world.see("the reply", |view| last(view) == "Waffle has eggs." && view.can_submit()).await;
    assert!(world.pretend.heard().is_empty(), "{:?}", world.pretend.heard());
}

// MARK: Rules by voice

#[tokio::test]
async fn a_spoken_yes_adds_the_rule_the_bot_proposed() {
    let world = World::start(|_, message| {
        done(if message.starts_with("Never push to main from now on") { "(rule add Never push to main)" } else { "Okay." })
    })
    .await;
    let question = "Add the rule “Never push to main”?";
    let rules = |view: &View| view.roster.current().rules.clone();
    world.call().await;
    world.tell("Never push to main from now on").await;
    world.pretend.quiet(4).await;
    world.hears(question).await;
    world.see("listening", is_listening).await;
    // A yes on TV doesn't count, and a yes to something else isn't one.
    world.pretend.say_as("Yes, add it.", FAR, 4);
    world.pretend.quiet(5).await;
    world.tell("Yes, remove it.").await;
    world.hears("Okay.").await;
    let view = world.see("listening", is_listening).await;
    assert!(rules(&view).is_empty() && view.proposed.is_none());
    assert!(world.last_sent().contains("Adding the rule “Never push to main” wasn't carried out."));
    world.tell("Never push to main from now on").await;
    world.pretend.quiet(4).await;
    world.until("the question", || world.times_heard(question) == 2).await;
    world.see("listening", is_listening).await;
    world.tell("Yes.").await;
    world.hears("Okay, adding that rule.").await;
    let view = world.see("the rule", |view| !rules(view).is_empty()).await;
    assert_eq!(rules(&view)[0].added_by, guccibot_core::rules::Author::Bot("GucciBot".into()));
}

// MARK: The rest

#[tokio::test]
async fn after_a_long_break_spoken_words_go_to_the_bot_itself() {
    // An answer of its own would already bring the bot back.
    let mut world = World::new(|_, _| running("")).await;
    world.second = Duration::from_millis(3);
    world.open();
    world.see("the threads", |view| !view.contacts.is_empty() && view.can_submit()).await;
    world.act(Act::TalkTo { thread: Some(ThreadRef { id: "dash".into(), environment: None }) });
    world.see("the thread", |view| view.contact.is_some()).await;
    world.ask("Are you there?").await;
    assert!(world.see("the words", |view| view.lines.len() == 1).await.contact.is_some());
    world.act(Act::Stop);
    world.ready().await;
    tokio::time::sleep(world.second * 15 * 61).await;
    world.submit("Typed words still go there");
    assert!(world.see("the words", |view| view.lines.len() == 2).await.contact.is_some());
    world.act(Act::Stop);
    world.ready().await;
    world.ask("Are you there?").await;
    assert_eq!(world.see("the words", |view| view.lines.len() == 3).await.contact, None);
}

#[tokio::test]
async fn typing_works_without_a_voice_or_a_microphone() {
    let mut world = World::new(|_, _| done("Okay.")).await;
    world.pretend.desk().no_voice = Some("I can't speak here.".into());
    world.pretend.desk().no_ears = Some("I can't hear here.".into());
    world.open();
    let view = world.see("the start", View::can_submit).await;
    assert_eq!(view.problem.as_deref(), Some("I can't speak here. I can't hear here. You can still type to me."));
    let loading = |what: &str| world.views().iter().any(|view| view.phase == Phase::Loading(what.into()));
    assert!(loading("Getting the voice ready…") || loading("Getting speech recognition… 42% of 488\u{a0}MB"));
    assert_eq!(last(&world.say("Hello").await), "Okay.");
    for act in [Act::Talk, Act::StartCall] {
        world.act(act);
        world.see("the reason", |view| view.problem.as_deref() == Some("I can't hear here.")).await;
        world.act(Act::DismissProblem);
        world.see("no problem", |view| view.problem.is_none()).await;
    }
    world.act(Act::StartDictation);
    world.see("the reason", |view| view.problem.as_deref() == Some("I can't hear here.")).await;
    for act in [Act::SendRecording, Act::FinishDictation, Act::CancelDictation, Act::HangUp, Act::ToggleMute, Act::Stop] {
        world.act(act);
    }
    assert_eq!(last(&world.say("Hello").await), "Okay.");

    world.pretend = Pretend::default();
    world.pretend.desk().denies_microphone = true;
    world.keys = Arc::default();
    world.open();
    let view = world.see("the start", View::can_submit).await;
    assert_eq!((view.has_microphone, view.can_dictate(), view.problem), (false, false, None));
    assert_eq!(world.keys.lock().unwrap().0, None);
    assert_eq!(last(&world.say("Hello").await), "Okay.");
}

#[tokio::test]
async fn the_hotkey_is_the_one_the_system_gives() {
    let mut world = World::new(|_, _| done("Okay.")).await;
    let keys = |world: &World| world.keys.lock().unwrap().0.clone();
    let label = |keys: &str| shortcut::joined(&shortcut::labels(keys).unwrap());
    let system = if cfg!(target_os = "macos") { "macOS" } else { "Windows" };
    world.keys.lock().unwrap().1 = shortcut::STANDARD.into();
    world.open();
    let problem = world.see("the start", View::can_submit).await.problem.unwrap();
    let standard = label(shortcut::STANDARD);
    let refusal =
        format!("{system} wouldn't give me {standard}. Close the app that uses it, or pick another hotkey in settings.");
    assert_eq!(problem, refusal);
    assert!(!world.now().await.has_hotkey && world.now().await.status() == "Ready to chat");
    // The other app let go of them, and the user picks the same keys again.
    world.keys.lock().unwrap().1.clear();
    world.act(Act::ChooseShortcut { keys: Some(shortcut::STANDARD.into()) });
    let view = world.see("the keys", |view| view.has_hotkey).await;
    assert_eq!((keys(&world).as_deref(), view.problem), (Some(shortcut::STANDARD), None));

    let choose = |keys: &str| world.act(Act::ChooseShortcut { keys: Some(keys.into()) });
    choose("Control+Alt+KeyK");
    let view = world.see("the new keys", |view| view.shortcut.last().is_some_and(|key| key == "K")).await;
    assert_eq!((keys(&world).as_deref(), view.problem), (Some("Control+Alt+KeyK"), None));
    world.act(Act::PauseHotkey);
    world.until("no keys", || keys(&world).is_none()).await;
    world.act(Act::ChooseShortcut { keys: None });
    world.until("the old keys", || keys(&world).is_some()).await;

    world.keys.lock().unwrap().1 = "Control+F5".into();
    world.act(Act::PauseHotkey);
    choose("Control+F5");
    let problem = world.see("the refusal", |view| view.problem.is_some()).await.problem.unwrap();
    let (new, old) = (label("Control+F5"), label("Control+Alt+KeyK"));
    assert_eq!(problem, format!("{system} wouldn't give me {new}, so I kept {old}."));
    assert_eq!(keys(&world).as_deref(), Some("Control+Alt+KeyK"));
    assert!(world.read("support/settings.json").contains("Control+Alt+KeyK"));
}

#[tokio::test]
async fn the_mouth_keeps_voices_and_replies_apart() {
    let pretend = Pretend::default();
    let mouth = Rc::new(Mouth::new(Arc::new(pretend.clone()), Arc::new(pretend.clone()), "Harper", None));
    pretend.stay_at("One.");
    mouth.say("One.");
    mouth.set_voice("Alfie");
    mouth.set_voice("Nobody");
    mouth.say("Two.");
    while pretend.desk().made.len() < 2 {
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    assert_eq!(pretend.desk().made, [("One.".into(), "Harper".into()), ("Two.".into(), "Alfie".into())]);
    assert_eq!((mouth.heard_of_reply(), mouth.recent_words(), mouth.is_talking()), ("One.".into(), "One. Two.".into(), true));
    assert!(tokio::time::timeout(Duration::from_millis(120), mouth.finish()).await.is_err());
    mouth.stop();
    mouth.finish().await;
    mouth.start_reply();
    assert_eq!((mouth.heard_of_reply(), mouth.is_talking()), (String::new(), false));
    pretend.go_on();
    mouth.say("Three.");
    mouth.finish().await;
    assert_eq!((mouth.heard_of_reply().as_str(), pretend.heard()), ("Three.", vec!["One.".into(), "Three.".into()]));
}

#[tokio::test]
async fn rounds_by_voice_need_a_yes_and_never_send_a_turn() {
    let world = World::start(|_, _| done("unexpected")).await;
    world.call().await;
    let before = world.sent_to("main");
    world.tell("Waffle, sweep every 2 hours.").await;
    world.hears("Add sweep for Waffle to report on bot activity every 2 hours while GucciBot is open?").await;
    let v = world.see("listening", is_listening).await;
    assert!(v.roster.get("w").unwrap().rounds.is_empty());
    world.tell("Yes.").await;
    let v = world.see("saved", |v| is_listening(v) && !v.roster.get("w").unwrap().rounds.is_empty()).await;
    assert_eq!(v.roster.get("w").unwrap().rounds[0].minutes, 120);
    assert_eq!(world.sent_to("main"), before);
}

#[tokio::test]
async fn declining_a_round_delete_keeps_the_paused_round() {
    let world = World::start(|_, _| done("unexpected")).await;
    world.act(Act::SaveRound {
        schedule: None,
        run_in: Default::default(),
        access: Default::default(),
        vault: None,
        id: "first".into(),
        round: None,
        name: "Watcher".into(),
        source: guccibot_core::rounds::Source::Watched,
        threads: Default::default(),
        consent: None,
        minutes: 60,
    });
    world.wait("saved", |v| !v.roster.current().rounds.is_empty()).await;
    world.call().await;
    let before = world.sent_to("main");
    world.tell("Pause the watcher.").await;
    world.hears("Should I pause the Watcher round for GucciBot?").await;
    world.see("listening", is_listening).await;
    world.tell("Yes.").await;
    world.see("paused", |v| is_listening(v) && v.roster.current().rounds[0].paused).await;
    world.tell("Delete the watcher.").await;
    world.hears("Should I delete the Watcher round for GucciBot?").await;
    world.see("listening", is_listening).await;
    world.tell("No.").await;
    let view = world.see("declined", |v| is_listening(v) && last(v) == "Okay, no changes.").await;
    assert!(view.roster.current().rounds[0].paused);
    assert_eq!(world.sent_to("main"), before);
}

#[tokio::test]
async fn voice_task_round_on_t3_code_explains_how_to_enable_it_without_sending_the_task() {
    let world = World::start(|_, _| done("unexpected")).await;
    world.call().await;
    world.tell("Missing, run the free disk space skill every hour.").await;
    world.see("unknown bot", |v| is_listening(v) && last(v).contains("find that bot")).await;
    world.tell("Waffle, run the free disk space skill every hour.").await;
    let view =
        world.see("runner choice", |v| is_listening(v) && last(v).contains("Claude Code, Codex or Gemini (Antigravity)")).await;
    assert!(view.roster.get("w").unwrap().rounds.is_empty());
    assert!(world.sent_to("main").is_empty());
}

#[cfg(feature = "direct")]
#[tokio::test(flavor = "multi_thread")]
async fn voice_task_round_reads_back_the_instruction_and_rejects_a_stale_yes() {
    use crate::view::Runner;
    use guccibot_core::rounds::Source;

    let world = direct::world().await;
    direct::run_with(&world, Runner::Claude).await;
    world.call().await;
    world.tell("Waffle, run the free-disk-space skill every hour.").await;
    let view = world.see("skill readback", |v| is_listening(v) && last(v).contains("every hour")).await;
    let question = last(&view);
    for part in [
        "Waffle",
        "Claude Code",
        "run the free-disk-space skill",
        "uses your plan",
        "change or delete files unattended",
        "approval",
        "waits up to an hour",
        "always asks before publishing",
    ] {
        assert!(question.contains(part), "{question}");
    }
    world.hears(question).await;
    assert!(view.roster.get("w").unwrap().rounds.is_empty());
    world.tell("Yes.").await;
    let view = world.see("saved", |v| is_listening(v) && !v.roster.get("w").unwrap().rounds.is_empty()).await;
    let round = &view.roster.get("w").unwrap().rounds[0];
    assert_eq!(round.source, Source::Task("run the free-disk-space skill".into()));
    assert_eq!(round.minutes, 60);
    assert!(view.roster.current().rounds.is_empty());

    world.tell("Waffle run the free-disk-space round now.").await;
    world.see("run readback", |v| is_listening(v) && last(v).contains("once now")).await;
    world.act(Act::SaveRound {
        schedule: None,
        run_in: Default::default(),
        access: Default::default(),
        vault: None,
        id: "w".into(),
        round: Some(round.id.clone()),
        name: round.name.clone(),
        source: Source::Task("Different instruction".into()),
        threads: Default::default(),
        consent: Some("Claude Code".into()),
        minutes: 120,
    });
    world.see("edited", |v| v.roster.get("w").unwrap().rounds[0].minutes == 120).await;
    world.tell("Yes.").await;
    let view = world.see("rejected", |v| is_listening(v) && last(v).contains("ask again")).await;
    assert!(view.roster.get("w").unwrap().rounds[0].last.is_none());
    assert!(!world.read("claude.said").contains("Different instruction"));
}

#[tokio::test]
async fn activity_is_spoken_once_and_stop_keeps_the_unfinished_reply_private_orders_excluded() {
    let world = World::start(|_, _| running("I found **three**\n(tell private)\nHIDDEN")).await;
    world.call().await;
    world.tell("Check my build.").await;
    world.hears("Running a command.").await;
    let live = world.see("partial reply", |view| last(view) == "I found **three**").await;
    assert_eq!(json!(live)["bots"][0]["step"], "Running a command");
    assert_eq!(json!(live)["lines"][1]["kind"]["name"].as_array().unwrap().len(), 1);
    assert!(!json!(live).to_string().contains("HIDDEN"));
    world.act(Act::Stop);
    let stopped = world.see("stopped", is_listening).await;
    assert_eq!(last(&stopped), "I found **three**");
    assert_eq!(json!(stopped)["lines"][1]["kind"]["name"][0]["status"], "stopped");
    assert_eq!(world.pretend.heard(), ["Running a command."]);
    world.until("interrupt", || !world.server.calls("t3_thread_interrupt").is_empty()).await;
    assert_eq!(world.server.calls("t3_thread_interrupt")[0].args(), json!({"threadId":"main","runId":"2"}));
    let saved = world.read("support/pages/first.json");
    assert!(saved.contains("I found **three**") && !saved.contains("HIDDEN"));
}

#[tokio::test]
async fn a_provider_question_needs_the_current_card_and_speaks_only_the_prompt_for_input() {
    let world = World::start(|_, _| running("")).await;
    world.call().await;
    world.threads.awaiting_choice.store(true, SeqCst);
    world.tell("Pick a theme.").await;
    world.hears("I need your answer in GucciBot.").await;
    let live = world.see("card", |v| v.provider_question.is_some()).await;
    assert!(!live.can_steer);
    assert_eq!(json!(live)["providerQuestion"]["text"], "Which theme?");
    assert_eq!(json!(live)["bots"][0]["activity"], "waiting");
    let pick = |request: &str| Act::ReplyToProvider {
        bot: "first".into(),
        request: request.into(),
        picked: Some(guccibot_core::question::Picked { options: vec![1], other: None }),
    };
    world.act(pick("stale"));
    world.act(pick("request"));
    world.act(pick("request"));
    world.until("answer", || !world.threads.awaiting_choice.load(SeqCst)).await;
    world.answer(|_, _| done("Done."));
    world.see("card closed", |v| v.provider_question.is_none() && last(v) == "Done.").await;
    let answers: Vec<_> = world
        .server
        .calls("t3_pending_request")
        .into_iter()
        .map(|call| call.args())
        .filter(|args| args["action"] == "respond")
        .collect();
    assert_eq!(answers, [json!({"action":"respond","requestId":"request","threadId":"main","answers":{"theme":"Light"}})]);
    assert_eq!(world.times_heard("I need your answer in GucciBot."), 1);
}
