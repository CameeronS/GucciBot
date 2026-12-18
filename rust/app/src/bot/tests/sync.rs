//! The same bots here and on the user's Mac.

use std::collections::{BTreeMap, HashMap};

use base64::{Engine, engine::general_purpose::STANDARD};
use jiff::Timestamp;
use t3bot_core::{
    roster::{Profile, Roster},
    sync::{Ledger, Machine, Page, Post, Stamp, Step, name_of},
};

use super::*;

/// The user's Mac, as its own T3Bot writes its bots down.
struct Mac {
    roster: Roster,
    ledger: Ledger,
    pictures: HashMap<String, u64>,
    pngs: BTreeMap<String, Vec<u8>>,
}

impl Mac {
    /// It has the first bot too, from before there was syncing.
    fn new() -> Self {
        let first = Profile { id: "first".into(), ..Profile::new("T3Bot", "Harper") };
        let mut mac = Self {
            roster: Roster::new(first),
            ledger: Ledger { machine: "mac".into(), ..Ledger::new() },
            pictures: HashMap::new(),
            pngs: BTreeMap::new(),
        };
        mac.save();
        mac
    }

    fn save(&mut self) {
        self.ledger.observe(&self.roster, &self.pictures, Timestamp::now().as_millisecond());
    }

    /// Takes in what the PC last said, as the Mac's app would.
    fn hear(&mut self, page: &Page) {
        self.ledger.merge(page);
        for step in self.ledger.plan(&self.roster) {
            match step {
                Step::Add(bot) => self.roster.adopt(bot),
                Step::Change(bot) => {
                    let here = self.roster.get_mut(&bot.id).unwrap();
                    *here = bot;
                }
                Step::Delete(id) => self.roster.remove(&id),
                Step::Wear { .. } => {}
                Step::Move { bot, thread, taught } => {
                    let here = self.roster.get_mut(&bot).unwrap();
                    (here.thread, here.home, here.taught) = (Some(thread.id), thread.environment, taught);
                }
                Step::Return(bot) => self.roster.get_mut(&bot).unwrap().home = None,
            }
        }
        self.save();
    }

    /// Writes its page into its T3 Code the way the app does, which the PC's T3 Code can then read.
    async fn publish(&self, world: &World) {
        let its_t3_code = TestServer::scripted(|call| {
            let output = match call.tool().as_str() {
                "t3_project_create" => json!({"id": "sync"}),
                "t3_project_list" => json!({"projects": []}),
                _ => json!({}),
            };
            Some((200, "application/json", json!({"result": {"structuredContent": output}}).to_string()))
        })
        .await;
        let mut page = self.ledger.page();
        page.pictures = self.pngs.clone();
        page.conversations = self.ledger.conversations(&self.roster);
        Post::new(its_t3_code.connection(), "/mac/sync".as_ref()).publish(&page).await.unwrap();
        let scripts = its_t3_code.calls("t3_project_update")[0].args()["scripts"].clone();
        let project = json!({"id": "sync", "workspaceRoot": "/mac/sync", "scripts": scripts});
        *world.threads.mac.lock().unwrap() = Some(json!({"projects": [project]}));
    }
}

/// What this computer last told the others, and the pictures it handed on.
fn told(world: &World) -> Option<(Page, Vec<String>)> {
    let updates = world.server.calls("t3_project_update");
    let last = updates.iter().map(Request::args).rfind(|it| it["title"] == "T3Bot sync")?;
    let scripts = last["scripts"].as_array()?.clone();
    let decode = |script: &Value| STANDARD.decode(script["command"].as_str()?.strip_prefix("exit 0 # ")?).ok();
    let page = decode(scripts.iter().find(|script| script["id"] == "t3bot-sync")?)?;
    let pictures = scripts.iter().filter_map(|script| script["id"].as_str()?.strip_prefix("t3bot-picture-").map(String::from));
    Some((serde_json::from_slice(&page).ok()?, pictures.collect()))
}

fn has(page: &Page, name: &str) -> bool {
    page.cards.iter().any(|card| card.name.value == name && card.deleted.is_none())
}

async fn start() -> World {
    let mut world = World::new(|_, _| done("Okay.")).await;
    world.sync_every = Duration::from_millis(60);
    world.open();
    world.wait("the start", View::can_submit).await;
    world
}

