//! Whose chat a thread's news ends up in. `kitchen` gives every bot a thread with its own id, and GucciBot's is "main".

use guccibot_core::brain::Kind;

use super::{teams::kitchen, *};
use crate::view::Attention;

const NEWS: &str = "[News from a thread]";

/// Waffle starts a thread with "Fix", and any bot passes "Yes" on to it.
fn script(thread: &str, message: &str) -> Reply {
    done(match message {
        _ if thread == "login" => "The login page works.",
        _ if message.starts_with(NEWS) => "The login page is fixed.",
        _ if message.starts_with("Fix") => "(watch login)\nOn it.",
        _ if message.starts_with("Yes") => "(tell login)\nGo ahead.",
        _ => "Okay.",
    })
}

impl Device {
    pub(super) async fn go_to(&self, id: &str) -> View {
        self.act(switch(id));
        let is_there = |view: &View| view.roster.current().id == id && view.can_submit();
        self.wait(&format!("{id}'s chat"), is_there).await
    }
}

impl World {
    pub(super) fn login(&self, what: Value) {
        let mut started = self.threads.started.lock().unwrap();
        let thread = started.iter_mut().find(|it| it["threadId"] == "login").unwrap();
        thread.as_object_mut().unwrap().extend(what.as_object().unwrap().clone());
    }

    /// Waffle has started the login thread, which is still at it, and the user is with Zebra now.
    async fn waffle_works_while_they_talk_to_zebra() -> Self {
        let world = kitchen(&[], script).await;
        world.act(Act::Look { on: true });
        world.threads.start("login", "Fix the login page", None);
        world.login(json!({"status": "running", "latestRunId": "1"}));
        world.go_to("w").await;
        world.say("Fix the login page").await;
        world.until("the label", || world.threads.title("login") == "[Waffle] Fix the login page").await;
        world.go_to("z").await;
        world
    }

    /// The news that was saved because its bot hasn't been told yet.
    fn kept(&self) -> Vec<Value> {
        let settings: Value = serde_json::from_str(&self.read("support/settings.json")).unwrap();
        settings["news"].as_array().cloned().unwrap_or_default()
    }

    fn news_for(&self, thread: &str) -> Vec<String> {
        self.sent_to(thread).into_iter().filter(|message| message.starts_with(NEWS)).collect()
    }

    /// The news is in this bot's chat once, and in no other.
    async fn only(&self, id: &str) -> View {
        let thread = if id == "first" { "main" } else { id };
        self.until("the news", || !self.news_for(thread).is_empty()).await;
        let is_news = |view: &View| view.lines.iter().filter(|line| matches!(line.kind, Kind::News(_))).count();
        for other in ["first", "w", "z", "p"].into_iter().filter(|other| *other != id) {
            if self.bot().view().roster.get(other).is_some() {
                assert_eq!(is_news(&self.go_to(other).await), 0, "{other} has nothing to do with it");
            }
        }
        self.go_to(id).await;
        let view = self.wait("the news in its chat", |view| is_news(view) == 1 && view.can_submit()).await;
        assert_eq!(self.news_for(thread).len(), 1);
        view
    }
}

#[tokio::test]
async fn news_goes_to_the_bot_that_started_the_thread_and_not_the_one_that_is_open() {
    let world = World::waffle_works_while_they_talk_to_zebra().await;
    world.login(json!({"status": "completed"}));
    let view = world.wait("the mark", |view| !view.attention.is_empty() || !view.lines.is_empty()).await;
    assert_eq!((name(&view), texts(&view)), ("Zebra", vec![]));
    assert_eq!((view.attention.get("w"), view.attention.len()), (Some(&Attention::Finished), 1));
    let view = world.only("w").await;
    assert_eq!(last(&view), "The login page is fixed.");
    assert!(view.attention.is_empty());
}

#[tokio::test]
async fn a_question_goes_there_too_and_whoever_passes_the_answer_on_does_not_take_the_thread_over() {
    let world = World::waffle_works_while_they_talk_to_zebra().await;
    world.login(json!({"pendingRequestCount": 1}));
    let view = world.wait("the mark", |view| !view.attention.is_empty() || !view.lines.is_empty()).await;
    assert_eq!((name(&view), texts(&view), view.attention.get("w")), ("Zebra", vec![], Some(&Attention::Question)));
    assert_eq!((world.news_for("w").len(), world.news_for("z").len()), (1, 0));

    // They answer from Zebra's chat.
    world.say("Yes, go ahead").await;
    assert_eq!(world.sent_to("login"), ["Go ahead."]);
    world.login(json!({"status": "completed", "pendingRequestCount": 0, "latestRunId": "2"}));
    world.until("the result", || world.news_for("w").len() == 2).await;
    assert_eq!(world.news_for("z").len(), 0);
}

