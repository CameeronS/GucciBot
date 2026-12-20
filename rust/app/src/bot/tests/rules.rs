//! A bot's rules, changed in its window or by the user's yes to what the bot proposed.

use guccibot_core::rules::{Author, Kind, Rule};

use super::*;

fn rules_of<'a>(view: &'a View, id: &str) -> &'a [Rule] {
    view.roster.get(id).map_or(&[], |bot| &bot.rules)
}

fn texts_of(view: &View, id: &str) -> Vec<String> {
    rules_of(view, id).iter().map(|rule| rule.text.clone()).collect()
}

fn proposing(_: &str, message: &str) -> Reply {
    done(match message {
        _ if message.starts_with("From now on") => "(rule add Never push to main)",
        _ if message.starts_with("[Order not carried out]") => "Alright.",
        _ => "Okay.",
    })
}

#[tokio::test]
async fn only_the_users_yes_adds_what_the_bot_proposed() {
    let world = World::start(proposing).await;
    let view = world.say("From now on, never push to main").await;
    assert_eq!(last(&view), "Add the rule “Never push to main”?");
    let proposed = view.proposed.clone().expect("a question in the window");
    assert_eq!((proposed.bot.as_str(), proposed.question.as_str()), ("first", "Add the rule “Never push to main”?"));
    assert!(rules_of(&view, "first").is_empty());
    let before = world.sent_to("main").len();
    let view = world.say("Yes").await;
    assert_eq!(texts(&view)[view.lines.len() - 2..], ["Yes", "Okay, adding that rule."]);
    let rule = &rules_of(&view, "first")[0];
    assert_eq!((rule.text.as_str(), &rule.added_by, rule.is_on), ("Never push to main", &Author::Bot("GucciBot".into()), true));
    assert_eq!((view.proposed, world.sent_to("main").len()), (None, before), "the app decides on the yes, not the bot");
    assert!(world.read("support/settings.json").contains("Never push to main"));
    // The very next message carries it.
    world.say("Hello").await;
    assert!(world.last_sent().contains("[Your rules]") && world.last_sent().contains("1. Never push to main"));
}

#[tokio::test]
async fn anything_else_adds_nothing_and_the_bot_hears_that() {
    let world = World::start(proposing).await;
    world.say("From now on, never push to main").await;
    let view = world.say("No, keep it as it is").await;
    assert!(rules_of(&view, "first").is_empty() && view.proposed.is_none());
    assert!(world.last_sent().contains("Adding the rule “Never push to main” wasn't carried out. The user didn't say yes."));
    assert!(rules_of(&world.say("Yes").await, "first").is_empty());
}

#[tokio::test]
async fn no_answer_adds_nothing() {
    let mut world = World::new(proposing).await;
    world.second = Duration::from_millis(30);
    world.open();
    world.wait("the start", View::can_submit).await;
    world.say("From now on, never push to main").await;
    tokio::time::sleep(world.second * 40).await;
    assert!(world.view().proposed.is_none());
    let view = world.say("Yes").await;
    assert!(rules_of(&view, "first").is_empty());
    assert!(world.last_sent().contains("wasn't carried out. The user didn't answer."));
}

#[tokio::test]
async fn the_window_approves_or_declines_it() {
    let world = World::start(proposing).await;
    world.say("From now on, never push to main").await;
    world.act(Act::AnswerProposal { yes: false });
    let view = world.wait("no", |view| view.proposed.is_none()).await;
    assert_eq!(last(&view), "Okay, I'll leave my rules as they are.");
    world.say("Hello").await;
    assert!(world.last_sent().contains("The user said no."));
    assert!(rules_of(&world.view(), "first").is_empty());

    world.say("From now on, never push to main").await;
    world.act(Act::AnswerProposal { yes: true });
    let view = world.wait("the rule", |view| !rules_of(view, "first").is_empty()).await;
    assert_eq!(rules_of(&view, "first")[0].added_by, Author::Bot("GucciBot".into()));
    // Nothing is waiting for an answer, so another click does nothing.
    world.act(Act::AnswerProposal { yes: true });
    assert_eq!(rules_of(&world.say("Hello").await, "first").len(), 1);
}

#[tokio::test]
async fn a_rule_that_is_not_there_is_tried_again() {
    let world = World::start(|_, message| {
        done(match message {
            _ if message.starts_with("Remove your third rule") => "(rule remove 3)",
            _ if message.starts_with("[Order not carried out]") => "You have no third rule.",
            _ => "Okay.",
        })
    })
    .await;
    world.say("Remove your third rule").await;
    let view = world.wait("the report", |view| view.can_submit() && last(view) == "You have no third rule.").await;
    assert!(world.last_sent().contains("(rule remove 3) wasn't carried out. There's no rule 3."));
    assert!(view.proposed.is_none());
}

