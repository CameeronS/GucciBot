//! A home and its devices, for real, on this computer.

mod help;

use std::time::Duration;

use futures_util::{FutureExt, future::BoxFuture};
use guccibot_homes::{
    link::{Listen, Platform},
    *,
};
use help::*;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    time::{Instant, sleep},
};

/// A home that devices reach by way of a wire, which can be broken.
async fn behind_a_wire() -> (TestHost, Wire, Listen) {
    let address = free_address().await;
    let wire = Wire::to(address).await;
    let listen = Listen::At { address, told: vec![wire.address] };
    (TestHost::start(listen.clone(), None).await, wire, listen)
}

// MARK: Joining

#[tokio::test]
async fn joins_and_sees_the_bots() {
    let host = TestHost::start(on_loopback(), None).await;
    let device = TestHomes::start("Test PC");
    let nothing =
        json!({"current": null, "list": [], "here": null, "joining": null, "offered": null, "account": null, "asks": []});
    assert_eq!(device.state(), nothing);
    assert_eq!(device.done("view", json!({})).await, Value::Null);
    assert_eq!(device.act(json!({"do": "submit"})).await, Err("This device hasn’t joined a home yet.".into()));

    device.join(&host).await;
    let state = device.until(|homes| homes["list"][0]["devices"][0]["isOn"] == true).await;
    let id = host.id();
    assert_eq!(state["current"], *id);
    assert_eq!(state["joining"], json!({"is": "joined", "id": id}));
    let home = &state["list"][0];
    assert_eq!(home["name"], "Mac mini");
    assert_eq!(home["kind"], json!(Platform::here()));
    assert_eq!(home["standing"], json!({"is": "connected", "route": "local"}));
    assert_eq!(home["devices"][0]["name"], "Test PC");
    assert_eq!(device.done("view", json!({})).await, json!({"bots": ["max", "ada"]}));

    // The view is told before the page hears that it's connected.
    let told = device.told.lock().unwrap().clone();
    let view = told.iter().position(|told| matches!(told, Told::View(_))).unwrap();
    let is_connected = |told: &Told| matches!(told, Told::Homes(homes) if homes["current"] == *id && homes["list"][0]["standing"]["is"] == "connected");
    assert!(view < told.iter().position(is_connected).unwrap());
    assert!(
        matches!(told.iter().find(|told| matches!(told, Told::Homes(homes) if !homes["joining"].is_null())), Some(Told::Homes(homes)) if homes["joining"]["is"] == "asking")
    );
}

#[tokio::test]
async fn a_wrong_code_says_why_each_time() {
    let device = TestHomes::start("Test PC");
    for code in ["nonsense", "nonsense", "7KQ4-M2XP"] {
        device.done("join_home", json!({"code": code})).await;
        let why = device.until(|homes| homes["joining"]["is"] == "failed").await["joining"]["why"].clone();
        let why = why.as_str().unwrap();
        assert!(why.ends_with('.') && !why.to_lowercase().contains("relay"), "{why}");
        assert_eq!(why.contains("copy the link there and paste it here"), code != "nonsense", "{why}");
    }
    let told = device.told.lock().unwrap().clone();
    let tries = told.iter().filter_map(|told| if let Told::Homes(homes) = told { homes["joining"]["is"].as_str() } else { None });
    assert_eq!(tries.collect::<Vec<_>>(), ["asking", "failed"].repeat(3));
}

#[tokio::test]
async fn a_link_from_outside_only_fills_the_field() {
    let host = TestHost::start(on_loopback(), None).await;
    let device = TestHomes::start("Test PC");
    let link = host.link().await;
    assert!(!device.homes.offer("https://example.com"));
    assert!(!device.homes.offer("7KQ4-M2XP"));
    assert!(device.homes.offer(&link));
    let offered = device.state()["offered"].as_str().unwrap().to_string();
    sleep(Duration::from_millis(300)).await;
    assert_eq!(device.state()["joining"], Value::Null);
    assert_eq!(host.host.here().borrow().devices, []);
    device.done("join_home", json!({"code": offered})).await;
    let state = device.until(|homes| homes["joining"]["is"] == "joined").await;
    assert_eq!(state["offered"], Value::Null);
}