#[tokio::test]
async fn it_still_gets_there_after_a_restart() {
    let mut world = World::waffle_works_while_they_talk_to_zebra().await;
    world.until("the save", || world.read("support/settings.json").contains("\"watches\"")).await;
    world.open();
    world.wait("the start", View::can_submit).await;
    world.login(json!({"status": "completed"}));
    world.only("w").await;
}

#[tokio::test]
async fn news_the_app_could_not_pass_on_before_it_quit_is_not_lost() {
    let mut world = World::waffle_works_while_they_talk_to_zebra().await;
    world.answer(
        |thread, message| {
            if thread == "w" && message.starts_with(NEWS) { (String::new(), "failed") } else { script(thread, message) }
        },
    );
    world.login(json!({"status": "completed"}));
    world.wait("the mark", |view| view.attention.contains_key("w")).await;
    assert_eq!(world.kept().len(), 1);
    let before = world.news_for("w").len();
    world.answer(script);
    world.open();
    world.until("the news", || world.news_for("w").len() == before + 1).await;
    world.go_to("w").await;
    // Its chat can open before the reply is in it.
    world.wait("the reply", |view| last(view) == "The login page is fixed.").await;
    world.until("the end", || world.kept().is_empty()).await;
}

#[tokio::test]
async fn a_bot_that_could_not_be_told_hears_it_once_the_user_opens_its_chat() {
    let world = World::waffle_works_while_they_talk_to_zebra().await;
    world.answer(
        |thread, message| {
            if thread == "w" && message.starts_with(NEWS) { (String::new(), "failed") } else { script(thread, message) }
        },
    );
    world.login(json!({"status": "completed"}));
    let view = world.wait("the mark", |view| view.attention.contains_key("w")).await;
    assert_eq!((name(&view), view.problem.as_deref(), world.news_for("w").len()), ("Zebra", None, 1));
    world.answer(script);
    world.act(switch("w"));
    world.wait("the news", |view| name(view) == "Waffle" && last(view) == "The login page is fixed.").await;
    // It's saved a moment after it shows.
    world.until("the end", || world.kept().is_empty()).await;
}

#[tokio::test]
async fn a_bot_that_fails_while_its_chat_is_open_still_hears_the_next_news() {
    let world = World::waffle_works_while_they_talk_to_zebra().await;
    world.go_to("w").await;
    world.answer(
        |thread, message| {
            if thread == "w" && message.starts_with(NEWS) { (String::new(), "failed") } else { script(thread, message) }
        },
    );
    world.login(json!({"pendingRequestCount": 1}));
    world.wait("the problem", |view| view.problem.is_some() && view.can_submit()).await;
    world.answer(script);
    world.login(json!({"status": "completed", "pendingRequestCount": 0, "latestRunId": "2"}));
    world.wait("the news", |view| last(view) == "The login page is fixed.").await;
}

#[tokio::test]
async fn moving_on_while_a_bot_tells_its_news_does_not_bring_it_up_again() {
    let world = World::waffle_works_while_they_talk_to_zebra().await;
    world.go_to("w").await;
    world.answer(|thread, message| if message.starts_with(NEWS) { running("") } else { script(thread, message) });
    world.login(json!({"status": "completed"}));
    world.until("the news", || !world.news_for("w").is_empty()).await;
    world.go_to("z").await;
    world.answer(script);
    world.wait("the mark", |view| view.attention.get("w") == Some(&Attention::Finished)).await;
    assert!(world.kept().is_empty());
    world.only("w").await;
}

#[tokio::test]
async fn a_bot_deleted_while_it_is_told_does_not_come_back() {
    let world = World::waffle_works_while_they_talk_to_zebra().await;
    world.answer(|thread, message| if thread == "w" { running("") } else { script(thread, message) });
    world.login(json!({"status": "completed"}));
    world.until("the news", || !world.news_for("w").is_empty()).await;
    let threads = world.read("t3.log").matches("thread start").count();
    world.act(Act::Delete { id: "w".into() });
    world.wait("no Waffle", |view| names(view) == ["GucciBot", "Zebra", "Pumpkin"]).await;
    world.answer(script);
    world.until("the news", || !world.news_for("main").is_empty()).await;
    world.until("the end", || world.kept().is_empty()).await;
    assert_eq!(world.read("t3.log").matches("thread start").count(), threads);
}

