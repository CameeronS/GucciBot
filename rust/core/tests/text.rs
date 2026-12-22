//! What is said aloud, what is an order, and the manners of a call. The same cases as the Swift tests.

use guccibot_core::{
    brain,
    manners::is_echo,
    orders::{Order, Reply, read},
    pending::Pending,
    rules::Change,
    speech_text::{CODE_NOTICE, SentenceFeed},
};

fn send(to: &str, message: &str) -> Order {
    Order::Send { to: to.into(), message: message.into() }
}

fn said(speech: &str, orders: Vec<Order>) -> Reply {
    Reply { speech: speech.into(), orders, is_passing_on: false }
}

#[test]
fn code_blocks_become_a_notice() {
    let mut feed = SentenceFeed::default();
    assert_eq!(feed.feed("Here it is.\n```swift\nlet a = 1. \n", false), ["Here it is."]);
    assert_eq!(feed.feed("Here it is.\n```swift\nlet a = 1. \n```\nDone.", true), [CODE_NOTICE, "Done."]);
}

#[test]
fn a_sidebar_tag_can_be_set_and_cleared_without_saying_the_order() {
    let instructions = brain::instructions("");
    assert!(instructions.contains("(tag TEXT)") && instructions.contains("(tag)"));
    assert_eq!(read("(tag Chief of", false), Reply::default());
    assert_eq!(
        read("(tag  Chief  of staff )\nDone.", true),
        said("Done.", vec![Order::Tag("Chief of staff".to_string().into())])
    );
    assert_eq!(read("(tag) Gone.", true), said("Gone.", vec![Order::Tag(Default::default())]));
    assert_eq!(read("(tagged)", true), said("(tagged)", vec![]));
}

#[test]
fn a_bot_knows_how_to_change_its_speed() {
    assert!(brain::instructions("").contains("(speed N)"));
    assert_eq!(read("(speed 1.3) Sure.", true), said("Sure.", vec![Order::Speed("1.3".into())]));
    assert_eq!(read("(speed normal)\nBack to normal.", true), said("Back to normal.", vec![Order::Speed("normal".into())]));
    assert_eq!(read("(speed 1.5x)", true).orders, [Order::Speed("1.5x".into())]);
}

/// However the reply arrives, no part of an order or its message may be read aloud.
#[test]
fn orders_are_never_spoken_while_they_arrive() {
    let cases: [(&str, &[&str]); 3] = [
        ("(tell t1 on e1)\nFix it. Now.", &[]),
        ("(watch t1)\nStarted it. I'll tell you.", &["Started it.", "I'll tell you."]),
        ("Hm (maybe). Yes.", &["Hm (maybe).", "Yes."]),
    ];
    for (text, aloud) in cases {
        let (mut feed, mut spoken) = (SentenceFeed::default(), vec![]);
        for (end, _) in text.char_indices() {
            spoken.extend(feed.feed(&read(&text[..end], false).speech, false));
        }
        spoken.extend(feed.feed(&read(text, true).speech, true));
        assert_eq!(spoken, aloud);
    }
}

#[test]
fn notion_is_asked_for_with_what_comes_after_the_line() {
    let notion = |ask: &str| Order::Notion(ask.into());
    assert_eq!(
        read(
            "Let me check.\n(notion)\nAdd a page called Trip (draft) that says:\n\nPack socks.\n(notion) What's on today?",
            true
        ),
        Reply {
            speech: "Let me check.".into(),
            orders: vec![notion("Add a page called Trip (draft) that says:\n\nPack socks."), notion("What's on today?")],
            is_passing_on: true,
        }
    );
    assert_eq!(read("Let me check.\n(notion)\nSecret", false).speech, "Let me check.");
    for words in ["(notion is where that is)", "It's in (notion)"] {
        assert_eq!((read(words, true).speech.as_str(), read(words, true).orders.len()), (words, 0));
    }
}

#[test]
fn mail_is_asked_for_and_written_with_what_comes_after_the_line() {
    let mail = |search: &str, ask: &str| Order::Mail { search: search.into(), ask: ask.into() };
    let email = |to: &[&str], subject: &str, body: &str| Order::Email {
        to: to.iter().map(|to| (*to).into()).collect(),
        subject: subject.into(),
        body: body.into(),
    };
    let look = "Let me look.\n(mail from:anna@example.com newer_than:7d)\nWhat does she want?\nAnd by when?";
    assert_eq!(
        read(look, true),
        Reply {
            speech: "Let me look.".into(),
            orders: vec![mail("from:anna@example.com newer_than:7d", "What does she want?\nAnd by when?")],
            is_passing_on: true,
        }
    );
    assert_eq!(read("(mail is:unread)", true).orders, [mail("is:unread", "")]);
    let write = "(email a@example.com, b@example.com)\nSubject: Lunch (moved)\n\nHi,\n\nOne o'clock?\n(send Max)\nDone.";
    assert_eq!(
        read(write, true).orders,
        [email(&["a@example.com", "b@example.com"], "Lunch (moved)", "Hi,\n\nOne o'clock?"), send("Max", "Done.")]
    );
    assert_eq!(
        read("(email a@example.com)\nNo subject here: hi", true).orders,
        [email(&["a@example.com"], "", "No subject here: hi")]
    );
    let words = "Come at one.\n(mail me if you can't)\n(email or call, as you like)";
    assert_eq!(
        read(&format!("(email a@example.com)\nSubject: Lunch\n{words}\n(mail from:a) Anything?"), true).orders,
        [email(&["a@example.com"], "Lunch", words), mail("from:a", "Anything?")]
    );
    // None of it is said while it arrives, or kept for the bot that a message before it was for.
    assert_eq!(read("On it.\n(email a@example.com)\nSubject: Hi\nSecret", false).speech, "On it.");
    assert_eq!(
        read("(send Max)\nHi.\n(mail is:unread) Anything?", true).orders,
        [send("Max", "Hi."), mail("is:unread", "Anything?")]
    );
    let told = brain::instructions("");
    assert!(told.contains("(mail SEARCH)") && told.contains("(email ADDRESS, ADDRESS)"));
}

