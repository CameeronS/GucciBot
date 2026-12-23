//! What a bot hears while the user does something else: their answer to its question, and what other bots say.

use guccibot_core::question::Picked;

use super::{teams::kitchen, *};
use crate::view::Attention;

const ANSWER: &str = "[The user's answer]";
const FROM_WAFFLE: &str = "[Answer from another bot]";
const NEWS: &str = "[News from a thread]";

/// GucciBot asks which color, and hasn't started its reply to the answer yet.
fn thinking(_: &str, message: &str) -> Reply {
    match message {
        _ if message.starts_with(ANSWER) => running(""),
        _ if message.starts_with("Ask me") => done("(ask Which color? | Blue | Green)"),
        _ if message.starts_with(NEWS) => done("The login page is fixed."),
        _ => done("Okay."),
    }
}

/// Now it has, and wants to keep an eye on a thread.
fn replied(thread: &str, message: &str) -> Reply {
    if message.starts_with(ANSWER) { done("(watch login)\nBlue it is.") } else { thinking(thread, message) }
}

/// GucciBot has a question for the user and one for Waffle. These are its replies to the answers, and Waffle's.
fn asking_both(to_user: Reply, waffle: Reply) -> impl Fn(&str, &str) -> Reply + Send + 'static {
    move |thread, message| match message {
        _ if thread == "w" => waffle.clone(),
        _ if message.starts_with(ANSWER) => to_user.clone(),
        _ if message.starts_with(FROM_WAFFLE) => done("Waffle has eggs."),
        _ if message.starts_with("Ask Waffle") => done("(send Waffle)\nWhat's left?"),
        _ => thinking(thread, message),
    }
}

fn blue() -> Option<Picked> {
    Some(Picked { options: vec![0], other: None })
}

impl Device {
    /// The user picks Blue on GucciBot's card.
    async fn pick_blue(&self) {
        self.say("Ask me").await;
        self.wait("the card", |view| view.question.is_some() && view.can_submit()).await;
        self.bot().answer_question("first".into(), blue()).await.unwrap();
    }
}

impl World {
    fn answers(&self) -> usize {
        self.sent_to("main").iter().filter(|message| message.starts_with(ANSWER)).count()
    }

    /// There's a thread that GucciBot can watch.
    async fn with_login_thread() -> Self {
        let world = kitchen(&[], thinking).await;
        world.threads.start("login", "Fix the login page", None);
        world.login(json!({"status": "running", "latestRunId": "1"}));
        world
    }

    /// GucciBot has the user's answer.
    async fn guccibot_thinks_about_the_answer() -> Self {
        let world = Self::with_login_thread().await;
        world.pick_blue().await;
        world.until("the answer", || world.answers() == 1).await;
        world
    }

    /// It watches the thread, as it hears what became of it.
    async fn guccibot_watches_the_thread(&self) {
        self.until("the label", || self.threads.title("login") == "[GucciBot] Fix the login page").await;
        self.login(json!({"status": "completed"}));
        self.until("the news", || self.sent_to("main").iter().any(|message| message.starts_with(NEWS))).await;
    }
}

#[tokio::test]
async fn switching_away_and_back_before_the_reply_sends_an_answer_once_and_keeps_its_orders() {
    let world = World::guccibot_thinks_about_the_answer().await;
    world.go_to("z").await;
    world.act(switch("first"));
    // Opening its chat would send the answer again.
    world.wait("GucciBot's chat", |view| name(view) == "GucciBot" && view.phase != Phase::Opening).await;
    world.answer(replied);
    let view = world.wait("the reply", |view| view.can_submit() && texts(view).contains(&"Blue it is.")).await;
    assert_eq!(texts(&view).iter().filter(|text| **text == "Blue it is.").count(), 1);
    world.guccibot_watches_the_thread().await;
    world.wait("the end", |view| view.can_submit() && last(view) == "The login page is fixed.").await;
    assert_eq!(world.answers(), 1);
}

#[tokio::test]
async fn the_orders_in_a_reply_are_carried_out_while_its_chat_is_closed() {
    let world = World::guccibot_thinks_about_the_answer().await;
    world.act(Act::Look { on: true });
    world.go_to("z").await;
    world.answer(replied);
    world.guccibot_watches_the_thread().await;
    let view = world.wait("the mark", |view| view.attention.get("first") == Some(&Attention::Finished)).await;
    assert_eq!((name(&view), view.problem.as_deref()), ("Zebra", None));
    let view = world.go_to("first").await;
    assert_eq!(texts(&view).iter().filter(|text| **text == "Blue it is.").count(), 1);
    assert_eq!(world.answers(), 1);
}