#[tokio::test]
async fn a_bot_made_on_the_mac_shows_up_here_and_one_made_here_goes_there() {
    let world = start().await;
    let (page, _) = world.wait_for("the first page", || told(&world).filter(|(page, _)| has(page, "Pumpkin"))).await;
    assert_eq!(page.cards.len(), 4);

    let mut mac = Mac::new();
    let amy = mac.roster.add("Amy", "Plans meals", Some("Zoey"), &[]).id.clone();
    mac.save();
    mac.publish(&world).await;
    let view = world.wait("Amy", |view| names(view).contains(&"Amy")).await;
    let here = view.roster.get(&amy).unwrap();
    assert_eq!((here.job.as_str(), here.voice.as_str(), here.thread.as_ref()), ("Plans meals", "Zoey", None));
    assert_eq!(name(&view), "T3Bot", "the user stays with whom they were talking to");
    // The first bot was on both from before, and is the same one.
    assert_eq!(view.roster.bots().iter().filter(|bot| bot.name == "T3Bot").count(), 1);

    // Her conversation is on the Mac, so that's where the user talks to her.
    mac.roster.get_mut(&amy).unwrap().thread = Some("amy".into());
    mac.publish(&world).await;
    world.act(switch(&amy));
    let is_there = |view: &View| view.roster.current().thread.as_deref() == Some("amy");
    let view = world.wait("Amy's thread", |view| name(view) == "Amy" && view.can_submit() && is_there(view)).await;
    assert_eq!(view.roster.current().home.as_deref(), Some("mac"));

    world.act(Act::Make { name: "Max".into(), job: "Cooks".into(), voice: String::new() });
    let (page, _) = world.wait_for("Max there", || told(&world).filter(|(page, _)| has(page, "Max"))).await;
    mac.hear(&page);
    let mut names: Vec<_> = mac.roster.bots().iter().map(|bot| bot.name.as_str()).collect();
    names.sort();
    assert_eq!(names, ["Amy", "Max", "Pumpkin", "T3Bot", "Waffle", "Zebra"]);
    // Only the bots whose home this is have their threads written down.
    assert!(page.cards.iter().all(|card| !serde_json::to_string(card).unwrap().contains("new-")));
    assert!(!page.conversations.contains_key(&amy) && page.conversations.contains_key("first"));
}

#[tokio::test]
async fn changes_and_deletions_carry_over_both_ways() {
    let world = start().await;
    let (page, _) = world.wait_for("the first page", || told(&world)).await;
    let mut mac = Mac::new();
    mac.hear(&page);
    mac.roster.get_mut("w").unwrap().name = "Waffles".into();
    mac.roster.get_mut("z").unwrap().job = "Counts stripes".into();
    mac.roster.remove("p");
    mac.save();
    mac.publish(&world).await;
    let view = world.wait("the changes", |view| names(view) == ["T3Bot", "Waffles", "Zebra"]).await;
    assert_eq!(view.roster.get("z").unwrap().job, "Counts stripes");
    world.until("saved", || world.read("support/settings.json").contains("Waffles")).await;

    // And back: the user renames Zebra here and deletes Waffles.
    world.act(Act::Rename { id: "z".into(), name: "Zed".into() });
    world.act(Act::Delete { id: "w".into() });
    let (page, _) =
        world.wait_for("the PC's changes", || told(&world).filter(|(page, _)| has(page, "Zed") && !has(page, "Waffles"))).await;
    mac.hear(&page);
    let on_mac: Vec<_> = mac.roster.bots().iter().map(|bot| bot.name.as_str()).collect();
    assert_eq!(on_mac, ["T3Bot", "Zed"]);

    // Starting again keeps all of it, and doesn't bring anybody back.
    let mut world = world;
    world.open();
    let view = world.wait("the start", View::can_submit).await;
    assert_eq!(names(&view), ["T3Bot", "Zed"]);
}