#[tokio::test]
async fn goes_between_this_computer_and_another_home() {
    let (own, other) = (TestHost::start(on_loopback(), None).await, TestHost::start(on_loopback(), None).await);
    let device = TestHomes::with("", Some(own.host.clone()), None, HomesFile::default(), HomesSecrets::default());
    assert_eq!(device.homes.current(), Current::This);
    assert_eq!((&device.state()["current"], &device.state()["here"]["id"]), (&json!("this"), &json!(own.id())));

    // Its own code doesn't make it a device of itself.
    device.done("join_home", json!({"code": own.link().await})).await;
    let failed = device.until(|homes| homes["joining"]["is"] == "failed").await;
    assert_eq!(failed["joining"]["why"], "That’s the code of this computer. Enter it on another device.");
    assert_eq!((&failed["list"], &failed["here"]["devices"]), (&json!([]), &json!([])));

    device.join(&other).await;
    assert!(matches!(device.homes.current(), Current::Home(_)));
    let before = device.told.lock().unwrap().len();
    device.done("use_home", json!({"id": "this"})).await;
    assert_eq!((device.homes.current(), device.homes.view()), (Current::This, None));
    within(SOON, async {
        while !other.bots.who().is_empty() {
            sleep(Duration::from_millis(5)).await
        }
    })
    .await;
    // It stays connected all along, so that the way back is quick.
    for told in &device.told.lock().unwrap()[before..] {
        let Told::Homes(homes) = told else { continue };
        assert_eq!(homes["list"][0]["standing"]["is"], "connected");
    }
    device.done("use_home", json!({"id": other.id()})).await;
    device.until_connected().await;
    assert!(device.homes.view().is_some());

    device.done("rename_here", json!({"name": " Studio "})).await;
    assert_eq!(device.state()["here"]["name"], "Studio");
    device.until(|homes| homes["list"][0]["devices"][0]["name"] == "Studio").await;

    device.done("forget_home", json!({"id": other.id()})).await;
    assert_eq!((&device.state()["current"], &device.state()["list"]), (&json!("this"), &json!([])));
    assert_eq!(*device.file.lock().unwrap(), HomesFile::default());
    assert!(device.command("use_home", json!({"id": other.id()})).await.is_err());
}

/// The first bot has the same id in every home, so the wrong one would do it.
#[tokio::test]
async fn what_the_user_did_in_one_home_never_goes_to_another() {
    let (one, two) = (TestHost::start(on_loopback(), None).await, TestHost::start(on_loopback(), None).await);
    let device = TestHomes::joined("Test PC", &one).await;
    device.join(&two).await;
    let submit = |at: &str| json!({"at": at, "act": {"do": "submit", "text": "Hello"}});
    let notes = |at: &str| json!({"at": at, "bot": "first"});
    let picture = |at: &str| device.homes.give("paste_image", json!({"at": at}), File::new("soup.png", vec![1]));
    let elsewhere = Err("You just went to other bots. Try again.".into());
    for at in [one.id(), "this".into()] {
        assert_eq!(device.command("act", submit(&at)).await, elsewhere);
        assert_eq!(device.command("bot_notes", notes(&at)).await, elsewhere);
        assert_eq!(soon(picture(&at)).await, elsewhere);
    }
    device.done("act", submit(&two.id())).await;
    device.done("bot_notes", notes(&two.id())).await;
    soon(picture(&two.id())).await.unwrap();
    // It goes to the home it was meant for, also when the user leaves right after.
    let last = device.homes.command("act", submit(&two.id()));
    device.done("use_home", json!({"id": one.id()})).await;
    assert_eq!(soon(last).await, Ok(Value::Null));
    assert_eq!((one.bots.count("submit"), one.bots.count("bot_notes"), one.bots.count("paste_image")), (0, 0, 0));
    assert_eq!((two.bots.count("submit"), two.bots.count("bot_notes"), two.bots.count("paste_image")), (2, 1, 1));
    // The home has no use for where it is.
    assert!(two.bots.done().iter().all(|done| done["with"]["at"].is_null() && done["at"].is_null()));
}

#[tokio::test]
async fn a_device_comes_back_after_a_restart() {
    let host = TestHost::start(on_loopback(), None).await;
    let device = TestHomes::joined("Test PC", &host).await.restart();
    assert_eq!(device.standing()["is"], "connecting");
    device.until_connected().await;
    assert!(device.homes.view().is_some());
}

#[tokio::test]
async fn sharing_ends_and_begins_again() {
    let own = TestHost::start(on_loopback(), None).await;
    let app = TestHomes::with("", Some(own.host.clone()), None, HomesFile::default(), HomesSecrets::default());
    let device = TestHomes::joined("Test PC", &own).await;
    app.done("share_here", json!({"on": false})).await;
    assert_eq!(app.state()["here"]["isShared"], false);
    assert_eq!(app.state()["here"]["devices"][0]["isOn"], false);
    assert!(!own.file.lock().unwrap().is_shared);
    device.until(|homes| homes["list"][0]["standing"]["is"] != "connected").await;
    assert!(app.command("invite_device", json!({})).await.is_err());
    app.done("share_here", json!({"on": true})).await;
    app.done("invite_device", json!({})).await;
    let invite = app.state()["here"]["invite"].clone();
    assert_eq!(invite["code"].as_str().unwrap().len(), 9);
    let link = invite["link"].as_str().unwrap();
    assert!(link.starts_with("guccibot://join/") && link.contains("at=127.0.0.1"), "{link}");
    app.done("cancel_invite", json!({})).await;
    app.until(|homes| homes["here"]["invite"].is_null()).await;
}