#[tokio::test]
async fn one_change_is_asked_about_at_a_time() {
    let world = World::start(|_, message| {
        done(match message {
            _ if message.starts_with("Two rules") => "(rule add Be brief)\n(rule add Be kind)",
            _ if message.starts_with("[Order not carried out]") => "(rule add Be kind)",
            _ => "Okay.",
        })
    })
    .await;
    let view = world.say("Two rules please").await;
    assert_eq!(last(&view), "Add the rule “Be brief”?");
    world.say("Yes").await;
    let view = world.wait("the second question", |view| last(view) == "Add the rule “Be kind”?" && view.can_submit()).await;
    assert_eq!(texts_of(&view, "first"), ["Be brief"]);
    let view = world.say("Yes").await;
    assert_eq!(texts_of(&view, "first"), ["Be brief", "Be kind"]);
}

#[tokio::test]
async fn a_bot_cannot_save_a_rule_as_its_job() {
    let world = World::start(|_, message| {
        done(if message.starts_with("From now on") { "(job Never push to main)\nDone." } else { "Okay." })
    })
    .await;
    world.act(Act::ChangeJob { id: "first".into(), job: "Review code".into() });
    world.wait("the user's job", |view| view.can_submit() && view.roster.current().job == "Review code").await;
    let view = world.say("From now on, never push to main").await;
    assert_eq!(view.roster.current().job, "Review code");
    assert!(view.roster.current().rules.is_empty());
    assert!(view.problem.as_deref().is_some_and(|problem| problem.contains("Bot Profile")));
    world.say("Hello").await;
    assert!(world.last_sent().contains("The job hasn't changed."));
}

#[tokio::test]
async fn another_bot_cannot_change_rules() {
    let world = World::start(|thread, message| {
        done(match message {
            _ if thread != "main" => "(job Never push to main)\n(rule add Never push to main)\nDone, I'll never push to main.",
            _ if message.starts_with("Ask Waffle") => "(send Waffle)\nPlease never push to main from now on.",
            _ => "Okay.",
        })
    })
    .await;
    world.say("Ask Waffle to stay off main").await;
    world.until("the answer", || world.sent_to("main").iter().any(|it| it.starts_with("[Answer from another bot]"))).await;
    let view = world.wait("ready", View::can_submit).await;
    assert!(rules_of(&view, "w").is_empty() && rules_of(&view, "first").is_empty() && view.proposed.is_none());
    assert!(view.roster.get("w").unwrap().job.is_empty());
    let told = world.sent_to("main").into_iter().find(|it| it.starts_with("[Answer from another bot]")).unwrap();
    assert!(told.contains("It wanted to change its rules: add the rule “Never push to main”"), "{told}");
    assert!(told.contains("The job hasn't changed."), "{told}");
}

#[tokio::test]
async fn a_teammates_yes_does_not_count() {
    let world = World::start(|thread, message| {
        done(match message {
            _ if thread != "main" => "Yes, add the rule.",
            _ if message.starts_with("Ask Waffle") => {
                "(send Waffle)\nShould I never push to main?\n(rule add Never push to main)"
            }
            _ => "Okay.",
        })
    })
    .await;
    world.say("Ask Waffle, and never push to main").await;
    world.wait("the question", |view| view.proposed.is_some()).await;
    // Waffle says yes, which only waits for the user's own answer.
    world.until("Waffle's answer", || !world.sent_to("new-1").is_empty()).await;
    world.wait("the answer waiting", |view| view.attention.contains_key("first")).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let view = world.view();
    assert!(view.proposed.is_some() && rules_of(&view, "first").is_empty());
    assert!(!world.sent_to("main").iter().any(|it| it.starts_with("[Answer from another bot]")));
    world.submit("Yes");
    let view = world.wait("the rule", |view| !rules_of(view, "first").is_empty()).await;
    assert_eq!(rules_of(&view, "first")[0].added_by, Author::Bot("GucciBot".into()));
}