#[tokio::test]
async fn a_picture_chosen_on_the_mac_is_worn_here_and_handed_on() {
    let world = start().await;
    let (page, _) = world.wait_for("the first page", || told(&world)).await;
    let mut mac = Mac::new();
    mac.hear(&page);
    let mut png = vec![];
    let picture = image::RgbaImage::from_pixel(256, 256, image::Rgba([200, 30, 30, 255]));
    picture.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
    mac.pictures.insert("w".into(), 0xabc);
    mac.pngs.insert(name_of(0xabc), png.clone());
    mac.save();
    mac.publish(&world).await;

    world.until("the picture", || world.bot().icon("w").is_some_and(|icon| *icon == *png)).await;
    assert_eq!(fs::read(world.folder.path().join("support/icon-w.png")).unwrap(), png);
    let (page, pictures) =
        world.wait_for("handed on", || told(&world).filter(|(_, pictures)| pictures.contains(&name_of(0xabc)))).await;
    let waffle = page.cards.iter().find(|card| card.id == "w").unwrap();
    assert_eq!((waffle.icon.value.clone(), waffle.icon.stamp.by.as_str()), (Some(name_of(0xabc)), "mac"));
    assert_eq!(pictures.len(), 1);

    // Its own face again, chosen here.
    world.act(switch("w"));
    world.wait("Waffle", |view| name(view) == "Waffle" && view.can_submit()).await;
    world.act(Act::UseOriginalIcon);
    let (page, _) = world
        .wait_for("no picture", || {
            told(&world).filter(|(page, _)| page.cards.iter().any(|card| card.id == "w" && card.icon.value.is_none()))
        })
        .await;
    mac.hear(&page);
    assert!(mac.ledger.plan(&mac.roster).contains(&Step::Wear { bot: "w".into(), picture: None }));
}

#[tokio::test]
async fn bots_made_apart_with_the_same_name_are_told_apart() {
    let world = start().await;
    world.wait_for("the first page", || told(&world)).await;
    let mut mac = Mac::new();
    // Made on the Mac first, while the PC hadn't heard of it.
    mac.roster.add("Max", "Cooks", None, &[]);
    mac.save();
    tokio::time::sleep(Duration::from_millis(5)).await;
    world.act(Act::Make { name: "max".into(), job: "Cleans".into(), voice: String::new() });
    world.wait("max", |view| names(view).contains(&"max")).await;
    mac.publish(&world).await;
    let view = world.wait("both", |view| names(view).contains(&"Max") && names(view).contains(&"max 2")).await;
    assert_eq!(view.roster.named("max 2").unwrap().job, "Cleans");
}

// MARK: One conversation per bot

/// The user's Mac and PC as they were before bots had one conversation: Overlord, Dr. Eggbot and Potato were made
/// on the Mac and have their threads there, and the PC started threads of its own for them. Both wrote down
/// the first bot's stamp when the earliest always won, so they say the PC's untouched one is the first bot.
async fn mac_and_pc() -> (World, Mac) {
    let mut world = World::new(|thread, _| done(if thread.ends_with("on-mac") { "Here, on the Mac." } else { "Okay." })).await;
    world.sync_every = Duration::from_millis(60);
    let mut mac = Mac::new();
    mac.roster.get_mut("first").unwrap().name = "Overlord".into();
    mac.roster.get_mut("first").unwrap().thread = Some("overlord-on-mac".into());
    for (id, name) in [("egg", "Dr. Eggbot"), ("potato", "Potato")] {
        mac.roster.adopt(Profile { id: id.into(), thread: Some(format!("{id}-on-mac")), ..Profile::new(name, "Alfie") });
    }
    // The Mac taught them all already, so the PC doesn't have to.
    let lesson = t3bot_core::brain::lesson("");
    mac.roster.bots().iter().map(|bot| bot.id.clone()).collect::<Vec<_>>().iter().for_each(|id| {
        mac.roster.get_mut(id).unwrap().taught = Some(lesson.clone());
    });
    mac.save();

    let bot = |id: &str, name: &str, thread: &str| {
        let mut bot = Profile { id: id.into(), thread: Some(thread.into()), ..Profile::new(name, "Alfie") };
        (bot.placed, bot.shown) = (Some(thread.into()), Some(format!("{thread} {name}")));
        bot
    };
    let mut first = bot("first", "T3Bot", "main");
    first.taught = Some(t3bot_core::brain::lesson(""));
    let mut roster = Roster::new(first);
    roster.adopt(bot("w", "Waffle", "waffle-on-pc"));
    let mut pc = Ledger { machine: "pc".into(), ..Ledger::new() };
    pc.observe(&roster, &HashMap::new(), 10);
    let mut potato = bot("potato", "Potato", "potato-on-pc");
    potato.placed = Some("potato-placed".into());
    roster.adopt(bot("egg", "Dr. Eggbot", "egg-on-pc"));
    roster.adopt(potato);
    let mut page = mac.ledger.page();
    page.cards.retain(|card| card.id != "first");
    pc.merge(&page);
    let untouched = Stamp { at: -1, by: "pc".into() };
    for ledger in [&mut pc, &mut mac.ledger] {
        ledger.cards.iter_mut().find(|card| card.id == "first").unwrap().made = untouched.clone();
        ledger.first = None;
    }
    pc.machines.insert("mac".into(), Machine { environment: "mac".into(), label: "Mac".into() });
    write(world.folder.path().join("support/settings.json"), json!({"bots": roster, "sync": pc}).to_string());
    let support = world.folder.path().join("support");
    let project = |folder: &str, id: &str| json!({"id": id, "workspaceRoot": support.join(folder).to_string_lossy()});
    *world.threads.projects.lock().unwrap() =
        vec![project("brain", "brain project"), project("bots/egg", "egg project"), project("bots/potato", "potato project")];
    mac.save();
    (world, mac)
}