#[tokio::test]
async fn in_a_call_with_another_bot_they_hear_who_has_news_and_stay_on_the_line() {
    let world = World::waffle_works_while_they_talk_to_zebra().await;
    world.act(Act::StartCall);
    world.wait("the call", |view| view.phase == Phase::Listening).await;
    world.login(json!({"pendingRequestCount": 1}));
    world.until("the words", || !world.pretend.heard().is_empty()).await;
    assert_eq!(world.pretend.heard(), ["Waffle has a question about Fix the login page."]);
    let view = world.wait("listening", |view| view.phase == Phase::Listening).await;
    assert_eq!((name(&view), texts(&view), view.is_hands_free), ("Zebra", vec![], true));

    // They don't want to hear of threads.
    world.act(Act::SpeakUp { on: false });
    world.login(json!({"status": "completed", "pendingRequestCount": 0, "latestRunId": "2"}));
    world.until("the result", || world.kept().is_empty() && world.news_for("w").len() == 2).await;
    world.act(Act::HangUp);
    world.wait("the end", |view| view.phase == Phase::Ready).await;
    assert_eq!(world.pretend.heard().len(), 1);
}

/// Another computer's GucciBot started it, so all this one has to go by is the name on the thread.
#[tokio::test]
async fn a_thread_on_another_machine_belongs_to_the_bot_on_its_label() {
    let world = kitchen(&[], |thread, message| match message {
        _ if message.starts_with("Yes") => done("(tell login on mac)\nGo ahead."),
        _ => script(thread, message),
    })
    .await;
    world.threads.start("login", "[Waffle] Fix the login page", Some("mac"));
    world.go_to("z").await;
    world.say("Yes, go ahead").await;
    world.only("w").await;
}

#[tokio::test]
async fn without_its_bot_the_news_goes_to_the_first_one() {
    let world = World::waffle_works_while_they_talk_to_zebra().await;
    world.act(Act::Delete { id: "w".into() });
    world.wait("no Waffle", |view| names(view) == ["GucciBot", "Zebra", "Pumpkin"]).await;
    // Another bot with that name has nothing to do with it.
    world.act(Act::Rename { id: "p".into(), name: "Waffle".into() });
    world.wait("a new Waffle", |view| names(view) == ["GucciBot", "Zebra", "Waffle"]).await;
    world.login(json!({"status": "completed"}));
    world.only("first").await;
}

#[tokio::test]
async fn several_bots_hear_of_their_own_threads_at_once() {
    let world = kitchen(&[], |thread, message| match message {
        _ if message.starts_with("Fix the menu") => done("(watch menu)\nOn it."),
        _ if message.starts_with(NEWS) && thread == "p" => done("The menu is fixed."),
        _ => script(thread, message),
    })
    .await;
    world.act(Act::Look { on: true });
    for (bot, thread, title) in [("w", "login", "Fix the login page"), ("p", "menu", "Fix the menu")] {
        world.threads.start(thread, title, None);
        world.threads.started.lock().unwrap().last_mut().unwrap()["status"] = "running".into();
        world.go_to(bot).await;
        world.say(title).await;
    }
    world.go_to("z").await;
    world.threads.started.lock().unwrap().iter_mut().for_each(|it| it["status"] = "completed".into());
    world.wait("both marks", |view| view.attention.len() == 2).await;
    assert_eq!(last(&world.go_to("w").await), "The login page is fixed.");
    assert_eq!(last(&world.go_to("p").await), "The menu is fixed.");
    assert_eq!((world.news_for("w").len(), world.news_for("p").len(), world.news_for("z").len()), (1, 1, 0));
}

// MARK: Orders in the reply to news

/// GucciBot asks Dashboard for something and answers its news with `news`.
async fn guccibot_answers_news_with(news: &'static str) -> World {
    let world = kitchen(&[], move |thread, message| {
        done(match message {
            _ if thread == "dash" => "The dark theme is in.",
            _ if message.starts_with(NEWS) => news,
            _ if message.starts_with("Ask Dashboard") => "(tell dash)\nAdd a dark theme.",
            _ => "Okay.",
        })
    })
    .await;
    world.wait("the threads", |view| view.contacts.iter().any(|contact| contact.name == "Dashboard")).await;
    world.say("Ask Dashboard for a dark theme").await;
    world
}

