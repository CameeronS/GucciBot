//! What a home does with a device that another version of GucciBot, or somebody else, made: and a device with such a home.

mod help;

use std::time::Duration;

use guccibot_homes::{
    link::{Device, Frame, Home, HomeRecord, HomeSetup, Keys, KnownHome, Link, Listen, Me, Platform, join},
    *,
};
use help::*;
use serde_json::{Value, json};
use tokio::time::sleep;

/// A device that says whatever the test wants.
struct Raw {
    link: Link,
    who: (Keys, Me, KnownHome),
    _device: Device,
}

impl Raw {
    async fn join(host: &TestHost) -> Self {
        let (keys, me) = (Keys::new(), Me { name: "Stranger".into(), platform: Platform::Linux });
        let ticket = host.link().await.parse().unwrap();
        let known = soon(join(&keys, &me, &ticket, None)).await.unwrap();
        Self::start((keys, me, known)).await
    }

    async fn start(who: (Keys, Me, KnownHome)) -> Self {
        let (keys, me, known) = who.clone();
        let device = Device::start(keys, me, known, |_: &KnownHome| Ok(()));
        Self { link: soon(device.next()).await.unwrap(), who, _device: device }
    }

    async fn say(&self, word: Value) {
        self.link.send(Frame::Json(word)).await.unwrap();
    }

    /// Says hello as this run of the app, and returns the home's ledger for it.
    async fn hello_from(&self, run: u64) -> u64 {
        self.say(json!({"hello": {"version": 1, "app": "0.9.9", "name": "Stranger", "platform": "linux", "run": run}})).await;
        let welcome = self.hear("welcome").await;
        assert_eq!(welcome, json!({"version": 1, "home": "Mac mini", "ledger": welcome["ledger"]}));
        welcome["ledger"].as_u64().unwrap()
    }

    async fn hello(&self) -> u64 {
        self.hello_from(5).await
    }

    /// The next frame of this kind.
    async fn hear(&self, kind: &str) -> Value {
        soon(async {
            loop {
                if let Some(Frame::Json(word)) = self.link.receive().await
                    && let Some(said) = word.get(kind)
                {
                    return said.clone();
                }
            }
        })
        .await
    }

    async fn ask(&self, word: Value) -> Value {
        let id = [&word["act"]["id"], &word["ask"]["id"]].into_iter().find(|id| !id.is_null()).unwrap().clone();
        self.say(word).await;
        loop {
            let answer = self.hear("answer").await;
            if answer["id"] == id {
                return answer;
            }
        }
    }
}

#[tokio::test]
async fn only_what_is_on_the_list_gets_to_the_bots() {
    let host = TestHost::start(on_loopback(), None).await;
    let raw = Raw::join(&host).await;
    raw.hello().await;
    let mut id = 0;
    let mut next = || {
        id += 1;
        id
    };
    let asks = TABLE.iter().filter(|(_, way)| !matches!(way, Way::Ask(_) | Way::Bytes | Way::Host)).map(|(name, _)| *name);
    for what in asks.chain(["", "../notes", "view()", "Bot_notes"]) {
        let answer = raw.ask(json!({"ask": {"id": next(), "what": what, "with": {}}})).await;
        assert!(answer["problem"].is_string(), "{what}: {answer}");
    }
    for (name, _) in TABLE.iter().filter(|(_, way)| !matches!(way, Way::Act(_))) {
        let answer = raw.ask(json!({"act": {"id": next(), "with": {"do": name}}})).await;
        assert!(answer["problem"].is_string(), "{name}: {answer}");
    }
    let whole = raw.ask(json!({"ask": {"id": next(), "what": "notion_connect", "with": {"mode": "whole"}}})).await;
    assert!(whole["problem"].as_str().unwrap().contains("Open GucciBot there"));
    raw.link
        .send(Frame::Bytes { id: next(), what: json!({"what": "usage", "name": "a"}).to_string(), data: vec![1] })
        .await
        .unwrap();
    assert!(raw.hear("answer").await["problem"].is_string());
    assert_eq!(host.bots.done(), [] as [Value; 0]);
}