fn archived(world: &World) -> Vec<Value> {
    let calls = world.server.calls("t3_thread_organize").into_iter().map(|call| call.args());
    calls.filter(|it| it["action"] == "archive").collect()
}

fn put_away(world: &World) -> Vec<String> {
    let updates = world.server.calls("t3_project_update").into_iter().map(|call| call.args());
    updates
        .filter(|it| it["archived"] == true && it["title"].is_null())
        .map(|it| it["projectId"].as_str().unwrap().into())
        .collect()
}

/// The PC once it has heard from the Mac, talking to Overlord in the Mac's thread.
async fn moved() -> (World, Mac) {
    let (mut world, mac) = mac_and_pc().await;
    mac.publish(&world).await;
    world.open();
    let in_mac_thread = |view: &View| view.roster.bots().iter().filter(|bot| bot.home.as_deref() == Some("mac")).count() == 3;
    world.wait("the move", |view| view.can_submit() && in_mac_thread(view) && name(view) == "Overlord").await;
    (world, mac)
}

#[tokio::test]
async fn bots_from_the_mac_talk_in_its_threads_and_what_the_pc_made_for_them_is_put_away_once() {
    let (world, mut mac) = moved().await;
    let view = world.view();
    let on_mac = |id: &str| view.roster.get(id).map(|bot| (bot.thread.clone().unwrap_or_default(), bot.home.clone()));
    assert_eq!(on_mac("first"), Some(("overlord-on-mac".into(), Some("mac".into()))), "the Mac's first bot is the real one");
    assert_eq!(on_mac("egg"), Some(("egg-on-mac".into(), Some("mac".into()))));
    assert_eq!(on_mac("w"), Some(("waffle-on-pc".into(), None)), "Waffle was made here");
    world.until("put away", || put_away(&world).len() == 2).await;
    let mut threads: Vec<_> = archived(&world).iter().map(|it| it["threadId"].as_str().unwrap().to_string()).collect();
    threads.sort();
    assert_eq!(threads, ["egg-on-pc", "main", "potato-on-pc", "potato-placed"]);
    assert!(archived(&world).iter().all(|it| it["environmentId"].is_null()));
    let mut projects = put_away(&world);
    projects.sort();
    assert_eq!(projects, ["egg project", "potato project"], "the brain stays");

    // The PC tells the Mac only of the bots it is home to, and the Mac takes no thread from it.
    let (page, _) = world.wait_for("the PC's page", || told(&world).filter(|(page, _)| !page.conversations.is_empty())).await;
    assert_eq!(page.conversations.keys().collect::<Vec<_>>(), ["w"]);
    let mut page = page;
    page.found = Some(Machine { environment: "pc".into(), label: "PC".into() });
    mac.hear(&page);
    assert_eq!(
        (mac.roster.get("first").unwrap().thread.as_deref(), mac.roster.get("first").unwrap().home.as_deref()),
        (Some("overlord-on-mac"), None)
    );
    assert_eq!(mac.roster.get("w").unwrap().home.as_deref(), Some("pc"));

    // Later looks put nothing more away.
    let looks = world.server.calls("t3_environment_links").len();
    world.until("two more looks", || world.server.calls("t3_environment_links").len() > looks + 2).await;
    assert_eq!((archived(&world).len(), put_away(&world).len()), (4, 2));
}