// MARK: Views

#[tokio::test]
async fn two_devices_have_views_of_their_own() {
    let host = TestHost::start(on_loopback(), None).await;
    let (pc, laptop) = tokio::join!(TestHomes::joined("Test PC", &host), async {
        // One code at a time.
        sleep(Duration::from_secs(1)).await;
        TestHomes::joined("Laptop", &host).await
    });
    pc.act(json!({"do": "type", "text": "from the pc"})).await.unwrap();
    laptop.act(json!({"do": "type", "text": "from the laptop"})).await.unwrap();
    pc.act(json!({"do": "submit", "text": "for all"})).await.unwrap();
    for (device, draft) in [(&pc, "from the pc"), (&laptop, "from the laptop")] {
        let view = device.until_view(|view| view["said"] == "for all" && view["draft"] == draft).await;
        assert_eq!(*view, json!({"bots": ["max", "ada"], "said": "for all", "draft": draft}));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn fast_changes_give_exactly_the_same_views() {
    let host = TestHost::start(on_loopback(), None).await;
    let device = TestHomes::joined("Test PC", &host).await;
    let began = Instant::now();
    let bots = host.bots.clone();
    let mut lines: Vec<Value> = (0..200).map(|id| json!({"id": id, "text": "Hello", "images": []})).collect();
    for n in 0..3000_usize {
        match n % 7 {
            0 => lines.push(json!({"id": n + 200, "text": ""})),
            1 => drop(lines.remove(n % lines.len())),
            2 => lines.swap(0, n % 150),
            _ => {
                let last = lines.len() - 1;
                lines[last]["text"] = json!(format!("{}/~ü", "word ".repeat(n % 50)));
            }
        }
        bots.show("lines", json!(lines));
        if n % 5 == 0 {
            sleep(Duration::from_millis(1)).await;
        }
    }
    bots.show("last", json!(true));
    device.until_view(|view| view["last"] == true).await;
    let took = began.elapsed();
    let (sent, got) = (host.bots.views(), device.views());
    assert_eq!(**got.last().unwrap(), json!({"bots": ["max", "ada"], "lines": lines, "last": true}));
    let mut sent = sent.iter();
    for view in &got {
        assert!(sent.any(|one| *one == **view), "a view that the home never had, or out of order");
    }
    let most = took.as_millis() / 33 + 2;
    assert!((3..=most).contains(&(got.len() as u128)), "{} views in {took:?}", got.len());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_device_gets_the_newest_view_and_not_all_of_them() {
    let address = free_address().await;
    let slow = slow_wire(address, 1_000_000).await;
    let host = TestHost::start(Listen::At { address, told: vec![slow] }, None).await;
    let device = TestHomes::joined("Test PC", &host).await;
    let before = host.bots.views().len();
    let page = |n: u32| json!(format!("{n} ").repeat(300_000 / (n.to_string().len() + 1)));
    let mut n = 0;
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(4) {
        n += 1;
        host.bots.show("page", page(n));
        sleep(Duration::from_millis(10)).await;
    }
    host.bots.show("page", page(n));
    let last = page(n);
    let stopped = Instant::now();
    device.until_view(|view| view["page"] == last).await;
    let made = host.bots.views().len() - before;
    // About 13 fit through in that time. Without a limit there would be 120, and the last would take half a minute.
    assert!(made < 30, "{made} views of {n}");
    assert!(stopped.elapsed() < Duration::from_secs(5), "the last one took {:?}", stopped.elapsed());
}

/// Lets so many bytes through each second, each way.
async fn slow_wire(target: std::net::SocketAddr, speed: usize) -> std::net::SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut near, _)) = listener.accept().await {
            tokio::spawn(async move {
                let Ok(mut far) = tokio::net::TcpStream::connect(target).await else { return };
                let ((mut near_in, mut near_out), (mut far_in, mut far_out)) = (near.split(), far.split());
                let there = slowly(&mut near_in, &mut far_out, speed);
                let back = slowly(&mut far_in, &mut near_out, speed);
                tokio::select! { () = there => {}, () = back => {} }
            });
        }
    });
    address
}

async fn slowly(from: &mut (impl AsyncRead + Unpin), to: &mut (impl AsyncWrite + Unpin), speed: usize) {
    let mut bytes = vec![0; speed / 100];
    while let Ok(length @ 1..) = from.read(&mut bytes).await {
        if to.write_all(&bytes[..length]).await.is_err() {
            return;
        }
        sleep(Duration::from_secs_f64(length as f64 / speed as f64)).await;
    }
}

