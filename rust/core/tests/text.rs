//! What is said aloud, what is an order, and the manners of a call. The same cases as the Swift tests.

use guccibot_core::{
    brain,
    manners::{is_cutting_in, is_echo, sounds_unfinished},
    orders::{Order, Reply, Service, ThreadRef, read},
    pending::Pending,
    rules::Change,
    speech_text::{CODE_NOTICE, SentenceFeed, clean},
    voices,
};

fn thread(id: &str) -> ThreadRef {
    ThreadRef { id: id.into(), environment: None }
}

fn tell(id: &str, message: &str) -> Order {
    Order::Tell(thread(id), message.into())
}

fn send(to: &str, message: &str) -> Order {
    Order::Send { to: to.into(), message: message.into() }
}

fn said(speech: &str, orders: Vec<Order>) -> Reply {
    Reply { speech: speech.into(), orders, is_passing_on: false }
}

fn passed_on(orders: Vec<Order>) -> Reply {
    Reply { speech: String::new(), orders, is_passing_on: true }
}

#[test]
fn links_and_formatting_are_not_spoken() {
    assert_eq!(clean("Started [bench one](t3-thread://v2/abc/mcp:123)."), "Started bench one.");
    assert_eq!(clean("- **Try** `fix/login` at https://a.b/c now ✅"), "Try fix/login at a link now");
    assert_eq!(clean("---"), "");
}

#[test]
fn sentences_arrive_once_as_the_reply_grows() {
    let mut feed = SentenceFeed::default();
    let whole = "I'll start that. Version 3.5 is out, e.g. today.";
    assert!(feed.feed("I'll start", false).is_empty());
    assert_eq!(feed.feed("I'll start that. Version 3.", false), ["I'll start that."]);
    assert!(feed.feed(whole, false).is_empty());
    assert_eq!(feed.feed(whole, true), ["Version 3.5 is out, e.g. today."]);
    assert!(feed.feed(whole, true).is_empty());
}

#[test]
fn code_blocks_become_a_notice() {
    let mut feed = SentenceFeed::default();
    assert_eq!(feed.feed("Here it is.\n```swift\nlet a = 1. \n", false), ["Here it is."]);
    assert_eq!(feed.feed("Here it is.\n```swift\nlet a = 1. \n```\nDone.", true), [CODE_NOTICE, "Done."]);
}

