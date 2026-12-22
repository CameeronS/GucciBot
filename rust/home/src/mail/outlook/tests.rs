use std::time::Duration;

use serde_json::{Value, json};

use super::{
    fake::{CLIENT, EMAIL, Fake, Pocket},
    *,
};
use crate::{mail::gmail::fake::Sending, vault::Vault, view::Watched};

/// A stand-in Microsoft with an empty store next to it.
async fn world() -> (Fake, Arc<Pocket>, Drawer) {
    let pocket = Arc::new(Pocket::default());
    (Fake::start().await, pocket.clone(), Drawer::new(pocket))
}

/// Signed in, and kept.
async fn account(fake: &Fake, drawer: &Drawer, access: Access) -> Account {
    let account = fake.sign_in(drawer, access).await.unwrap();
    account.keep(drawer).await.unwrap();
    account
}

/// What the app has after a restart.
fn restarted(fake: &Fake, pocket: &Pocket, access: Access) -> Option<Account> {
    let drawer = Drawer::new(Arc::new(Pocket::default()));
    Account::restore(Uuid::new_v4(), fake.microsoft(), drawer, &pocket.read().unwrap(), access)
}

fn draft() -> Draft {
    Draft::new(&["ann@example.com".into()], "Hi", "Hi", None).unwrap()
}

fn lunch() -> NewEvent {
    let when = "2026-12-24 14:00 to 2026-12-24 15:30";
    NewEvent::new(when, "Lunch", "Canal", &["ann@example.com".into()], "Bring hats").unwrap()
}

fn days(text: &str) -> Days {
    Days::read(text).unwrap()
}

/// A date and time here, as Graph has it.
fn utc(here: &str) -> String {
    let time: jiff::civil::DateTime = here.parse().unwrap();
    let time = time.to_zoned_datetime(jiff::tz::TimeZone::system()).unwrap().with_time_zone(jiff::tz::TimeZone::UTC);
    time.strftime("%Y-%m-%dT%H:%M:%S").to_string()
}

#[tokio::test]
async fn connecting_only_asks_to_read_and_survives_a_restart() {
    let (fake, pocket, drawer) = world().await;
    let account = account(&fake, &drawer, Access::Read).await;
    assert_eq!(fake.asked(), "offline_access User.Read Mail.Read Calendars.Read");
    assert_eq!((account.email(), account.access()), (EMAIL, Access::Read));
    assert!(account.search("from:ann", 5).await.unwrap().is_empty());
    assert_eq!(fake.refreshes(), 0);
    let saved = String::from_utf8(pocket.read().unwrap()).unwrap();
    assert!(saved.contains("fake-refresh") && !saved.contains("fake-access"));

    let again = restarted(&fake, &pocket, Access::Read).unwrap();
    assert_eq!(again.email(), EMAIL);
    assert!(again.search("from:ann", 5).await.is_ok());
    assert_eq!(fake.asked(), "offline_access User.Read Mail.Read Calendars.Read");
    fake.is_for("not an address");
    assert_eq!(fake.sign_in(&drawer, Access::Read).await.unwrap_err(), Trouble::NoAnswer);
    let restore = |saved: &[u8]| Account::restore(Uuid::new_v4(), fake.microsoft(), drawer.clone(), saved, Access::Read);
    assert!(restore(b"{}").is_none() && restore(b"").is_none());
}