#[tokio::test]
async fn stop_before_the_reply_does_not_send_an_answer_again() {
    let world = World::guccibot_thinks_about_the_answer().await;
    world.act(Act::Stop);
    world.wait("quiet", View::can_submit).await;
    world.answer(replied);
    world.wait("the reply", |view| view.can_submit() && last(view) == "Blue it is.").await;
    world.guccibot_watches_the_thread().await;
    world.wait("the end", |view| view.can_submit() && last(view) == "The login page is fixed.").await;
    assert_eq!(world.answers(), 1);
}

#[tokio::test]
async fn what_another_bot_answered_is_not_sent_again_either() {
    let world = kitchen(&[], |thread, message| match message {
        _ if thread == "w" => done("Eggs."),
        _ if message.starts_with(FROM_WAFFLE) => running(""),
        _ if message.starts_with("Ask Waffle") => done("(send Waffle)\nWhat's left?"),
        _ => done("Okay."),
    })
    .await;
    let answers = || world.sent_to("main").iter().filter(|message| message.starts_with(FROM_WAFFLE)).count();
    world.submit("Ask Waffle");
    world.until("the answer", || answers() == 1).await;
    world.go_to("z").await;
    world.act(switch("first"));
    world.wait("GucciBot's chat", |view| name(view) == "GucciBot" && view.phase != Phase::Opening).await;
    world.answer(|_, message| {
        done(if message.contains("Waffle answered your message") { "(send Pumpkin)\nWaffle has eggs." } else { "Okay." })
    });
    world.until("the message for Pumpkin", || !world.sent_to("p").is_empty()).await;
    world.until("Pumpkin's answer", || answers() == 2).await;
    world.wait("the end", View::can_submit).await;
    let from_waffle = |message: &&String| message.contains("Waffle answered your message");
    assert_eq!(world.sent_to("main").iter().filter(from_waffle).count(), 1);
}

/// It never got there, so nobody has dealt with it yet.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_that_did_not_arrive_while_its_chat_was_closed_is_sent_when_it_opens() {
    let world = kitchen(&[], replied).await;
    world.say("Ask me").await;
    world.threads.is_slow.store(true, SeqCst);
    world.bot().answer_question("first".into(), blue()).await.unwrap();
    world.wait("thinking", |view| view.phase == Phase::Thinking).await;
    world.act(switch("z"));
    world.wait("Zebra", |view| name(view) == "Zebra").await;
    world.threads.is_failing.store(true, SeqCst);
    world.threads.is_slow.store(false, SeqCst);
    world.wait("Zebra's chat", View::can_submit).await;
    // Time enough for it to fail.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(world.answers(), 0);
    world.threads.is_failing.store(false, SeqCst);
    world.act(switch("first"));
    world.wait("the reply", |view| name(view) == "GucciBot" && last(view) == "Blue it is." && view.can_submit()).await;
    assert_eq!(world.answers(), 1);
}

#[tokio::test]
async fn an_answer_is_not_lost_when_they_leave_right_after_it() {
    let world = kitchen(&[], replied).await;
    world.say("Ask me").await;
    world.wait("the card", |view| view.question.is_some() && view.can_submit()).await;
    let answered = world.bot().answer_question("first".into(), blue());
    world.act(switch("z"));
    answered.await.unwrap();
    world.wait("Zebra", |view| name(view) == "Zebra" && view.can_submit()).await;
    world.act(switch("first"));
    world.wait("the reply", |view| name(view) == "GucciBot" && last(view) == "Blue it is." && view.can_submit()).await;
    assert_eq!(world.answers(), 1);
}