#[tokio::test]
async fn tells_what_happens_at_the_seat() {
    let host = TestHost::start(on_loopback(), None).await;
    let device = TestHomes::joined("Test PC", &host).await;
    let page = "https://example.com/".to_string();
    for bad in ["file:///etc/passwd", "javascript:alert(1)"] {
        host.bots.tell(&Change::Open(bad.into()));
    }
    let (open, copy) = (Change::Open(page.clone()), Change::Copy("a bundle".into()));
    [open, copy, Change::Front, Change::Alert].iter().for_each(|change| host.bots.tell(change));
    device.until_told(&Told::Alert).await;
    let told = device.told.lock().unwrap().clone();
    let seat: Vec<_> = told.into_iter().filter(|told| !matches!(told, Told::Homes(_) | Told::View(_))).collect();
    assert_eq!(seat, [Told::Open(page), Told::Copy("a bundle".into()), Told::Front, Told::Alert]);
}

// MARK: Acts, asks and files

#[tokio::test]
async fn acts_and_asks_have_an_answer() {
    let host = TestHost::start(on_loopback(), None).await;
    let device = TestHomes::joined("Test PC", &host).await;
    let acts: Vec<_> = (0..200).map(|n| device.act(json!({"do": "type", "text": n}))).collect();
    // They're sent in the order in which they were given.
    futures_util::future::join_all(acts).await.into_iter().for_each(|done| assert_eq!(done, Ok(Value::Null)));
    let typed: Vec<_> = host.bots.done().iter().filter(|done| done["do"] == "type").map(|done| done["text"].clone()).collect();
    assert_eq!(typed, (0..200).map(|n| json!(n)).collect::<Vec<_>>());

    assert_eq!(device.act(json!({"do": "delete"})).await, Err("Max can’t be deleted now.".into()));
    let notes = device.done("bot_notes", json!({"bot": "max"})).await;
    assert_eq!(notes, json!({"of": "max", "notes": ["Likes tea"]}));
    assert_eq!(device.command("vault_names", json!({})).await, Err("The secrets can’t be read.".into()));
    assert_eq!(device.command("round_skills", json!({})).await, Err("That didn’t work. Try again.".into()));
    assert!(device.command("no_such_thing", json!({})).await.is_err());
    assert!(device.command("connect", json!({})).await.is_err());
    assert!(device.act(json!({"do": "connect"})).await.unwrap_err().contains("Open GucciBot there"));
    assert_eq!(device.done("bot_notes", json!({"bot": "ada"})).await["of"], "ada");
}

