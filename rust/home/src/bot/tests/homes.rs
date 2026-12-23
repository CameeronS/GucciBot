//! A joined device uses the real bots, over a real link.

use guccibot_homes::{
    File, Gap, Homes, HomesFile, HomesSecrets, HomesSetup, Host, HostFile, HostSecrets, HostSetup, TABLE, Told, Way, link::Listen,
};

use super::*;

/// The desk as a home, and a laptop that joined it.
struct Joined {
    world: World,
    host: Host,
    laptop: Homes,
    told: Arc<Mutex<Vec<Told>>>,
}

impl Joined {
    async fn new(script: impl Fn(&str, &str) -> Reply + Send + 'static) -> Self {
        let world = World::start(script).await;
        let host = Host::start(HostSetup {
            engine: Arc::new(world.bot().0.home.clone()),
            name: "Desk".into(),
            relay: None,
            listen: Listen::At { address: "127.0.0.1:0".parse().unwrap(), told: vec![] },
            file: HostFile { is_shared: true, ..Default::default() },
            secrets: HostSecrets::default(),
            save_file: Box::new(|_| Ok(())),
            save_secrets: Box::new(|_| Ok(())),
        })
        .await;
        let told = Arc::<Mutex<Vec<Told>>>::default();
        let tells = told.clone();
        let laptop = Homes::start(HomesSetup {
            name: "Laptop".into(),
            app: "test".into(),
            relay: None,
            host: None,
            sound: None,
            file: HomesFile::default(),
            secrets: HomesSecrets::default(),
            save_file: Box::new(|_| Ok(())),
            save_secrets: Box::new(|_| Ok(())),
            tell: Box::new(move |told| tells.lock().unwrap().push(told)),
        });
        let joined = Self { world, host, laptop, told };
        joined.join().await;
        joined
    }

    async fn join(&self) {
        let link = self.host.invite().await.unwrap().link;
        self.laptop.command("join_home", json!({"code": link})).await.unwrap();
        self.world.until("joining", || self.laptop.state()["joining"]["is"] == "joined").await;
        let id = self.laptop.state()["joining"]["id"].clone();
        self.laptop.command("use_home", json!({"id": id})).await.unwrap();
        self.shows("the bots", |view| view["canSubmit"] == true).await;
    }

    async fn shows(&self, what: &str, is_true: impl Fn(&Value) -> bool) -> Value {
        let view = || self.laptop.view().filter(|view| is_true(view));
        Value::clone(&*self.world.wait_for(what, view).await)
    }

    async fn does(&self, act: Value) {
        self.laptop.command("act", json!({"act": act})).await.unwrap();
    }

    async fn ask(&self, what: &str, with: Value) -> Result<Value, String> {
        tokio::time::timeout(Duration::from_secs(15), self.laptop.command(what, with)).await.expect(what)
    }

    async fn give(&self, what: &str, with: Value, name: &str, data: &[u8]) -> Result<Value, String> {
        self.laptop.give(what, with, File::new(name, data.to_vec())).await
    }
}

/// A card that isn't there any more.
const GONE: &str = "3f2b8c1e-5d0a-4b57-9c86-1f0e7a2d9b44";