#[tokio::test]
async fn the_next_answer_waits_until_the_chat_shows_the_reply_to_the_one_before() {
    let world = kitchen(&[], asking_both(running(""), running(""))).await;
    world.say("Ask Waffle").await;
    world.until("Waffle's turn", || !world.sent_to("w").is_empty()).await;
    world.pick_blue().await;
    world.until("the answer", || world.answers() == 1).await;
    world.act(Act::Stop);
    world.answer(asking_both(running(""), done("Eggs.")));
    // Its chat stays free meanwhile.
    world.wait("quiet", View::can_submit).await;
    world.answer(asking_both(done("Blue it is."), done("Eggs.")));
    let view = world.wait("both replies", |view| view.can_submit() && last(view) == "Waffle has eggs.").await;
    assert!(texts(&view).contains(&"Blue it is."), "{:?}", texts(&view));
    let from_waffle = world.sent_to("main").iter().filter(|message| message.starts_with(FROM_WAFFLE)).count();
    assert_eq!((world.answers(), from_waffle), (1, 1));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_that_fails_does_not_take_the_next_one_with_it() {
    let world = kitchen(&[], asking_both(done("Blue it is."), running(""))).await;
    world.say("Ask Waffle").await;
    world.until("Waffle's turn", || !world.sent_to("w").is_empty()).await;
    world.say("Ask me").await;
    world.threads.is_slow.store(true, SeqCst);
    world.bot().answer_question("first".into(), blue()).await.unwrap();
    world.wait("thinking", |view| view.phase == Phase::Thinking).await;
    world.answer(asking_both(done("Blue it is."), done("Eggs.")));
    // Time enough for Waffle's answer to get in line.
    tokio::time::sleep(Duration::from_millis(700)).await;
    *world.threads.fails_once.lock().unwrap() = ANSWER;
    world.threads.is_slow.store(false, SeqCst);
    world.wait("the next reply", |view| view.can_submit() && last(view) == "Waffle has eggs.").await;
    assert_eq!(world.answers(), 0);
}

/// Zebra has an open question for the user, and works on something for GucciBot in the background.
#[tokio::test]
async fn an_answer_does_not_wait_for_what_its_bot_does_for_another_one() {
    let world = kitchen(&[], |thread, message| match message {
        _ if message.starts_with("Ask me") => done("(ask Which color? | Blue | Green)"),
        _ if message.starts_with(ANSWER) => done("Blue it is."),
        _ if message.starts_with("Ask Zebra") => done("(send Zebra)\nWhat's left?"),
        _ if thread == "z" => ("I'm counting.".into(), "waiting"),
        _ => done("Okay."),
    })
    .await;
    world.go_to("z").await;
    world.say("Ask me").await;
    world.wait("the card", |view| view.question.is_some()).await;
    world.go_to("first").await;
    world.say("Ask Zebra").await;
    world.until("Zebra's work", || world.sent_to("z").len() == 2).await;
    world.go_to("z").await;
    world.bot().answer_question("z".into(), blue()).await.unwrap();
    world.wait("the reply", |view| view.can_submit() && last(view) == "Blue it is.").await;
    assert_eq!(world.sent_to("z").iter().filter(|message| message.starts_with(ANSWER)).count(), 1);
}

#[tokio::test]
async fn an_answer_in_a_new_conversation_does_not_wait_for_one_in_the_old() {
    let world = World::guccibot_thinks_about_the_answer().await;
    world.act(Act::Stop);
    world.wait("quiet", View::can_submit).await;
    world.act(Act::NewConversation);
    world.wait("a clean start", |view| view.can_submit() && view.lines.is_empty()).await;
    world.say("Ask me").await;
    world.wait("the card", |view| view.question.is_some()).await;
    world.bot().answer_question("first".into(), blue()).await.unwrap();
    let is_new = |(thread, message): &(String, String)| thread != "main" && message.starts_with(ANSWER);
    world.until("the next answer", || world.threads.sent.lock().unwrap().iter().any(is_new)).await;
    assert_eq!(world.answers(), 1);
}

// MARK: Two devices

impl World {
    /// GucciBot's chat is open here and on a phone, and it has the answer from the phone.
    async fn guccibot_thinks_about_an_answer_from_the_phone() -> (Self, Device) {
        let world = Self::with_login_thread().await;
        let phone = world.phone_at("first").await;
        phone.pick_blue().await;
        world.until("the answer", || world.answers() == 1).await;
        world.wait("thinking", |view| view.phase == Phase::Thinking).await;
        (world, phone)
    }

    /// GucciBot heard the answer once and did once what it said. Both devices show its reply once.
    async fn both_show_one_reply(&self, phone: &Device) {
        self.guccibot_watches_the_thread().await;
        for device in [&self.desk, phone] {
            let view = device.wait("the end", |view| view.can_submit() && last(view) == "The login page is fixed.").await;
            assert_eq!(texts(&view).iter().filter(|text| **text == "Blue it is.").count(), 1, "{:?}", texts(&view));
        }
        let news = self.sent_to("main").iter().filter(|message| message.starts_with(NEWS)).count();
        assert_eq!((self.answers(), news), (1, 1));
    }
}

#[tokio::test]
async fn an_answer_goes_on_for_the_other_device_when_the_one_that_gave_it_leaves() {
    for disconnects in [false, true] {
        let (world, mut phone) = World::guccibot_thinks_about_an_answer_from_the_phone().await;
        if disconnects {
            phone.bot = None;
        } else {
            phone.go_to("z").await;
        }
        assert_eq!(world.now().await.phase, Phase::Thinking);
        world.answer(replied);
        world.wait("the reply", |view| texts(view).contains(&"Blue it is.")).await;
        if disconnects {
            world.sits_again(&mut phone, "phone");
        } else {
            phone.act(switch("first"));
        }
        world.both_show_one_reply(&phone).await;
    }
}

#[tokio::test]
async fn stop_on_one_device_does_not_lose_an_answer_from_the_other() {
    let (world, phone) = World::guccibot_thinks_about_an_answer_from_the_phone().await;
    world.act(Act::Stop);
    for device in [&world.desk, &phone] {
        device.wait("quiet", View::can_submit).await;
    }
    world.answer(replied);
    world.both_show_one_reply(&phone).await;
}

/// Whether the one that gave the answer is still there or not.
#[tokio::test]
async fn a_device_that_opens_the_chat_before_the_reply_does_not_send_the_answer_again() {
    for leaves in [false, true] {
        let world = World::guccibot_thinks_about_the_answer().await;
        let phone = world.phone_at("z").await;
        if leaves {
            world.go_to("w").await;
        }
        phone.act(switch("first"));
        phone.wait("GucciBot's chat", |view| name(view) == "GucciBot" && view.phase != Phase::Opening).await;
        world.answer(replied);
        phone.wait("the reply", |view| texts(view).contains(&"Blue it is.")).await;
        if leaves {
            world.act(switch("first"));
        }
        world.both_show_one_reply(&phone).await;
    }
}

#[tokio::test]
async fn only_the_device_that_gave_an_answer_aloud_hears_the_reply() {
    let world = voice::answered_in_a_call("Which color?").await;
    let phone = world.other("phone");
    phone.see("the chat", |view| view.phase == Phase::Thinking).await;
    phone.act(Act::StartCall);
    phone.see("the call", |view| view.is_hands_free).await;
    world.answer(voice::green);
    world.hears("Green it is.").await;
    for device in [&world.desk, &phone] {
        let view = device.see("listening", |view| view.phase == Phase::Listening).await;
        assert_eq!(texts(&view).iter().filter(|text| **text == "Green it is.").count(), 1, "{:?}", texts(&view));
    }
    assert_eq!((world.answers(), world.times_heard("Green it is."), phone.pretend.heard()), (1, 1, vec![]));
}

/// The phone has seen the chat, but that's not where they talk.
#[tokio::test]
async fn a_reply_they_talk_over_comes_up_again_whatever_the_other_device_does() {
    for leaves in [false, true] {
        let world = voice::answered_in_a_call("Which color?").await;
        let phone = world.other("phone");
        phone.see("the chat", |view| view.phase == Phase::Thinking).await;
        if leaves {
            phone.act(switch("z"));
            phone.see("Zebra", |view| name(view) == "Zebra").await;
        }
        world.pretend.say("One more thing.");
        world.see("hearing them", |view| view.is_hearing_speech).await;
        world.answer(voice::green);
        // Time enough to bring it up while they still talk.
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert_eq!((world.answers(), world.pretend.heard().contains(&"Green it is.".into())), (1, false));
        world.pretend.quiet(5).await;
        world.hears("Green it is.").await;
        world.see("listening", |view| view.phase == Phase::Listening && !view.is_hearing_speech).await;
        assert_eq!((world.times_heard("Okay."), world.times_heard("Green it is.")), (1, 1));
    }
}