#[tokio::test]
async fn the_pc_talks_and_listens_in_the_macs_thread() {
    let (world, _) = moved().await;
    world.say("Hello").await;
    let view = world.view();
    assert_eq!(texts(&view)[texts(&view).len() - 2..], ["Hello", "Here, on the Mac."]);
    assert_eq!(world.sent_to("overlord-on-mac").len(), 1);
    assert!(world.sent_to("main").is_empty());
    let sends = world.server.sends();
    let to_mac: Vec<_> = sends.iter().map(Request::args).filter(|it| it["threadId"] == "overlord-on-mac").collect();
    assert!(to_mac.iter().all(|it| it["environmentId"] == "mac"), "{to_mac:?}");
    let reads = world.server.calls("t3_thread_read").into_iter().map(|call| call.args());
    assert!(reads.filter(|it| it["threadId"] == "overlord-on-mac").all(|it| it["environmentId"] == "mac"));

    // Spoken, and the reply is spoken.
    world.act(Act::Talk);
    world.until("the microphone", || world.pretend.microphone() == Some(false)).await;
    world.pretend.say("What's up");
    world.act(Act::SendRecording);
    world.until("the spoken reply", || world.pretend.has_heard("Here, on the Mac.")).await;
    assert_eq!(world.sent_to("overlord-on-mac").len(), 2);

    // Nothing that belongs to the Mac happens here.
    world.act(Act::NewConversation);
    let problem = "Overlord's conversation lives on Mac, so start a new one there.";
    world.wait("the refusal", |view| view.problem.as_deref() == Some(problem)).await;
    assert!(archived(&world).iter().all(|it| it["threadId"] != "overlord-on-mac"));
}

#[tokio::test]
async fn a_mac_that_cannot_be_reached_is_said_so_and_the_draft_stays() {
    let (world, _) = moved().await;
    world.threads.is_mac_off.store(true, SeqCst);
    world.submit("Are you there?");
    let words = "Overlord lives on Mac, which isn't reachable right now.";
    let view = world.wait("the problem", |view| view.problem.as_deref() == Some(words) && view.can_submit()).await;
    assert_eq!((view.draft.text.as_str(), view.draft.is_sending), ("Are you there?", false));
    assert_eq!(view.roster.current().thread.as_deref(), Some("overlord-on-mac"), "no conversation of its own here");
    world.act(Act::Talk);
    world.until("the microphone", || world.pretend.microphone() == Some(false)).await;
    world.pretend.say("Hello?");
    world.act(Act::SendRecording);
    world.until("the words out loud", || world.pretend.has_heard(words)).await;
    // The others are still there to talk to.
    world.act(switch("w"));
    world.wait("Waffle", |view| name(view) == "Waffle" && view.can_submit()).await;
    assert_eq!(last(&world.say("Hi").await), "Okay.");
    assert!(world.sent_to("main").is_empty() && !world.read("t3.log").contains("thread start"));
}

#[tokio::test]
async fn deleting_puts_away_only_on_the_bots_home() {
    let (world, mut mac) = moved().await;
    world.until("put away", || put_away(&world).len() == 2).await;
    let before = archived(&world).len();
    // Deleted on the Mac.
    mac.roster.remove("potato");
    mac.save();
    mac.publish(&world).await;
    world.wait("no Potato", |view| !names(view).contains(&"Potato")).await;
    // Deleted here, of the Mac's and of the PC's own.
    world.act(Act::Delete { id: "egg".into() });
    world.act(Act::Delete { id: "w".into() });
    world.wait("no Dr. Eggbot or Waffle", |view| names(view) == ["Overlord"]).await;
    world.until("Waffle put away", || archived(&world).len() > before).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let new: Vec<_> = archived(&world)[before..].iter().map(|it| it["threadId"].as_str().unwrap().to_string()).collect();
    assert_eq!(new, ["waffle-on-pc"]);
    let (page, _) = world.wait_for("the deletion told", || told(&world).filter(|(page, _)| !has(page, "Dr. Eggbot"))).await;
    mac.hear(&page);
    assert!(mac.roster.get("egg").is_none());
}

#[tokio::test]
async fn a_bot_made_on_the_pc_lives_there_and_the_mac_talks_to_it_there() {
    let (world, mut mac) = moved().await;
    world.act(Act::Make { name: "Max".into(), job: "Cooks".into(), voice: String::new() });
    let view = world.wait("Max", |view| name(view) == "Max" && view.can_submit() && view.roster.current().thread.is_some()).await;
    let max = view.roster.current().clone();
    assert_eq!(max.home, None);
    let (page, _) =
        world.wait_for("Max's thread", || told(&world).filter(|(page, _)| page.conversations.contains_key(&max.id))).await;
    let mut page = page;
    page.found = Some(Machine { environment: "pc".into(), label: "PC".into() });
    mac.hear(&page);
    assert_eq!(mac.ledger.home(&max.id), Some("pc"));
    let there = mac.roster.get(&max.id).unwrap();
    assert_eq!((there.thread.as_ref(), there.home.as_deref()), (max.thread.as_ref(), Some("pc")));
}