#[tokio::test]
async fn sending_and_adding_take_a_yes_and_end_at_once_without_one() {
    let (fake, pocket, drawer) = world().await;
    let reader = account(&fake, &drawer, Access::Read).await;
    assert_eq!(reader.send(&draft()).await, Err(Trouble::ReadOnly));
    assert_eq!(reader.add(&lunch()).await, Err(Trouble::ReadOnly));

    let writer = account(&fake, &drawer, Access::Write).await;
    assert_eq!(fake.asked(), "offline_access User.Read Mail.Read Calendars.Read Mail.Send Calendars.ReadWrite");
    writer.send(&draft()).await.unwrap();
    writer.add(&lunch()).await.unwrap();
    assert_eq!((fake.sent().len(), fake.added().len()), (1, 1));

    // From now on it doesn't, and doesn't use a token that could either.
    let copy = writer.clone();
    writer.only_read();
    assert_eq!(copy.send(&draft()).await, Err(Trouble::ReadOnly));
    assert_eq!(copy.add(&lunch()).await, Err(Trouble::ReadOnly));
    copy.search("a:b", 1).await.unwrap();
    assert_eq!((fake.refreshes(), &*fake.asked()), (1, "offline_access User.Read Mail.Read Calendars.Read"));
    let again = restarted(&fake, &pocket, Access::Read).unwrap();
    assert!(again.search("a:b", 1).await.is_ok());
    assert_eq!(again.send(&draft()).await, Err(Trouble::ReadOnly));
    assert_eq!((fake.sent().len(), fake.added().len()), (1, 1));
}

#[tokio::test]
async fn each_new_refresh_token_is_kept_and_asked_for_once() {
    let (fake, pocket, drawer) = world().await;
    let account = account(&fake, &drawer, Access::Read).await;
    for count in 1..=3 {
        fake.expire();
        let before = pocket.read().unwrap();
        let copy = account.clone();
        let (one, two) = tokio::join!(account.search("a:b", 1), copy.agenda(days("2026-12-24")));
        assert!(one.is_ok() && two.is_ok());
        assert_eq!(fake.refreshes(), count);
        assert_ne!(pocket.read().unwrap(), before);
    }
    assert!(restarted(&fake, &pocket, Access::Read).unwrap().search("a:b", 1).await.is_ok(), "it has the latest");
}