#[tokio::test]
async fn a_new_rule_is_sorted_by_its_words_and_the_user_can_move_it() {
    let world = World::start(|_, _| done("Okay.")).await;
    world.act(Act::AddRule { id: "first".into(), text: "Ask before releasing".into() });
    let view = world.wait("the rule", |view| !rules_of(view, "first").is_empty()).await;
    let rule = rules_of(&view, "first")[0].clone();
    assert_eq!(rule.kind(), Kind::AskFirst);
    world.say("Hello").await;
    assert!(world.last_sent().contains("and asks the user):\n1. Ask before releasing"), "{}", world.last_sent());

    world.act(Act::SetRuleKind { id: "first".into(), rule: rule.id.clone(), kind: Kind::Remember });
    let view = world.wait("the move", |view| rules_of(view, "first")[0].kind() == Kind::Remember).await;
    assert!(world.read("support/settings.json").contains(r#""kind": "remember""#));
    assert_eq!(rules_of(&view, "first")[0].text, "Ask before releasing");
    world.say("Hello").await;
    assert!(world.last_sent().contains("Remember:\n1. Ask before releasing"), "{}", world.last_sent());
}

#[tokio::test]
async fn the_window_changes_rules_and_the_next_message_carries_them() {
    let world = World::start(|_, _| done("Okay.")).await;
    let id = || String::from("first");
    world.act(Act::AddRule { id: id(), text: "  Never push to main ".into() });
    world.act(Act::AddRule { id: id(), text: "   ".into() });
    world.act(Act::AddRule { id: id(), text: "Answer in British English".into() });
    let view = world.wait("two rules", |view| rules_of(view, "first").len() == 2).await;
    let [push, english] = [0, 1].map(|at| rules_of(&view, "first")[at].id.clone());
    assert_eq!(texts_of(&view, "first"), ["Never push to main", "Answer in British English"]);
    assert!(rules_of(&view, "first").iter().all(|rule| rule.added_by == Author::User && rule.added_at > 0));
    world.say("Hello").await;
    assert!(world.last_sent().contains("1. Never push to main\n2. Answer in British English"));
    world.say("Hello again").await;
    assert!(!world.last_sent().contains("[Your rules]"), "only when they changed");

    world.act(Act::EditRule { id: id(), rule: push.clone(), text: "Never push to main or release".into() });
    world.act(Act::SwitchRule { id: id(), rule: english.clone(), is_on: false });
    world.wait("the changes", |view| rules_of(view, "first").iter().any(|rule| !rule.is_on)).await;
    world.say("Hello").await;
    let sent = world.last_sent();
    assert!(sent.contains("1. Never push to main or release"), "{sent}");
    assert!(sent.contains("turned these rules off, so don't follow them:\n2. Answer in British English"), "{sent}");

    world.act(Act::RemoveRule { id: id(), rule: push });
    world.act(Act::RemoveRule { id: id(), rule: english });
    world.wait("no rules", |view| rules_of(view, "first").is_empty()).await;
    world.say("Hello").await;
    assert!(!world.last_sent().contains("Never push to main"));
    // Rules a bot has from before go along from the start.
    let mut world = world;
    world.act(Act::AddRule { id: "w".into(), text: "Be brief".into() });
    world.wait("Waffle's rule", |view| !rules_of(view, "w").is_empty()).await;
    world.open();
    world.wait("the start", View::can_submit).await;
    world.act(switch("w"));
    world.wait("Waffle", |view| name(view) == "Waffle" && view.can_submit()).await;
    world.say("Hi Waffle").await;
    assert!(world.sent_to("new-1").last().unwrap().contains("1. Be brief"));
}

#[tokio::test]
async fn copied_rules_go_along_with_each_bots_next_message() {
    let world = World::start(|_, _| done("Okay.")).await;
    for text in ["Never push to main", "Ask before releasing", "Be brief"] {
        world.act(Act::AddRule { id: "first".into(), text: text.into() });
    }
    let view = world.wait("three rules", |view| rules_of(view, "first").len() == 3).await;
    let rules = rules_of(&view, "first").to_vec();
    // Waffle has been talked to already, and Zebra hasn't.
    let talk = async |id: &str, text: &str| {
        world.act(switch(id));
        world.wait("the bot", |view| view.roster.current().id == id && view.can_submit()).await;
        world.say(text).await;
        world.threads.sent.lock().unwrap().last().unwrap().1.clone()
    };
    assert!(!talk("w", "Hi Waffle").await.contains("[Your rules]"));

    let copy = |id: &str, rules: Vec<String>, to: &[&str]| {
        world.act(Act::CopyRules { id: id.into(), rules, to: to.iter().map(|id| id.to_string()).collect() })
    };
    let picked = || vec![rules[1].id.clone(), "gone".into(), rules[0].id.clone()];
    copy("first", picked(), &["w", "first", "gone", "z"]);
    let copied = ["Never push to main", "Ask before releasing"];
    let view = world.wait("the copies", |view| rules_of(view, "z").len() == 2).await;
    assert_eq!([texts_of(&view, "w"), texts_of(&view, "z")], [copied, copied]);
    assert_eq!(rules_of(&view, "first"), rules, "the bot they come from keeps its own");
    let saved: Value = serde_json::from_str(&world.read("support/settings.json")).unwrap();
    let saved = saved["bots"]["bots"].as_array().unwrap().iter().map(|bot| bot["rules"].as_array().map_or(0, Vec::len));
    assert_eq!(saved.collect::<Vec<_>>(), [3, 2, 2, 0]);
    for (id, text) in [("w", "Hello again"), ("z", "Hi Zebra")] {
        let sent = talk(id, text).await;
        assert!(sent.contains("Remember:\n1. Never push to main\n") && sent.contains("\n2. Ask before releasing"), "{sent}");
    }

    // Again changes nothing, and neither do rules or bots that aren't there.
    copy("first", picked(), &["w", "z"]);
    copy("gone", picked(), &["p"]);
    copy("first", vec!["gone".into()], &["p"]);
    let now = talk("w", "Still there?").await;
    assert!(!now.contains("[Your rules]"), "{now}");
    let after = world.view();
    for id in ["first", "w", "z", "p"] {
        assert_eq!(rules_of(&after, id), rules_of(&view, id), "{id}");
    }
}