#[tokio::test]
async fn nonsense_does_no_harm() {
    let host = TestHost::start(on_loopback(), None).await;
    let raw = Raw::join(&host).await;
    // Even before it said hello.
    raw.say(json!({"act": {"id": 1, "with": {"do": "submit", "text": "too early"}}})).await;
    let nonsense = [
        json!(null),
        json!([]),
        json!("hello"),
        json!({"hello": "you"}),
        json!({"hello": {"version": "1"}}),
        json!({"act": {"do": "submit"}}),
        json!({"act": {"id": -1, "with": 7}}),
        json!({"ask": {"id": 2}}),
        json!({"saw": u64::MAX}),
        json!({"saw": "all"}),
        json!({"view": {"rev": 1, "all": {}}}),
        json!("again"),
    ];
    for word in nonsense {
        raw.say(word).await;
    }
    raw.link.send(Frame::Bytes { id: 3, what: "not json".into(), data: vec![0; 1000] }).await.unwrap();
    raw.hello().await;
    for act in [json!(null), json!([]), json!({}), json!({"do": 7}), json!({"do": "submit "})] {
        assert!(raw.ask(json!({"act": {"id": 10, "with": act}})).await["problem"].is_string());
    }
    assert_eq!(host.bots.done(), [] as [Value; 0]);
    let answer = raw.ask(json!({"ask": {"id": 20, "what": "bot_notes", "with": {"bot": "max"}}})).await;
    assert_eq!(answer["ok"]["of"], "max");
    // The home and its other devices go on.
    let device = TestHomes::joined("Test PC", &host).await;
    device.done("bot_notes", json!({})).await;
}

#[tokio::test]
async fn the_same_act_is_done_once() {
    let host = TestHost::start(on_loopback(), None).await;
    let raw = Raw::join(&host).await;
    raw.hello().await;
    let act = json!({"act": {"id": 1, "with": {"do": "submit", "text": "once"}}});
    for _ in 0..3 {
        assert_eq!(raw.ask(act.clone()).await, json!({"id": 1, "ok": null}));
    }
    assert_eq!(host.bots.count("submit"), 1);
}

/// Its app started anew, and counts what it wants from 1 again. What the last run said is still on its way on a slow link.
#[tokio::test]
async fn what_the_last_run_of_an_app_says_late_isnt_done_for_the_next() {
    let address = free_address().await;
    let wire = Wire::to(address).await;
    let host = TestHost::start(Listen::At { address, told: vec![wire.address] }, None).await;
    let before = Raw::join(&host).await;
    before.hello().await;
    wire.delay(Duration::from_millis(400));
    before.say(json!({"act": {"id": 8, "with": {"do": "submit", "text": "late"}}})).await;
    before.say(json!({"voice": {"talk": 1, "n": 0, "with": null}})).await;

    let (keys, me, mut known) = before.who.clone();
    known.card.addresses = vec![address];
    let after = Raw::start((keys, me, known)).await;
    after.hello_from(6).await;
    assert_eq!(host.bots.count("submit"), 0, "it isn't here yet");
    sleep(Duration::from_millis(600)).await;
    let answer = after.ask(json!({"act": {"id": 1, "with": {"do": "submit", "text": "new"}}})).await;
    assert_eq!(answer, json!({"id": 1, "ok": null}));
    assert_eq!(host.bots.done(), [json!({"do": "submit", "text": "new"})]);
    assert!(!host.bots.has_talk(), "and it doesn't talk for the next one either");
}

#[tokio::test]
async fn a_device_that_doesnt_say_what_it_has_gets_only_a_few_views() {
    let host = TestHost::start(on_loopback(), None).await;
    let raw = Raw::join(&host).await;
    raw.hello().await;
    for n in 0..20 {
        host.bots.show("n", json!(n));
        sleep(Duration::from_millis(40)).await;
    }
    // One that's looked at again without a change isn't sent.
    let mut views = host.bots.views();
    views.dedup();
    assert!(views.len() <= 4, "{}", views.len());
    raw.say(json!("again")).await;
    loop {
        if let Some(all) = raw.hear("view").await.get("all")
            && all["n"] == 19
        {
            break;
        }
    }
}