#[tokio::test]
async fn a_refresh_token_is_kept_even_when_nobody_waits_for_it_any_more() {
    let (fake, pocket, drawer) = world().await;
    let account = account(&fake, &drawer, Access::Read).await;
    fake.expire();
    fake.delaying(Duration::from_millis(200));
    let before = pocket.read().unwrap();
    assert!(tokio::time::timeout(Duration::from_millis(50), account.search("a:b", 1)).await.is_err());
    for _ in 0..100 {
        if pocket.read().unwrap() != before {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(restarted(&fake, &pocket, Access::Read).unwrap().search("a:b", 1).await.is_ok());
}

#[tokio::test]
async fn a_sign_in_that_was_replaced_or_removed_never_gets_back_in_the_store() {
    let (fake, pocket, drawer) = world().await;
    let old = account(&fake, &drawer, Access::Read).await;
    let new = account(&fake, &drawer, Access::Write).await;
    let kept = pocket.read().unwrap();
    fake.expire();
    old.search("a:b", 1).await.unwrap();
    assert_eq!(pocket.read().unwrap(), kept);
    drawer.clear().await.unwrap();
    new.search("a:b", 1).await.unwrap();
    assert!(pocket.read().unwrap().is_empty());
}

#[tokio::test]
async fn saying_no_or_getting_less_keeps_the_user_signed_out() {
    let (fake, pocket, drawer) = world().await;
    fake.withholding(&["Mail.Send"]);
    assert_eq!(fake.sign_in(&drawer, Access::Write).await.unwrap_err(), Trouble::Unticked);
    assert!(fake.sign_in(&drawer, Access::Read).await.is_ok());
    fake.withholding(&["Calendars.Read"]);
    assert_eq!(fake.sign_in(&drawer, Access::Read).await.unwrap_err(), Trouble::Unticked);
    fake.withholding(&[]);
    fake.declining(true);
    assert_eq!(fake.sign_in(&drawer, Access::Read).await.unwrap_err(), Trouble::Declined);
    fake.declining(false);
    fake.being_a_website();
    assert_eq!(fake.sign_in(&drawer, Access::Read).await.unwrap_err(), Trouble::Refused);
    assert!(pocket.read().unwrap().is_empty());
}

#[test]
fn scopes_count_however_microsoft_writes_them() {
    for (granted, read, write) in [
        ("Mail.Read Calendars.Read User.Read", true, false),
        ("openid https://graph.microsoft.com/mail.read https://graph.microsoft.com/Calendars.ReadWrite", true, false),
        ("Mail.Read Calendars.Read Mail.Send Calendars.ReadWrite", true, true),
        ("Mail.Read Mail.Send Calendars.ReadWrite", true, true),
        ("Mail.ReadBasic Calendars.Read", false, false),
        ("", false, false),
    ] {
        assert_eq!((covers(granted, Access::Read), covers(granted, Access::Write)), (read, write), "{granted}");
    }
}

#[test]
fn a_client_id_is_a_guid_and_nothing_else() {
    assert_eq!(client_id(&format!(" {} \n", CLIENT.to_uppercase())).as_deref(), Some(CLIENT));
    for wrong in ["", "me@example.com", "11111111-2222", "https://login.microsoftonline.com", "a b"] {
        assert_eq!(client_id(wrong), None, "{wrong}");
    }
}

#[tokio::test]
async fn trouble_says_what_is_wrong() {
    let (fake, _, drawer) = world().await;
    let account = account(&fake, &drawer, Access::Write).await;
    fake.busy(true);
    assert!(matches!(account.search("a:b", 1).await, Err(Trouble::Busy)));
    assert_eq!(account.send(&draft()).await, Err(Trouble::Busy));
    fake.busy(false);
    fake.sign_out();
    assert!(matches!(account.search("a:b", 1).await, Err(Trouble::SignedOut)));
    assert!(matches!(account.agenda(days("2026-12-24")).await, Err(Trouble::SignedOut)));
    assert_eq!(account.send(&draft()).await, Err(Trouble::SignedOut));
    assert!(fake.sent().is_empty());

    let nowhere = Url::parse("http://127.0.0.1:1/").unwrap();
    let microsoft = Microsoft { token: nowhere, ..fake.microsoft() };
    let saved = json!({"client_id": CLIENT, "refresh_token": "a", "email": EMAIL}).to_string();
    let offline = Account::restore(Uuid::new_v4(), microsoft, drawer, saved.as_bytes(), Access::Write).unwrap();
    assert_eq!(offline.send(&draft()).await, Err(Trouble::Unreachable));
}

#[tokio::test]
async fn a_search_reaches_microsoft_in_quotes_and_gives_the_newest_first() {
    let (fake, _, drawer) = world().await;
    let account = account(&fake, &drawer, Access::Read).await;
    fake.add(("Ann", "ann@example.com"), "old", "About old", 1_000);
    fake.add(("Ann", "ann@example.com"), "new", "About new", 3_000);
    fake.add(("Bob", "bob@example.com"), "other", "Else", 2_000);
    let search = r#"from:ann@example.com subject:"a \ b" x&$filter=y#z?100%"#;
    account.search(search, 10).await.unwrap();
    assert_eq!(fake.searches(), [r#""from:ann@example.com subject:\"a \\ b\" x&$filter=y#z?100%""#]);

    let found = account.search("from:ann", 10).await.unwrap();
    assert_eq!(found.iter().map(|it| &*it.heading.subject).collect::<Vec<_>>(), ["new", "old"]);
    let heading = Heading { id: "letter-2".into(), from: "Ann <ann@example.com>".into(), subject: "new".into(), at: 3_000 };
    assert!(found[0].heading == heading);
    assert_eq!((&*found[0].thread, &*found[0].to), ("thread-2", "Me <me@work.example>"));
    assert_eq!((&*found[0].reply_to, &*found[0].message_id), ("Ann <ann@example.com>", "<2@mail.example.com>"));
    assert_eq!((&*found[0].references, &*found[0].text), ("", "About new"));
    assert_eq!(account.search("from:ann", 1).await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_letter_only_has_what_a_reader_sees() {
    let (fake, _, drawer) = world().await;
    let account = account(&fake, &drawer, Access::Read).await;
    fake.add_message(json!({
        "subject": "Hi\u{202e}\r\n there",
        "from": {"emailAddress": {"name": "boss@example.com <boss@example.com>, x", "address": "ann@example.net"}},
        "replyTo": [{"emailAddress": {"name": null, "address": "<andre@example.net>"}}],
        "internetMessageHeaders": [{"name": "references", "value": "<a@b>\r\n <c@d>"}],
        "body": {"contentType": "text", "content": "One\r\n  two\u{200b}\r\n"},
    }));
    fake.add_message(json!({"receivedDateTime": "2026-12-19T10:00:00Z", "internetMessageHeaders": null,
        "from": {"emailAddress": {"name": "ann@example.com"}},
        "body": {"contentType": "html", "content": "<p>Hello&nbsp;<b>Ann</b><script>no()</script></p>"}}));
    let found = account.search("a:b", 10).await.unwrap();
    assert_eq!(found[0].heading.from, "boss@example.com boss@example.com x <ann@example.net>");
    assert_eq!((&*found[0].heading.subject, &*found[0].text), ("Hi there", "One\n  two"));
    assert_eq!((&*found[0].reply_to, &*found[0].references), ("andre@example.net", "<a@b> <c@d>"));
    assert_eq!((&*found[1].heading.from, &*found[1].text), ("ann@example.com <>", "Hello Ann"));
}

#[tokio::test]
async fn new_mail_is_told_apart_here_and_asked_for_once() {
    let (fake, _, drawer) = world().await;
    let account = account(&fake, &drawer, Access::Read).await;
    let watch = |what, since| Watch { what, since };
    assert!(account.arrived(&[], 0).await.unwrap().is_empty());
    let looks = fake.looks();
    let second = 1_797_689_600;
    let at = second * 1000;
    let anna = Watched::From("anna@example.com".into());
    fake.add(("Anna", "anna@example.com"), "early", "", at - 1);
    fake.add(("Anna", "Anna@Example.com"), "hers", "", at + 1);
    fake.add(("anna@example.com", "x@evil.example"), "not hers", "", at + 2);
    fake.add(("Me", EMAIL), "mine", "", at + 3);
    let time = Timestamp::from_millisecond(at + 4).unwrap().to_string();
    let from = json!({"emailAddress": {"name": "Bob", "address": "bob@example.com"}});
    fake.add_message(json!({"subject": "now", "importance": "high", "receivedDateTime": time, "from": from}));
    fake.add_message(json!({"subject": "me", "inferenceClassification": "focused", "receivedDateTime": time, "from": from}));
    let found = async |watches: &[Watch]| {
        let found = account.arrived(watches, second).await.unwrap();
        found.into_iter().map(|it| it.subject).collect::<Vec<_>>()
    };
    assert_eq!(found(&[watch(anna.clone(), at)]).await, ["hers"]);
    assert_eq!(found(&[watch(Watched::Important, at)]).await, ["now"]);
    assert_eq!(found(&[watch(Watched::Primary, at)]).await, ["me"]);
    assert_eq!(found(&[watch(Watched::Social, at)]).await, Vec::<String>::new());
    assert_eq!(fake.looks(), looks + 4);
    assert_eq!(found(&[watch(anna, at), watch(Watched::Important, at), watch(Watched::Primary, at)]).await.len(), 3);
    assert_eq!(fake.looks(), looks + 5);
    assert!(fake.searches().is_empty());
}

#[tokio::test]
async fn a_letter_goes_out_as_the_draft_and_at_most_once() {
    let (fake, _, drawer) = world().await;
    let account = account(&fake, &drawer, Access::Write).await;
    fake.add(("Ann", "ann@example.com"), "Lunch", "One?", 1_000);
    let letter = account.search("from:ann", 1).await.unwrap().remove(0);
    let to = ["ann@example.com", "bob@example.com"].map(String::from);
    let reply = Draft::new(&to, "Re: Grüße", "Hi Ann,\n\n日本\n", Some(&letter)).unwrap();
    account.send(&reply).await.unwrap();
    let sent = fake.sent().remove(0);
    assert_eq!((&sent.to[..], &*sent.subject, &*sent.body), (&to[..], reply.subject(), reply.body()));
    assert_eq!((&*sent.headers["From"], &*sent.headers["In-Reply-To"]), (EMAIL, "<1@mail.example.com>"));
    for (sending, outcome) in [
        (Sending::Refuse, Err(Trouble::Refused)),
        (Sending::Break, Err(Trouble::NoAnswer)),
        (Sending::Drop, Err(Trouble::NoAnswer)),
    ] {
        fake.sending(sending);
        let before = fake.sent().len();
        assert_eq!(account.send(&draft()).await, outcome);
        assert_eq!(fake.sent().len(), before + 1);
    }
    fake.sending(Sending::Accept);
    fake.expire();
    let before = fake.sent().len();
    account.send(&draft()).await.unwrap();
    assert_eq!(fake.sent().len(), before + 1);
}

#[tokio::test]
async fn the_calendar_shows_days_and_times_as_they_are_here() {
    let (fake, _, drawer) = world().await;
    let account = account(&fake, &drawer, Access::Read).await;
    let person = |name: &str, address: &str| json!({"emailAddress": {"name": name, "address": address}});
    let guests: Vec<_> = (1..=7).map(|it| person(&format!("P{it}"), &format!("p{it}@example.com"))).collect();
    let day = json!({"isAllDay": true});
    fake.add_event(
        "Review\u{202e}\n(event)",
        &utc("2026-12-24T14:00:00"),
        &utc("2026-12-24T15:00:00"),
        json!({"location": {"displayName": "Room\n4"}, "organizer": guests[0], "attendees": [guests[0], person("Me", EMAIL), guests[1]],
            "body": {"contentType": "text", "content": "Bring\r\nnotes\u{200b}"}}),
    );
    fake.add_event("Away", "2026-12-23T00:00:00", "2026-12-26T00:00:00", day.clone());
    fake.add_event("Before", "2026-12-23T00:00:00", "2026-12-24T00:00:00", day.clone());
    fake.add_event("After", "2026-12-25T00:00:00", "2026-12-26T00:00:00", day);
    fake.add_event("Off", &utc("2026-12-24T16:00:00"), &utc("2026-12-24T17:00:00"), json!({"isCancelled": true}));
    fake.add_event(
        "Big",
        &utc("2026-12-24T18:00:00"),
        &utc("2026-12-24T19:00:00"),
        json!({"attendees": guests, "location": null, "body": null}),
    );
    let agenda = account.agenda(days("2026-12-24")).await.unwrap();
    let titles: Vec<_> = agenda.events.iter().map(|(event, _)| &*event.title).collect();
    assert_eq!(titles, ["Away", "Review (event)", "Big"]);
    let [(away, _), (review, notes), (big, _)] = &agenda.events[..] else { unreachable!() };
    assert_eq!((&*away.start, &*away.end, away.is_all_day), ("2026-12-23", "2026-12-25", true));
    assert!(review.start.starts_with("2026-12-24T14:00:00") && review.start.parse::<Timestamp>().is_ok(), "{}", review.start);
    assert_eq!((&*review.place, &*review.who), ("Room 4", "P1 <p1@example.com>, P2 <p2@example.com>"));
    assert_eq!(notes, "Bring\nnotes");
    assert!(big.who.ends_with("<p5@example.com> and 2 more"), "{}", big.who);
    assert!(!agenda.has_more);

    for minute in 0..MOST_EVENTS {
        let time = utc(&format!("2027-01-02T{:02}:{:02}:00", minute / 60, minute % 60));
        fake.add_event("More", &time, &utc("2027-01-02T20:00:00"), json!({}));
    }
    assert!(!account.agenda(days("2027-01-02")).await.unwrap().has_more);
    fake.add_event("Last", &utc("2027-01-02T10:00:00"), &utc("2027-01-02T20:00:00"), json!({}));
    let agenda = account.agenda(days("2027-01-01 to 2027-01-03")).await.unwrap();
    assert_eq!((agenda.events.len(), agenda.has_more), (MOST_EVENTS, true));
}

#[tokio::test]
async fn what_is_added_is_exactly_the_event() {
    let (fake, _, drawer) = world().await;
    let account = account(&fake, &drawer, Access::Write).await;
    let event = lunch();
    account.add(&event).await.unwrap();
    let mut added = fake.added().remove(0);
    let zone = jiff::tz::TimeZone::system().iana_name().map(String::from);
    let id = added.as_object_mut().unwrap().remove("transactionId").unwrap();
    assert!(Uuid::try_parse(id.as_str().unwrap()).is_ok());
    if let Some(zone) = &zone {
        let expected = json!({
            "subject": "Lunch",
            "start": {"dateTime": "2026-12-24T14:00:00", "timeZone": zone},
            "end": {"dateTime": "2026-12-24T15:30:00", "timeZone": zone},
            "isAllDay": false,
            "attendees": [{"emailAddress": {"address": "ann@example.com"}, "type": "required"}],
            "body": {"contentType": "text", "content": "Bring hats"},
            "location": {"displayName": "Canal"},
        });
        assert_eq!(added, expected);

        // The same moment, for a Microsoft that doesn't know this computer's name for the time zone.
        if zone != "UTC" {
            fake.not_knowing(zone);
            account.add(&event).await.unwrap();
            let again = fake.added().remove(2);
            assert_eq!(again["start"], json!({"dateTime": utc("2026-12-24T14:00:00"), "timeZone": "UTC"}));
            assert_eq!(again["transactionId"], id);
        }
    }

    let (fake, _, drawer) = world().await;
    let account = self::account(&fake, &drawer, Access::Write).await;
    let trip = NewEvent::new("2026-12-24 to 2026-12-26", "Trip", "", &[], "").unwrap();
    account.add(&trip).await.unwrap();
    let added = fake.added().remove(0);
    let time = |it: &Value| it["dateTime"].as_str().unwrap().to_owned();
    assert_eq!((time(&added["start"]), time(&added["end"])), ("2026-12-24T00:00:00".into(), "2026-12-27T00:00:00".into()));
    assert_eq!((&added["isAllDay"], &added["attendees"], added.get("location")), (&json!(true), &json!([]), None));

    for sending in [Sending::Break, Sending::Drop] {
        fake.sending(sending);
        let before = fake.added().len();
        assert_eq!(account.add(&trip).await, Err(Trouble::NoAnswer));
        assert_eq!(fake.added().len(), before + 1);
    }
}

#[tokio::test]
async fn nothing_private_shows_in_a_log() {
    let (fake, _, drawer) = world().await;
    let sign_in = SignIn::begin(fake.microsoft(), drawer.clone(), CLIENT.into(), Access::Read).await.unwrap();
    let account = account(&fake, &drawer, Access::Write).await;
    fake.add(("Ann", "ann@example.com"), "private", "private", 1);
    fake.add_event("private", &utc("2026-12-24T14:00:00"), &utc("2026-12-24T15:00:00"), json!({}));
    let letters = account.search("a:b", 1).await.unwrap();
    let agenda = account.agenda(days("2026-12-24")).await.unwrap();
    let log = format!("{sign_in:?} {account:?} {drawer:?} {letters:?} {agenda:?} {:?} {:?}", agenda.events[0].0, lunch());
    for secret in ["fake", "example", "private", "1111", "Lunch"] {
        assert!(!log.contains(secret), "{log}");
    }
}