#[tokio::test]
async fn pictures_go_both_ways_and_are_kept_while_they_show() {
    let host = TestHost::start(on_loopback(), None).await;
    let device = TestHomes::joined("Test PC", &host).await;
    let big: Vec<u8> = (0..10_000_000_u32).map(|n| (n % 251) as u8).collect();
    let file = File::new("/Users/ada/Desktop/cat.png", big.clone());
    let answer = within(SOON * 3, device.homes.give("paste_image", json!({"to": "max"}), file)).await;
    assert_eq!(answer, Ok(json!("cat.png")));
    let taken = host.bots.done().pop().unwrap();
    assert_eq!(taken, json!({"ask": "paste_image", "with": {"to": "max"}, "name": "cat.png", "size": 10_000_000}));

    device.until_view(|view| view["images"][0]["id"] == "cat.png").await;
    for _ in 0..3 {
        let picture = within(SOON * 3, device.homes.bytes("image", "cat.png")).await.unwrap();
        assert!(picture.kind == "image/png" && *picture.data == *big);
    }
    assert_eq!(host.bots.count("image"), 1);

    // A bot's icon has a number that goes up with each new one.
    for (number, data) in [(1, b"one"), (2, b"two")] {
        host.bots.give("icon", "max", data);
        host.bots.show("bots", json!([{"id": "max", "icon": number}]));
        device.until_view(|view| view["bots"][0]["icon"] == number).await;
        for _ in 0..2 {
            assert_eq!(&*device.homes.bytes("icon", "max").await.unwrap().data, data);
        }
        assert_eq!(host.bots.count("icon"), number);
    }
    host.bots.show("bots", json!([]));
    device.until_view(|view| view["bots"] == json!([])).await;
    device.homes.bytes("icon", "max").await.unwrap();
    assert_eq!(host.bots.count("icon"), 3);

    assert_eq!(device.homes.bytes("image", "gone").await.unwrap_err(), "That picture isn’t there any more.");
    let huge = File::new("huge.png", vec![0; 17_000_000]);
    assert!(device.homes.give("paste_image", json!({}), huge).await.unwrap_err().contains("too big"));
    assert!(device.homes.give("save_secret", json!({}), File::new("a", vec![])).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_too_long_to_send_says_so_at_once() {
    let (host, wire, _) = behind_a_wire().await;
    let device = TestHomes::joined("Test PC", &host).await;
    device.act(json!({"do": "type", "text": "Short"})).await.unwrap();
    let too_long = json!({"do": "type", "text": "word ".repeat(3_500_000)});
    let says = Err("That’s too long to send. Make it shorter and try again.".into());
    assert_eq!(device.act(too_long.clone()).await, says);
    assert_eq!(device.command("bot_notes", too_long.clone()).await, says);
    device.act(json!({"do": "submit", "text": "Another one"})).await.unwrap();
    assert_eq!((host.bots.count("type"), host.bots.count("submit"), host.bots.count("bot_notes")), (1, 1, 0));

    wire.turn(Mood::Broken);
    device.until(|homes| homes["list"][0]["standing"]["is"] != "connected").await;
    let began = Instant::now();
    assert_eq!(device.act(too_long).await, says);
    assert!(began.elapsed() < Duration::from_secs(3), "it doesn't wait for the home: {:?}", began.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_view_that_is_too_big_shows_what_fits() {
    let host = TestHost::start(on_loopback(), None).await;
    let device = TestHomes::joined("Test PC", &host).await;
    let line = |text: &str| json!({"text": text, "images": []});
    let (long, longer) = ("word ".repeat(1_900_000), "word ".repeat(2_000_000));
    host.bots.show("lines", json!([line("Hello"), line(&long), line(&longer)]));
    let view = device.until_view(|view| view["lines"][2].is_object()).await;
    let text = |n: usize| view["lines"][n]["text"].as_str().unwrap();
    assert_eq!(text(0), "Hello");
    for n in [1, 2] {
        assert!(text(n).starts_with("word word ") && text(n).len() > 10_000, "{}", text(n).len());
        assert!(text(n).ends_with("\n\n(The rest is too long to show on this device.)"));
    }
    // And it goes on from there.
    host.bots.show("lines", json!([line("Hello"), line(&long), line(&longer), line("What was that?")]));
    let next = device.until_view(|view| view["lines"][3]["text"] == "What was that?").await;
    assert_eq!(next["lines"][1], view["lines"][1]);
    host.bots.show("lines", json!([line("Hello"), line(&long)]));
    let whole = device.until_view(|view| view["lines"][2].is_null()).await;
    assert_eq!(whole["lines"][1]["text"], long);
}

#[tokio::test(flavor = "multi_thread")]
async fn fast_typing_on_a_slow_link_sends_the_last_edit_and_not_all_of_them() {
    let address = free_address().await;
    let slow = slow_wire(address, 2_000_000).await;
    let host = TestHost::start(Listen::At { address, told: vec![slow] }, None).await;
    let device = TestHomes::joined("Test PC", &host).await;
    let draft = |n: usize| format!("{}{n}", "word ".repeat(40_000));
    let does = |act: Value| device.homes.command("act", json!({"act": act}));
    let types = |n: usize| does(json!({"do": "type", "bot": "max", "text": draft(n)}));
    let mut all: Vec<_> = (0..100).map(types).collect();
    // What comes after an edit still finds it there.
    all.push(does(json!({"do": "rename", "id": "max", "name": "Maxim"})));
    all.extend((100..200).map(types));
    all.push(does(json!({"do": "submit", "bot": "max", "text": draft(200)})));
    // All of them would take 20 seconds.
    within(SOON, futures_util::future::join_all(all)).await.into_iter().for_each(|done| assert_eq!(done, Ok(Value::Null)));
    let done: Vec<_> = host.bots.done().iter().map(|act| (act["do"].clone(), act["text"].clone())).collect();
    assert!(done.len() < 12, "{} acts", done.len());
    let renamed = done.iter().position(|(what, _)| what == "rename").unwrap();
    assert!(done[renamed - 1] == (json!("type"), json!(draft(99))), "the last edit before it is there");
    assert!(*done.last().unwrap() == (json!("submit"), json!(draft(200))), "and nothing comes after the message");
}

#[tokio::test(flavor = "multi_thread")]
async fn what_doesnt_fit_any_more_says_so() {
    let address = free_address().await;
    let slow = slow_wire(address, 15_000_000).await;
    let host = TestHost::start(Listen::At { address, told: vec![slow] }, None).await;
    let device = TestHomes::joined("Test PC", &host).await;
    let give = |n: usize| {
        let file = File::new(&format!("{n}.png"), vec![7; 14_000_000]);
        device.homes.give("paste_image", json!({}), file)
    };
    let given = futures_util::future::join_all((0..5).map(give));
    let given = within(SOON * 3, given).await;
    let too_much = Err(TOO_MUCH.into());
    assert_eq!(given[..], [Ok(json!("0.png")), Ok(json!("1.png")), Ok(json!("2.png")), too_much.clone(), too_much]);
    assert_eq!(within(SOON * 3, give(5)).await, Ok(json!("5.png")));
}

/// It's counted before it waits for anything. Otherwise all of it would be there, for however long the rest takes.
#[tokio::test]
async fn what_doesnt_fit_is_refused_before_it_waits() {
    let host = TestHost::start(on_loopback(), None).await;
    let device = TestHomes::joined("Test PC", &host).await;
    let give = |n: usize| {
        let file = File::new(&format!("{n}.png"), vec![7; 13_000_000]);
        device.homes.give("paste_image", json!({}), file)
    };
    // Nothing else gets to run here before the test waits.
    let given: Vec<_> = (0..4).map(give).collect();
    let given: Vec<_> = given.into_iter().map(|mut given| given.as_mut().now_or_never().ok_or(given)).collect();
    let refused: Vec<_> = given.iter().map(|given| given.as_ref().ok().cloned()).collect();
    assert_eq!(refused, [None, None, None, Some(Err(TOO_MUCH.into()))]);
    let fit = futures_util::future::join_all(given.into_iter().filter_map(Result::err));
    assert_eq!(within(SOON * 3, fit).await, ["0.png", "1.png", "2.png"].map(|name| Ok(json!(name))));
}

#[tokio::test]
async fn there_is_room_again_however_something_ends() {
    let (host, wire, listen) = behind_a_wire().await;
    let device = TestHomes::joined("Test PC", &host).await;
    let some = "a".repeat(1_000_000);
    let secret = json!({"value": some});
    assert_eq!(device.command("skill_connections", json!({"bot": some})).await, Ok(Value::Null));
    assert!(device.command("vault_names", json!({"bot": some})).await.is_err(), "the bots refuse it");
    assert!(device.command("round_skills", json!({"runner": some})).await.is_err(), "the bots break");
    drop(device.homes.command("save_secret", secret.clone()));
    let unsure = device.homes.command("save_secret", secret);
    host.bots.until_done("save_secret", 2).await;
    let _host = host.restart(listen).await;
    device.homes.wake();
    let says = "The connection to Mac mini broke just then. Look whether it worked before you try again.";
    assert_eq!(soon(unsure).await, Err(says.into()));
    device.until_connected().await;

    wire.turn(Mood::Broken);
    device.until_out_of_reach().await;
    // Only just three of these fit, and only when nothing else is open. Out of reach, each is refused without being sent.
    let act = json!({"act": {"do": "stop", "text": "a".repeat(16_770_000)}});
    let away = Err("Can’t reach Mac mini now, so nothing was changed. Try again when it’s back.".into());
    for _ in 0..2 {
        let all: Vec<_> = (0..4).map(|_| device.homes.command("act", act.clone())).collect();
        let all = soon(futures_util::future::join_all(all)).await;
        assert_eq!(all, [away.clone(), away.clone(), away.clone(), Err(TOO_MUCH.into())]);
    }
}

/// Asks a home that's out of reach for as much as a device may have open.
async fn fill(device: &TestHomes, wire: &Wire) -> Vec<BoxFuture<'static, Outcome>> {
    wire.turn(Mood::Broken);
    device.until_out_of_reach().await;
    let mut open = vec![];
    let mut size = 16_000_000;
    while size > 0 {
        let mut waits = device.homes.command("save_secret", json!({"value": "a".repeat(size)}));
        match waits.as_mut().now_or_never() {
            None => open.push(waits),
            Some(refused) => {
                assert_eq!(refused, Err(TOO_MUCH.into()));
                size /= 2;
            }
        }
    }
    open
}

/// It's about what this device has in memory, whichever home that's for.
#[tokio::test]
async fn another_home_gives_no_more_room() {
    let ((one, wire, _), other) = (behind_a_wire().await, TestHost::start(on_loopback(), None).await);
    let device = TestHomes::joined("Test PC", &one).await;
    let open = fill(&device, &wire).await;
    device.join(&other).await;
    other.bots.open_gate();
    let save = || device.homes.command("save_secret", json!({"value": "a".repeat(100)}));
    assert_eq!(soon(save()).await, Err(TOO_MUCH.into()));
    device.done("forget_home", json!({"id": one.id()})).await;
    assert!(soon(futures_util::future::join_all(open)).await.iter().all(Result::is_err));
    assert_eq!(soon(save()).await, Ok(json!("done")));
}

/// Otherwise the home thinks that the user is still there, and marks nothing as new.
#[tokio::test]
async fn there_is_always_room_to_say_whether_the_user_looks() {
    let ((one, wire, _), other) = (behind_a_wire().await, TestHost::start(on_loopback(), None).await);
    let device = TestHomes::joined("Test PC", &one).await;
    let look = |looks: bool| json!({"do": "look", "looks": looks});
    let open = fill(&device, &wire).await;
    device.join(&other).await;
    assert_eq!(device.act(look(false)).await, Ok(Value::Null));
    eventually(|| other.bots.done().last() == Some(&look(false))).await;
    device.done("forget_home", json!({"id": one.id()})).await;
    soon(futures_util::future::join_all(open)).await;
    // Nor does the home itself have to have room for it. It does so many things at once.
    let _open: Vec<_> = (0..64).map(|_| device.homes.command("save_secret", json!({}))).collect();
    other.bots.until_done("save_secret", 64).await;
    assert_eq!(device.act(look(true)).await, Ok(Value::Null));
    eventually(|| other.bots.done().last() == Some(&look(true))).await;
}

/// Also while the bots take their time.
#[tokio::test]
async fn looking_takes_no_room_from_anything_else() {
    let host = TestHost::start(on_loopback(), None).await;
    let device = TestHomes::joined("Test PC", &host).await;
    for _ in 0..65 {
        assert_eq!(soon(device.act(json!({"do": "look", "isSlow": true}))).await, Ok(Value::Null));
    }
    assert_eq!(device.act(json!({"do": "type", "text": "Hello"})).await, Ok(Value::Null));
}

/// Such as one with another version, which it goes on with after an update.
#[tokio::test]
async fn whether_the_user_looks_never_fails() {
    let host = TestHost::start(on_loopback(), None).await;
    let device = TestHomes::joined("Test PC", &host).await;
    let id = host.host.here().borrow().devices[0].id.clone();
    host.host.remove(&id).unwrap();
    device.until_standing("refused").await;
    assert_eq!(device.act(json!({"do": "look", "looks": false})).await, Ok(Value::Null));
}

// MARK: Gaps

#[tokio::test]
async fn a_lost_connection_does_nothing_twice() {
    let (host, wire, _) = behind_a_wire().await;
    let device = TestHomes::joined("Test PC", &host).await;
    let change = device.homes.command("save_secret", json!({"name": "key"}));
    let read = device.homes.command("usage", json!({}));
    host.bots.until_done("usage", 1).await;
    host.bots.until_done("save_secret", 1).await;
    wire.turn(Mood::Broken);
    device.until(|homes| homes["list"][0]["standing"]["is"] != "connected").await;
    assert!(device.homes.view().is_some(), "the last view stays");
    // Meanwhile it's done, but nobody can tell the device.
    host.bots.open_gate();
    sleep(Duration::from_millis(100)).await;
    let waits = device.homes.command("act", json!({"act": {"do": "submit", "text": "typed in a tunnel"}}));
    let stop = device.act(json!({"do": "stop"})).await;
    assert_eq!(stop, Err("Can’t reach Mac mini now, so nothing was changed. Try again when it’s back.".into()));
    for looks in [false, true] {
        assert_eq!(device.act(json!({"do": "look", "looks": looks})).await, Ok(Value::Null));
    }
    wire.turn(Mood::Works);
    device.homes.wake();
    assert_eq!(soon(change).await, Ok(json!("done")));
    assert_eq!(soon(read).await, Ok(json!("done")));
    assert_eq!(soon(waits).await, Ok(Value::Null));
    device.until_connected().await;
    host.bots.until_done("look", 1).await;
    assert_eq!((host.bots.count("save_secret"), host.bots.count("submit"), host.bots.count("stop")), (1, 1, 0));
    assert_eq!((host.bots.count("look"), &host.bots.done().pop().unwrap()["looks"]), (1, &json!(true)));
    device.until_view(|view| view["said"] == "typed in a tunnel").await;
}

#[tokio::test]
async fn an_act_waits_only_so_long() {
    let (host, wire, _) = behind_a_wire().await;
    let device = TestHomes::joined("Test PC", &host).await;
    wire.turn(Mood::Broken);
    device.until(|homes| homes["list"][0]["standing"]["is"] != "connected").await;
    let began = Instant::now();
    let why = device.act(json!({"do": "submit", "text": "never"})).await.unwrap_err();
    assert!(why.starts_with("Can’t reach Mac mini"), "{why}");
    assert!((9..15).contains(&began.elapsed().as_secs()), "{:?}", began.elapsed());
    wire.turn(Mood::Works);
    device.homes.wake();
    device.until_connected().await;
    device.done("bot_notes", json!({})).await;
    assert_eq!(host.bots.count("submit"), 0);
}

#[tokio::test]
async fn the_home_starts_anew_in_the_middle_of_an_ask() {
    let (host, _wire, listen) = behind_a_wire().await;
    let device = TestHomes::joined("Test PC", &host).await;
    let change = device.homes.command("save_secret", json!({}));
    let read = device.homes.command("usage", json!({}));
    host.bots.until_done("usage", 1).await;
    host.bots.until_done("save_secret", 1).await;
    let host = host.restart(listen).await;
    host.bots.open_gate();
    device.homes.wake();
    // Asking again does no harm to what only reads. Nobody can tell what became of the other.
    assert_eq!(soon(read).await, Ok(json!("done")));
    let why = soon(change).await.unwrap_err();
    assert_eq!(why, "The connection to Mac mini broke just then. Look whether it worked before you try again.");
    assert_eq!((host.bots.count("usage"), host.bots.count("save_secret")), (2, 1));
    device.until_connected().await;
    host.bots.show("said", json!("back again"));
    device.until_view(|view| view["said"] == "back again").await;
}

/// This computer has bots of its own too, and gets another name. It then connects to the other homes anew.
#[tokio::test]
async fn a_new_name_in_the_middle_of_an_ask_leaves_it_unsure() {
    let (host, own) = (TestHost::start(on_loopback(), None).await, TestHost::start(on_loopback(), None).await);
    let device = TestHomes::with("Test PC", Some(own.host.clone()), None, HomesFile::default(), HomesSecrets::default());
    device.join(&host).await;
    let change = device.homes.command("save_secret", json!({}));
    host.bots.until_done("save_secret", 1).await;
    device.done("rename_here", json!({"name": "Studio"})).await;
    let why = soon(change).await.unwrap_err();
    assert_eq!(why, "The connection to Mac mini broke just then. Look whether it worked before you try again.");
    assert_eq!(host.bots.count("save_secret"), 1);
}

// MARK: Who may do what

#[tokio::test]
async fn a_removed_device_hears_it_and_joins_again() {
    let host = TestHost::start(on_loopback(), None).await;
    let device = TestHomes::joined("Test PC", &host).await;
    let id = host.host.here().borrow().devices[0].id.clone();
    assert_eq!(host.bots.joined(), std::slice::from_ref(&id));
    let waits = device.homes.command("save_secret", json!({}));
    host.bots.until_done("save_secret", 1).await;
    host.host.remove(&id).unwrap();
    let state = device.until_standing("refused").await;
    assert!(host.bots.joined().is_empty(), "nothing of it is kept");
    assert_eq!(state["list"][0]["standing"]["fix"], "join");
    let why = state["list"][0]["standing"]["why"].as_str().unwrap().to_string();
    assert_eq!(soon(waits).await, Err(why.clone()));
    assert_eq!(device.act(json!({"do": "submit"})).await, Err(why));
    assert_eq!(host.bots.count("submit"), 0);
    device.join(&host).await;
    device.act(json!({"do": "submit", "text": "back"})).await.unwrap();
    assert_eq!(device.state()["list"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_device_invites_and_removes_others() {
    let host = TestHost::start(on_loopback(), None).await;
    let pc = TestHomes::joined("Test PC", &host).await;
    pc.done("invite_device", json!({})).await;
    let invite = pc.until(|homes| !homes["list"][0]["invite"].is_null()).await["list"][0]["invite"].clone();
    let shown = host.host.here().borrow().invite.clone().unwrap();
    assert_eq!((&invite["code"], &invite["link"]), (&json!(shown.code), &json!(shown.link)));
    let debugged = format!("{shown:?}");
    assert!(!debugged.contains(&shown.code) && !debugged.contains("guccibot:"), "{debugged}");
    pc.done("cancel_invite", json!({"home": host.id()})).await;
    pc.until(|homes| homes["list"][0]["invite"].is_null()).await;

    let other = TestHomes::joined("Laptop", &host).await;
    let homes = pc.until(|homes| homes["list"][0]["devices"].as_array().is_some_and(|all| all.len() == 2)).await;
    let devices = homes["list"][0]["devices"].as_array().unwrap();
    let laptop = devices.iter().find(|device| device["name"] == "Laptop").unwrap();
    pc.done("remove_device", json!({"id": laptop["id"]})).await;
    other.until_standing("refused").await;
    assert_eq!(pc.command("turn_down", json!({"id": "nobody"})).await, Err("It doesn’t ask to join any more.".into()));
}

#[tokio::test]
async fn dropping_them_ends_everything() {
    let host = TestHost::start(on_loopback(), None).await;
    let device = TestHomes::joined("Test PC", &host).await;
    drop(device);
    let mut here = host.host.here();
    within(SOON, here.wait_for(|here| !here.devices[0].is_on)).await.unwrap();
    let bots = host.bots.clone();
    drop(host);
    within(SOON, async {
        while !bots.who().is_empty() {
            sleep(Duration::from_millis(5)).await
        }
    })
    .await;
}