/// What the pages ask for, one of each, and what comes back: a part of it, or of the reason why not.
fn asks() -> Vec<(&'static str, Value, Result<&'static str, &'static str>)> {
    vec![
        ("answer_question", json!({"id": GONE, "picked": null}), Err("no longer open")),
        ("answer_secret", json!({"id": GONE, "value": null}), Err("no longer open")),
        ("bot_notes", json!({"bot": "first"}), Ok("Likes tea")),
        ("save_secret", json!({"name": "TOKEN", "value": "hidden"}), Ok(r#"["TOKEN"]"#)),
        ("vault_names", json!({}), Ok(r#"["TOKEN"]"#)),
        ("set_vault_link", json!({"bot": "first", "name": "TOKEN", "linked": true}), Ok(r#"["TOKEN"]"#)),
        ("vault_links", json!({"bot": "first"}), Ok(r#"["TOKEN"]"#)),
        ("vault_grants", json!({"bot": "first"}), Ok("[]")),
        (
            "grant_destination",
            json!({"bot": "first", "name": "TOKEN", "url": "https://example.com/", "auth": "bearer"}),
            Err("For a private bot"),
        ),
        ("revoke_destination", json!({"bot": "first", "id": "none"}), Ok("[]")),
        ("forget_secret", json!({"name": "TOKEN"}), Ok("[]")),
        ("import_bundle", json!({"json": "{}"}), Err("")),
        ("notion_cancel", json!({}), Ok("null")),
        ("notion_connect", json!({"bot": "none", "mode": "off", "token": null}), Err("That bot is gone.")),
        ("notion_connections", json!({}), Ok(r#""bot":"first""#)),
        ("round_skills", json!({"runner": null}), Ok("[")),
        ("skill_connections", json!({"bot": "first"}), Ok("owned")),
        ("set_skill", json!({"bot": "first", "name": "none", "on": true}), Err("no longer available")),
        ("usage", json!({}), Ok("Claude")),
    ]
}

/// The list is what a device can ask for, so nothing on it may be unknown to the bots.
#[tokio::test(flavor = "multi_thread")]
async fn a_joined_device_can_do_everything_on_the_list() {
    let joined = Joined::new(|_, _| done("Okay.")).await;
    let notes = guccibot_core::notes::Notebook::in_folder(&joined.world.folder.path().join("support/brain"));
    notes.save(None, "Likes tea", &[], 0).unwrap();
    let asks = asks();
    let picture = support::image("a.png");
    let mut count = 0;
    for (name, way) in TABLE {
        match way {
            // The bots read an act before they do it, and it can only be one they know.
            Way::Act(Gap::Wait | Gap::Now | Gap::Latest) => {
                let read = serde_json::from_value::<Act>(json!({"do": name}));
                assert!(!read.is_err_and(|why| why.to_string().contains("unknown variant")), "{name}");
            }
            Way::Ask(_) => assert!(asks.iter().any(|(known, ..)| known == name), "try {name} in asks() too"),
            Way::File => {
                let (with, file, data): (_, _, &[u8]) = match *name {
                    "paste_image" => (json!({}), "cat.png", &picture.data),
                    "pick_icon" => (json!({"bot": "first"}), "cat.png", &picture.data),
                    "import_skill" => (json!({"bot": "first", "name": "my-report"}), "SKILL.md", b"List the failures."),
                    _ => panic!("try {name} here too"),
                };
                assert_eq!(joined.give(name, with, file, data).await, Ok(Value::Null), "{name}");
            }
            Way::Bytes => assert!(["icon", "image"].contains(name), "try {name} below too"),
            Way::Host | Way::Homes | Way::Device | Way::Voice | Way::AtHome(_) => continue,
        }
        count += 1;
    }
    assert!(count > 100, "only {count}");
    for (name, with, expected) in asks {
        let answer = joined.ask(name, with).await.map(|answer| answer.to_string());
        let (found, part) = match (&answer, expected) {
            (Ok(answer), Ok(part)) | (Err(answer), Err(part)) => (answer, part),
            _ => panic!("{name}: {answer:?}"),
        };
        assert!(found.contains(part) && !found.contains("can’t do that"), "{name}: {found}");
    }

    // The files are where they belong, and the device gets them back.
    let has_all = |view: &Value| {
        view["draft"]["images"][0]["id"].is_string() && view["bots"][0]["icon"].is_u64() && view["proposed"]["skill"].is_string()
    };
    let view = joined.shows("the files", has_all).await;
    let image = joined.laptop.bytes("image", view["draft"]["images"][0]["id"].as_str().unwrap()).await.unwrap();
    assert_eq!((image.kind.as_str(), &*image.data), ("image/png", &*picture.data));
    let icon = joined.laptop.bytes("icon", "first").await.unwrap();
    assert_eq!((icon.kind.as_str(), Some(icon.data)), ("image/png", joined.world.bot().icon("first")));
    assert!(joined.world.bot().view().draft.images.is_empty(), "the desk has a draft of its own");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_chat_is_on_both_and_only_the_device_that_asked_gets_a_copy() {
    let joined = Joined::new(|_, message| done(if message.starts_with("Hi") { "Hello you." } else { "Okay." })).await;
    joined.does(json!({"do": "type", "bot": "first", "text": "Hi there"})).await;
    joined.does(json!({"do": "submit", "bot": "first"})).await;
    let view = joined.shows("the answer", |view| view["lines"][1]["text"] == "Hello you.").await;
    let desk = joined.world.wait("the answer at the desk", |view| last(view) == "Hello you.").await;
    assert_eq!(view["lines"], json!(desk)["lines"]);

    let copied = joined.world.pretend.desk().copied.clone();
    joined.does(json!({"do": "exportBundle", "id": "first"})).await;
    let copy =
        || joined.told.lock().unwrap().iter().find_map(|told| if let Told::Copy(it) = told { Some(it.clone()) } else { None });
    let copy = joined.world.wait_for("the copy", copy).await;
    assert!(copy.contains("GucciBot"), "{copy}");
    assert_eq!(joined.world.pretend.desk().copied, copied, "nothing is on the desk's clipboard");
}

fn seats(world: &World) -> Value {
    serde_json::from_str::<Value>(&world.read("support/settings.json")).unwrap()["seats"].clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_of_a_removed_device_stays_in_the_settings() {
    let joined = Joined::new(|_, _| done("Okay.")).await;
    joined.does(json!({"do": "switchTo", "id": "z"})).await;
    let id = joined.host.here().borrow().devices[0].id.clone();
    joined.world.until("its seat", || seats(&joined.world)[&id]["bot"] == "z").await;
    joined.host.remove(&id).unwrap();
    joined.world.until("no seat", || seats(&joined.world) == json!({})).await;
}

#[tokio::test]
async fn a_device_that_was_removed_while_the_bots_slept_is_forgotten_too() {
    let mut world = World::new(|_, _| done("Okay.")).await;
    let mut settings: Value = serde_json::from_str(&world.read("support/settings.json")).unwrap();
    settings["seats"] = json!({"old": {"bot": "w"}, "known": {"bot": "z"}});
    write(world.folder.path().join("support/settings.json"), settings.to_string());
    world.open();
    world.bot().0.home.keep_only(vec!["known".into()]);
    world.until("only the known one", || seats(&world)["old"].is_null()).await;
    assert_eq!(seats(&world)["known"]["bot"], "z");
}