// MARK: Too much

/// Such a device can also just be slow. All it asked for is there once it takes it.
#[tokio::test(flavor = "multi_thread")]
async fn a_device_that_takes_nothing_only_holds_up_itself() {
    let host = TestHost::start(on_loopback(), None).await;
    let raw = Raw::join(&host).await;
    raw.hello().await;
    host.bots.give("image", "big", &vec![7; 8_000_000]);
    for id in 1..=20 {
        raw.say(json!({"ask": {"id": id, "what": "image", "with": {"id": "big"}}})).await;
    }
    sleep(Duration::from_secs(2)).await;
    let asked = host.bots.count("image");
    assert!((1..10).contains(&asked), "the home had {asked} pictures ready for it");
    let device = TestHomes::joined("Test PC", &host).await;
    device.done("bot_notes", json!({})).await;

    // It goes on when the device takes some.
    let mut got = 0;
    while got < 3 {
        if let Some(Frame::Bytes { id, data, .. }) = soon(raw.link.receive()).await {
            got += 1;
            assert_eq!((id, data.len()), (got, 8_000_000));
        }
    }
    eventually(|| host.bots.count("image") > asked).await;
}

/// What still waited for it is gone too.
#[tokio::test(flavor = "multi_thread")]
async fn a_device_that_is_lost_while_much_waits_for_it_leaves_its_seat() {
    let address = free_address().await;
    let wire = Wire::to(address).await;
    let host = TestHost::start(Listen::At { address, told: vec![wire.address] }, None).await;
    let raw = Raw::join(&host).await;
    raw.hello().await;
    host.bots.give("image", "big", &vec![7; 15_000_000]);
    for id in 1..=9 {
        raw.say(json!({"ask": {"id": id, "what": "image", "with": {"id": "big"}}})).await;
    }
    sleep(Duration::from_secs(1)).await;
    assert!(host.bots.count("image") < 9, "the home waits until the device takes some");
    assert_eq!(host.bots.who().len(), 1);
    wire.turn(Mood::Broken);
    eventually(|| host.bots.who().is_empty()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_is_heard_on_a_better_link_while_the_last_one_is_stuck() {
    let host = TestHost::start(on_loopback(), None).await;
    let stuck = Raw::join(&host).await;
    let ledger = stuck.hello().await;
    host.bots.give("image", "big", &vec![7; 15_000_000]);
    for id in 1..=9 {
        stuck.say(json!({"ask": {"id": id, "what": "image", "with": {"id": "big"}}})).await;
    }
    sleep(Duration::from_secs(1)).await;
    assert!(host.bots.count("image") < 9);
    assert_eq!(Raw::start(stuck.who.clone()).await.hello().await, ledger, "it still knows what was asked");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_has_only_so_much_going_on_at_once() {
    let host = TestHost::start(on_loopback(), None).await;
    let raw = Raw::join(&host).await;
    raw.hello().await;
    let value = "a".repeat(12_000_000);
    for id in 1..=6 {
        raw.say(json!({"ask": {"id": id, "what": "save_secret", "with": {"value": value}}})).await;
    }
    for id in [5, 6] {
        assert_eq!(raw.hear("answer").await, json!({"id": id, "ok": null, "problem": TOO_MUCH}));
    }
    assert_eq!(host.bots.count("save_secret"), 4);
    host.bots.open_gate();
    for _ in 1..=4 {
        assert_eq!(raw.hear("answer").await["ok"], "done");
    }
    assert_eq!(raw.ask(json!({"ask": {"id": 7, "what": "save_secret", "with": {"value": value}}})).await["ok"], "done");
}

/// What the bots haven't got to yet counts too, however small it is.
#[tokio::test]
async fn bots_that_are_busy_dont_collect_what_a_device_wants() {
    let host = TestHost::start(on_loopback(), None).await;
    let raw = Raw::join(&host).await;
    raw.hello().await;
    for id in 1..=70 {
        raw.say(json!({"act": {"id": id, "with": {"do": "resumeQueue", "bot": "first"}}})).await;
    }
    for id in 65..=70 {
        assert_eq!(raw.hear("answer").await, json!({"id": id, "ok": null, "problem": TOO_MUCH}));
    }
    host.bots.open_gate();
    for _ in 1..=64 {
        assert_eq!(raw.hear("answer").await["problem"], Value::Null);
    }
}

// MARK: Talking

#[tokio::test]
async fn a_talk_with_something_missing_is_over() {
    let host = TestHost::start(on_loopback(), None).await;
    let raw = Raw::join(&host).await;
    raw.hello().await;
    let say = async |talk: u64, n: u64, with: Value| raw.say(json!({"voice": {"talk": talk, "n": n, "with": with}})).await;
    // It never began.
    say(1, 3, json!("who?")).await;
    assert_eq!(raw.hear("over").await, 1);
    say(2, 0, Value::Null).await;
    assert_eq!(raw.hear("voice").await, json!({"talk": 2, "n": 0, "with": null}));
    say(2, 1, json!("a")).await;
    say(2, 1, json!("a")).await;
    say(1, 0, json!("late")).await;
    host.bots.talk().until(&json!(["begins", "a"])).await;
    // The one before this can't come any more, as there's no other line.
    say(2, 3, json!("c")).await;
    assert_eq!(raw.hear("over").await, 2);
    host.bots.talk().until(&json!(["begins", "a", "ends"])).await;

    // A new one takes the place of the last, and the device can end it.
    say(3, 0, Value::Null).await;
    say(4, 0, json!("b")).await;
    host.bots.talk().until(&json!(["begins", "a", "ends", "begins", "ends", "begins", "b"])).await;
    raw.say(json!({"over": 3})).await;
    raw.say(json!({"over": 4})).await;
    host.bots.talk().until(&json!(["begins", "a", "ends", "begins", "ends", "begins", "b", "ends"])).await;

    // The bots don't take this one, so nothing after it counts.
    say(5, 0, Value::Null).await;
    say(5, 1, TOO_MANY_WORDS.into()).await;
    assert_eq!(raw.hear("over").await, 5);
}

#[tokio::test]
async fn a_device_begins_again_when_the_home_lost_the_talk() {
    let sound = Spoken::default();
    let device = TestHomes::with_sound("Test PC", sound.clone());
    let setup = HomeSetup {
        keys: Keys::new(),
        name: "Mac mini".into(),
        record: HomeRecord::default(),
        relay: None,
        listen: on_loopback(),
        save: Box::new(|_| Ok(())),
    };
    let home = Home::start(setup).await;
    let code = home.invite().await.unwrap().link;
    device.done("join_home", json!({"code": code})).await;
    let state = device.until(|homes| homes["joining"]["is"] == "joined").await;
    let link = soon(home.next()).await.unwrap();
    device.done("use_home", json!({"id": state["joining"]["id"]})).await;
    let say = async |word: Value| link.send(Frame::Json(word)).await.unwrap();
    let hear = async |kind: &str| {
        soon(async {
            loop {
                if let Some(Frame::Json(word)) = link.receive().await
                    && let Some(said) = word.get(kind)
                {
                    return said.clone();
                }
            }
        })
        .await
    };
    say(json!({"welcome": {"version": 1, "home": "Mac mini"}})).await;
    say(json!({"view": {"rev": 1, "all": {}}})).await;
    assert_eq!(hear("voice").await, json!({"talk": 1, "n": 0, "with": null}));
    // Nobody knows yet whether the bots listen.
    let talk = device.act(json!({"do": "talk"})).await;
    assert_eq!(talk, Err("Your bots can’t hear this device yet. Try again in a moment.".into()));
    say(json!({"voice": {"talk": 1, "n": 0}})).await;
    say(json!({"voice": {"talk": 1, "n": 1, "with": "hi"}})).await;
    say(json!({"voice": {"talk": 9, "n": 0, "with": "another"}})).await;
    say(json!({"voice": "nonsense"})).await;
    sound.until(&json!(["begins", "hi"])).await;
    say(json!({"over": 1})).await;
    assert_eq!(hear("voice").await, json!({"talk": 2, "n": 0, "with": null}));
    // Here it's the home's words that have a gap.
    say(json!({"voice": {"talk": 2, "n": 2, "with": "lost one"}})).await;
    assert_eq!(hear("over").await, 2);
    assert_eq!(hear("voice").await, json!({"talk": 3, "n": 0, "with": null}));
    sound.until(&json!(["begins", "hi", "ends", "begins", "ends", "begins"])).await;
}

// MARK: Versions

#[tokio::test]
async fn a_home_says_its_version_to_an_older_or_newer_device() {
    let host = TestHost::start(on_loopback(), None).await;
    let raw = Raw::join(&host).await;
    raw.say(json!({"hello": {"version": 2, "somethingNew": true}})).await;
    assert_eq!(raw.hear("welcome").await["version"], 1);
    assert!(host.bots.who().is_empty(), "it has no seat");
}

#[tokio::test]
async fn says_which_side_to_update() {
    for (version, fix, side) in [(2, "updateHere", "on this device"), (0, "updateHome", "Update GucciBot there")] {
        let device = TestHomes::start("Test PC");
        let setup = HomeSetup {
            keys: Keys::new(),
            name: "Mac mini".into(),
            record: HomeRecord::default(),
            relay: None,
            listen: on_loopback(),
            save: Box::new(|_| Ok(())),
        };
        let home = Home::start(setup).await;
        let link = home.invite().await.unwrap().link;
        device.done("join_home", json!({"code": link})).await;
        let state = device.until(|homes| homes["joining"]["is"] == "joined").await;
        device.done("use_home", json!({"id": state["joining"]["id"]})).await;
        let link = soon(home.next()).await.unwrap();
        // The home's welcome, in words that this version doesn't know.
        link.send(Frame::Json(json!({"welcome": {"version": version, "house": 7}}))).await.unwrap();
        let standing = device.until_standing("refused").await["list"][0]["standing"].clone();
        assert_eq!(standing["fix"], fix);
        let why = standing["why"].as_str().unwrap();
        assert!(why.starts_with("Mac mini has a") && why.contains(side), "{why}");
        assert_eq!(device.act(json!({"do": "submit"})).await, Err(why.into()));
        assert_eq!(device.homes.view(), None);

        // After the update it works, without anyone doing something on the device.
        link.send(Frame::Json(json!({"welcome": {"version": 1, "home": "Mac mini"}}))).await.unwrap();
        link.send(Frame::Json(json!({"view": {"rev": 1, "all": {"bots": []}}}))).await.unwrap();
        device.until_connected().await;
    }
}

#[tokio::test]
async fn a_view_that_doesnt_fit_is_asked_for_again() {
    let device = TestHomes::start("Test PC");
    let (keys, listen) = (Keys::new(), on_loopback());
    let setup = HomeSetup {
        keys,
        name: "Mac mini".into(),
        record: HomeRecord::default(),
        relay: None,
        listen,
        save: Box::new(|_| Ok(())),
    };
    let home = Home::start(setup).await;
    let code = home.invite().await.unwrap().link;
    device.done("join_home", json!({"code": code})).await;
    let state = device.until(|homes| homes["joining"]["is"] == "joined").await;
    let link = soon(home.next()).await.unwrap();
    device.done("use_home", json!({"id": state["joining"]["id"]})).await;
    let say = async |word: Value| link.send(Frame::Json(word)).await.unwrap();
    say(json!({"welcome": {"version": 1, "home": "Mac mini"}})).await;
    say(json!({"view": {"rev": 1, "all": {"n": 1}}})).await;
    // The second was lost, and so nothing fits any more until all of it comes.
    for rev in [3, 4] {
        say(json!({"view": {"rev": rev, "from": rev - 1, "patch": [{"op": "replace", "path": "/n", "value": rev}]}})).await;
    }
    soon(async { while link.receive().await != Some(Frame::Json(json!("again"))) {} }).await;
    assert_eq!(*device.homes.view().unwrap(), json!({"n": 1}));
    say(json!({"view": {"rev": 1, "all": {"n": 5}}})).await;
    device.until_view(|view| view["n"] == 5).await;
}