#[test]
fn orders_are_split_from_what_is_said() {
    let far = ThreadRef { id: "mcp:launch:ab%3A1".into(), environment: Some("e-1".into()) };
    assert_eq!(
        read("(tell mcp:launch:ab%3A1 on e-1)\nMake it louder.\nAnd bluer.", true),
        passed_on(vec![Order::Tell(far, "Make it louder.\nAnd bluer.".into())])
    );
    assert_eq!(read("On it.\n(watch t1)\nStarted.", true), said("On it.\nStarted.", vec![Order::Watch(thread("t1"))]));
    assert_eq!(read("(back)\nI'm here.", true).orders, [Order::Back]);
    assert_eq!(read("(back) I'm here.", true), said("I'm here.", vec![Order::Back]));
    assert_eq!(read("(tell t1) Hi.\nBye.", true).orders, [tell("t1", "Hi.\nBye.")]);
    assert_eq!(
        read("(name Captain Max)\n(icon https://a.b/fox_(red).svg?height=512)\nBetter?", true),
        said("Better?", vec![Order::Name("Captain Max".into()), Order::Icon("https://a.b/fox_(red).svg?height=512".into())])
    );
    assert_eq!(read("(icon fox.svg) Better (I think)?", true), said("Better (I think)?", vec![Order::Icon("fox.svg".into())]));
    assert_eq!(read("(not for me)", true), said("(not for me)", vec![]));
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

/// The bot used to answer that it can't change its voice.
#[test]
fn a_bot_knows_how_to_change_its_voice() {
    assert!(brain::instructions("").contains("(voice NAME)"));
    assert_eq!(read("(voice elodie-rose) Sure.", true), said("Sure.", vec![Order::Voice("elodie-rose".into())]));
    assert_eq!(voices::named("elodie-rose"), Some("Elodie-Rose"));
    assert_eq!(voices::named("Bob"), None);
}

#[test]
fn a_bot_knows_how_to_change_its_speed() {
    assert!(brain::instructions("").contains("(speed N)"));
    assert_eq!(read("(speed 1.3) Sure.", true), said("Sure.", vec![Order::Speed("1.3".into())]));
    assert_eq!(read("(speed normal)\nBack to normal.", true), said("Back to normal.", vec![Order::Speed("normal".into())]));
    assert_eq!(read("(speed 1.5x)", true).orders, [Order::Speed("1.5x".into())]);
}

/// An order with nothing to pass on still reaches the app, which says it couldn't be carried out.
#[test]
fn orders_without_a_message_are_kept() {
    assert_eq!(
        read("(tell mcp:launch:b21de45c-placeholder)", true),
        passed_on(vec![tell("mcp:launch:b21de45c-placeholder", "")])
    );
    assert_eq!(read("(send Max)\n", true), passed_on(vec![send("Max", "")]));
    assert_eq!(read("(send Max)\nHi.\n(send Chef)", true).orders, [send("Max", "Hi."), send("Chef", "")]);
    // While the reply is still being written, the message may yet come.
    assert!(read("(tell t1)\n", false).orders.is_empty());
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
fn bots_are_made_dressed_switched_and_given_a_job() {
    let create = |name: &str, job: &str| Order::Create { name: name.into(), job: job.into() };
    assert_eq!(
        read("(new bot Chef Max: Help the user cook, quickly)\n(icon https://a.b/c.svg)\n(switch Chef Max)\nHere's Max.", true),
        said(
            "Here's Max.",
            vec![
                create("Chef Max", "Help the user cook, quickly"),
                Order::Icon("https://a.b/c.svg".into()),
                Order::Switch("Chef Max".into()),
            ]
        )
    );
    assert_eq!(read("(new bot Zed) Made it.", true), said("Made it.", vec![create("Zed", "")]));
    assert_eq!(read("(job Plan trips: cheap ones)\nOkay.", true).orders, [Order::Job("Plan trips: cheap ones".into())]);
    assert!(read("(new bot Max: Help the", false).speech.is_empty());
}

#[test]
fn each_bot_gets_its_own_message() {
    assert_eq!(
        read("(send Dr. Eggbot)\nHow many eggs?\nThanks.\n(send Max) Hi.", true).orders,
        [send("Dr. Eggbot", "How many eggs?\nThanks."), send("Max", "Hi.")]
    );
    assert_eq!(read("(send Max)\nHow many", false), passed_on(vec![]));
}

#[test]
fn bots_are_deleted_by_name() {
    let delete = |name: &str| Order::Delete(name.into());
    assert_eq!(read("(delete Dr. Eggbot)\n(delete Max) Sure.", true), said("Sure.", vec![delete("Dr. Eggbot"), delete("Max")]));
    assert!(read("(delete Ma", false).speech.is_empty());
    assert_eq!(read("(send Max)\nThanks.\n(delete Chef)", true).orders, [send("Max", "Thanks."), delete("Chef")]);
    assert!(brain::instructions("").contains("(delete NAME)"));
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
    let mail = |search: &str, ask: &str| Order::Mail { service: Service::Gmail, search: search.into(), ask: ask.into() };
    let email = |to: &[&str], subject: &str, body: &str| Order::Email {
        from: None,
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
fn outlook_has_lines_of_its_own() {
    let look = |search: &str, ask: &str| Order::Mail { service: Service::Outlook, search: search.into(), ask: ask.into() };
    let email = |from, subject: &str, body: &str| Order::Email {
        from,
        to: vec!["a@example.com".into()],
        subject: subject.into(),
        body: body.into(),
    };
    let text = "Let me look.\n(outlook from:anna@example.com received>=2026-12-15)\nWhat does she want?";
    let reply = read(text, true);
    assert_eq!((reply.speech.as_str(), reply.is_passing_on), ("Let me look.", true));
    assert_eq!(reply.orders, [look("from:anna@example.com received>=2026-12-15", "What does she want?")]);
    assert_eq!(
        read("(outlook email a@example.com)\nSubject: Hi\nOne?\n(gmail email a@example.com)\nSubject: Hi\nTwo?", true).orders,
        [email(Some(Service::Outlook), "Hi", "One?"), email(Some(Service::Gmail), "Hi", "Two?")]
    );
    let words = "It's in Outlook.\n(outlook is better)\n(calendar to follow)\n(event of the year)";
    assert_eq!(
        read(&format!("(email a@example.com)\nSubject: Hi\n{words}\n(outlook received>=2026-12-15) New?"), true).orders,
        [email(None, "Hi", words), look("received>=2026-12-15", "New?")]
    );
    let told = brain::instructions("");
    for line in ["(outlook SEARCH)", "(outlook email ADDRESS)", "(calendar FROM to TO)", "(event START to END)"] {
        assert!(told.contains(line), "{line}");
    }
}

#[test]
fn the_calendar_is_asked_for_by_date_and_events_are_written_in_lines() {
    let calendar = |when: &str, ask: &str| Order::Calendar { when: when.into(), ask: ask.into() };
    let event = |when: &str, title: &str, place: &str, guests: &[&str], notes: &str| Order::Event {
        when: when.into(),
        title: title.into(),
        place: place.into(),
        guests: guests.iter().map(|it| (*it).into()).collect(),
        notes: notes.into(),
    };
    assert_eq!(
        read("(calendar 2026-12-24 to 2026-12-31)\nWhen am I free?\n(calendar 2027-01-01)", true).orders,
        [calendar("2026-12-24 to 2026-12-31", "When am I free?"), calendar("2027-01-01", "")]
    );
    let when = "2026-12-24 14:00 to 2026-12-24 15:00";
    let text = "Here it is.\n(event 2026-12-24 14:00 to 2026-12-24 15:00)\nTitle: Lunch: the big one\nPlace: Canal\n\
        Guests: a@example.com, b@example.com\nBring: hats\nPlace: none";
    let lunch = event(when, "Lunch: the big one", "Canal", &["a@example.com", "b@example.com"], "Bring: hats\nPlace: none");
    assert_eq!(read(text, true), Reply { speech: "Here it is.".into(), orders: vec![lunch.clone()], is_passing_on: true });
    assert_eq!(read(text, false).speech, "Here it is.");
    let short = event("2026-12-24 to 2026-12-26", "Trip", "", &[], "");
    assert_eq!(read("(event 2026-12-24 to 2026-12-26) Title: Trip", true).orders, std::slice::from_ref(&short));

    // Without Outlook they're for Notion, with everything in them.
    let notion = |ask: &str| Order::Notion(ask.into());
    assert_eq!(calendar("2026-12-24", "Am I free?").in_notion(), notion("On my calendar, 2026-12-24: Am I free?"));
    assert_eq!(calendar("2026-12-24", "").in_notion(), notion("On my calendar, 2026-12-24: What's on it?"));
    let ask = "Add an event to my calendar, 2026-12-24 14:00 to 2026-12-24 15:00.\nTitle: Lunch: the big one\nPlace: Canal\n\
        Guests: a@example.com, b@example.com\nNotes: Bring: hats\nPlace: none";
    assert_eq!(lunch.in_notion(), notion(ask));
    assert_eq!(short.in_notion(), notion("Add an event to my calendar, 2026-12-24 to 2026-12-26.\nTitle: Trip"));
    assert_eq!(send("Max", "Hi.").in_notion(), send("Max", "Hi."));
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
fn pauses_mid_sentence_are_not_the_end() {
    for text in ["Can you check the", "Start a thread and.", "So", "Um just", "I want, um", ""] {
        assert!(sounds_unfinished(text), "{text}");
    }
    for text in ["What's running?", "Yeah.", "Tell Bot Builder to stop!"] {
        assert!(!sounds_unfinished(text), "{text}");
    }
}

#[test]
fn nods_do_not_interrupt_but_cutting_in_does() {
    for text in ["Mm. Yeah.", "Okay.", "Mm-hmm. Yeah, right.", "", "Old Martyr"] {
        assert!(!is_cutting_in(text), "{text}");
    }
    for text in ["Stop.", "Yeah, but wait.", "No.", "Yeah, do that now.", "Don't.", "Wait.", "Can you also"] {
        assert!(is_cutting_in(text), "{text}");
    }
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
fn news_interrupted_before_it_was_written_still_waits() {
    let mut news = two();
    news.stopped(false);
    assert_eq!(news.waiting(), ["pstack is done", "login is done"]);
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
