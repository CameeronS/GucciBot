//! What a home does with a device that another version of GucciBot, or somebody else, made: and a device with such a home.

mod help;

use std::time::Duration;

use guccibot_homes::{
    link::{Device, Frame, Home, HomeRecord, HomeSetup, Keys, KnownHome, Link, Me, Platform, join},
    *,
};
use help::*;
use serde_json::{Value, json};
use tokio::time::sleep;

/// A device that says whatever the test wants.
struct Raw {
    link: Link,
    _device: Device,
}

impl Raw {
    async fn join(host: &TestHost) -> Self {
        let (keys, me) = (Keys::new(), Me { name: "Stranger".into(), platform: Platform::Linux });
        let ticket = host.link().await.parse().unwrap();
        let known = soon(join(&keys, &me, &ticket, None)).await.unwrap();
        let device = Device::start(keys, me, known, |_: &KnownHome| Ok(()));
        Self { link: soon(device.next()).await.unwrap(), _device: device }
    }

    async fn say(&self, word: Value) {
        self.link.send(Frame::Json(word)).await.unwrap();
    }

    async fn hello(&self) {
        self.say(json!({"hello": {"version": 1, "app": "0.9.9", "name": "Stranger", "platform": "linux", "run": 5}})).await;
        let welcome = self.hear("welcome").await;
        assert_eq!(welcome, json!({"version": 1, "home": "Mac mini", "knows": false}));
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
