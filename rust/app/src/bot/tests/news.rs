//! Whose chat a thread's news ends up in. `kitchen` gives every bot a thread with its own id, and T3Bot's is "main".

use t3bot_core::brain::Kind;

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

impl World {
    async fn go_to(&self, id: &str) -> View {
        self.act(switch(id));
        let is_there = |view: &View| view.roster.current().id == id && view.can_submit();
        self.wait(&format!("{id}'s chat"), is_there).await
    }

    fn login(&self, what: Value) {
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
    world.until("the save", || world.read("support/settings.json").contains("The login page works.")).await;
    let before = world.news_for("w").len();
    world.answer(script);
    world.open();
    world.until("the news", || world.news_for("w").len() == before + 1).await;
    let view = world.go_to("w").await;
    assert_eq!(last(&view), "The login page is fixed.");
    world.until("nothing left", || !world.read("support/settings.json").contains("The login page works.")).await;
}

/// Another computer's T3Bot started it, so all this one has to go by is the name on the thread.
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
    world.wait("no Waffle", |view| names(view) == ["T3Bot", "Zebra", "Pumpkin"]).await;
    // Another bot with that name has nothing to do with it.
    world.act(Act::Rename { id: "p".into(), name: "Waffle".into() });
    world.wait("a new Waffle", |view| names(view) == ["T3Bot", "Zebra", "Waffle"]).await;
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