fn from(sender: &str, words: &str) -> impl Fn(&String) -> bool {
    let start = format!("[Message from another bot]\n{sender}: {words}");
    move |message| message.starts_with(&start)
}

/// It ran tools first, so its reply came in parts, and the order is in the last one.
#[tokio::test]
async fn the_bot_whose_chat_is_open_carries_out_what_it_orders_in_reply_to_news() {
    let world = guccibot_answers_news_with("I merged it.\u{1e}(send Waffle)\nDashboard has its dark theme, so check it.").await;
    let is_sent = from("GucciBot", "Dashboard has its dark theme, so check it.");
    world.until("the message for Waffle", || world.sent_to("w").iter().any(&is_sent)).await;
    let view = world.wait("the sent line", |view| view.lines.iter().any(|line| line.kind == Kind::Sent("Waffle".into()))).await;
    assert_eq!(view.problem, None);
}

#[tokio::test]
async fn a_bot_told_its_news_in_the_background_carries_out_what_it_orders_too() {
    let world = World::waffle_works_while_they_talk_to_zebra().await;
    world.answer(|thread, message| match message {
        _ if thread == "w" && message.starts_with(NEWS) => done("(send Pumpkin)\nThe login page is fixed."),
        _ => script(thread, message),
    });
    world.login(json!({"status": "completed"}));
    let is_sent = from("Waffle", "The login page is fixed.");
    world.until("the message for Pumpkin", || world.sent_to("p").iter().any(&is_sent)).await;
    assert_eq!(name(&world.view()), "Zebra");
}

/// It can't put the user through from a chat they aren't in, and there's no bot called Nobody. Both the user and the bot
/// hear of it.
#[tokio::test]
async fn what_a_bot_orders_in_reply_to_news_and_cannot_be_done_is_reported() {
    let world = World::waffle_works_while_they_talk_to_zebra().await;
    world.answer(|thread, message| match message {
        _ if thread == "w" && message.starts_with(NEWS) => done("(switch Pumpkin)\n(send Nobody)\nThe login page is fixed."),
        _ => script(thread, message),
    });
    world.login(json!({"status": "completed"}));
    let view = world.wait("the problem", |view| view.problem.is_some()).await;
    assert_eq!((name(&view), view.problem.as_deref()), ("Zebra", Some("Waffle: There's no other bot called Nobody.")));
    let view = world.go_to("w").await;
    assert_eq!(name(&view), "Waffle");
    let told = |message: &String| message.starts_with("[Order not carried out]\n(send Nobody) wasn't carried out.");
    world.until("Waffle hears of it", || world.sent_to("w").iter().any(told)).await;
    world.wait("the retry", View::can_submit).await;
    world.say("Where were we?").await;
    let said = world.sent_to("w").pop().unwrap_or_default();
    assert!(said.starts_with("Where were we?") && said.contains("(switch Pumpkin) wasn't carried out."), "{said}");
}

/// The user moves on while the bot is still writing its reply to the news.
#[tokio::test(flavor = "multi_thread")]
async fn what_a_bot_orders_in_reply_to_news_still_happens_when_the_user_moves_on_meanwhile() {
    let world = kitchen(&[], |thread, message| {
        done(match message {
            _ if thread == "dash" => "The dark theme is in.",
            _ if message.starts_with(NEWS) => {
                "(send Waffle)
Dashboard has its dark theme, so check it."
            }
            _ if message.starts_with("Ask Dashboard") => {
                "(tell dash)
Add a dark theme."
            }
            _ => "Okay.",
        })
    })
    .await;
    world.wait("the threads", |view| view.contacts.iter().any(|contact| contact.name == "Dashboard")).await;
    world.say("Ask Dashboard for a dark theme").await;
    world.threads.held.lock().unwrap().push("main".into());
    world.until("the news", || !world.news_for("main").is_empty()).await;
    world.go_to("z").await;
    world.threads.held.lock().unwrap().clear();
    let is_sent = from("GucciBot", "Dashboard has its dark theme, so check it.");
    world.until("the message for Waffle", || world.sent_to("w").iter().any(&is_sent)).await;
    assert_eq!(name(&world.view()), "Zebra");
}