#[test]
fn rules_are_changed_by_number() {
    let add = |text: &str| Order::Rule(Change::Add { text: text.into() });
    let edit = |rule, text: &str| Order::Rule(Change::Edit { rule, text: text.into() });
    let remove = |rule| Order::Rule(Change::Remove { rule });
    let switch = |rule, is_on| Order::Rule(Change::Switch { rule, is_on });
    for (line, order) in [
        ("(rule add Never push to main)", add("Never push to main")),
        ("(rule add  Say: e\u{301}te\u{301} 👩‍💻 )", add("Say: e\u{301}te\u{301} 👩‍💻")),
        ("(rule edit 2: Ask first: always)", edit(2, "Ask first: always")),
        ("(rule edit 2:Ask)", edit(2, "Ask")),
        ("(rule remove 3)", remove(3)),
        ("(rule delete 12)", remove(12)),
        ("(rule on 1)", switch(1, true)),
        ("(rule off 1)", switch(1, false)),
    ] {
        assert_eq!(read(line, true), said("", vec![order.clone()]), "{line}");
        assert_eq!(read(&format!("{line} Sure.\nDone."), true), said("Sure.\nDone.", vec![order]), "{line}");
    }
    for line in [
        "(rule remove two)",
        "(rule on -1)",
        "(rule off 1.5)",
        "(rule edit one: Ask)",
        "(rule edit 1 Ask)",
        "(rule remove 99999999999999999999999)",
        "(rule of thumb)",
    ] {
        assert_eq!(read(line, true), said(line, vec![]), "{line}");
    }
    assert!(read("(rule add Never", false).speech.is_empty());
}

#[test]
fn a_rule_is_not_part_of_the_message_before_it() {
    let rule = Order::Rule(Change::Add { text: "Be brief".into() });
    assert_eq!(
        read("(send Max)\nHi.\n(rule of thumb: two eggs)\n(rule add Be brief) Okay?\n(send Zed)\nHello.", true).orders,
        [send("Max", "Hi.\n(rule of thumb: two eggs)"), rule, send("Zed", "Hello.")]
    );
}

#[test]
fn the_bot_hearing_itself_is_an_echo() {
    let spoken = "I started a thread called Fix login bug, using Codex.";
    assert!(is_echo("a thread called fixed login bug", spoken) && is_echo("Codex.", spoken));
    assert!(is_echo("Old Merritt", "Old Marit kept the light.") && !is_echo("No.", "In an hour."));
    assert!(!is_echo("Stop.", spoken) && !is_echo("No, use Claude for that thread", spoken));
}

fn two() -> Pending<&'static str> {
    let mut news = Pending::default();
    news.add("pstack is done");
    news.add("login is done");
    news
}

#[test]
fn news_talked_over_before_it_made_a_sound_is_told_again_first() {
    let mut news = two();
    news.written(true, |_| true);
    news.stopped(false);
    assert_eq!(news.waiting(), ["pstack is done", "login is done"]);
}

#[test]
fn news_that_was_heard_is_not_repeated() {
    let mut news = two();
    news.written(true, |_| true);
    news.stopped(true);
    news.stopped(false);
    assert_eq!(news.waiting(), ["login is done"]);
}

#[test]
fn news_that_is_only_shown_counts_once_written() {
    let mut news = two();
    news.written(false, |_| true);
    news.stopped(false);
    assert_eq!(news.waiting(), ["login is done"]);
}

#[test]
fn only_the_answer_that_was_written_goes() {
    let mut answers = two();
    answers.written(true, |answer| answer.starts_with("login"));
    answers.stopped(true);
    assert_eq!(answers.waiting(), ["pstack is done"]);
}

#[test]
fn a_skill_order_keeps_its_instructions_out_of_speech_and_does_not_execute_them() {
    let body = "Collect the checklist.\n(send Max)\nShare it.";
    let text = format!("(save skill morning-report)\n{body}");
    for (i, _) in text.char_indices() {
        assert_eq!(read(&text[..i], false), Reply::default());
    }
    assert_eq!(read(&text, true).orders, [Order::SaveSkill { name: "morning-report".into(), body: body.into() }]);
}
