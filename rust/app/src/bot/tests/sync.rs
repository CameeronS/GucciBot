//! The same bots here and on the user's Mac.

use std::collections::{BTreeMap, HashMap};

use base64::{Engine, engine::general_purpose::STANDARD};
use guccibot_core::{
    roster::{Profile, Roster},
    sync::{Ledger, Machine, Page, Post, Stamp, Step, name_of},
};
use jiff::Timestamp;

use super::*;

/// The user's Mac, as its own GucciBot writes its bots down.
struct Mac {
    roster: Roster,
    ledger: Ledger,
    pictures: HashMap<String, u64>,
    pngs: BTreeMap<String, Vec<u8>>,
}

impl Mac {
    /// It has the first bot too, from before there was syncing.
    fn new() -> Self {
        let first = Profile { id: "first".into(), ..Profile::new("GucciBot", "Harper") };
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
                Step::Group(groups) => self.roster.adopt_groups(groups),
                Step::Add(bot) => self.roster.adopt(bot),
                Step::Change(bot) => {
                    let here = self.roster.get_mut(&bot.id).unwrap();
                    *here = bot;
                }
                Step::Delete(id) => self.roster.remove(&id),
                Step::Wear { .. } => {}
                Step::Move { bot, thread, taught, told_rules } => {
                    let here = self.roster.get_mut(&bot).unwrap();
                    (here.thread, here.home, here.taught, here.told_rules) =
                        (Some(thread.id), thread.environment, taught, told_rules);
                }
                Step::Return(bot) => self.roster.get_mut(&bot).unwrap().home = None,
            }
        }
        self.save();
    }

    /// Writes its page into its T3 Code the way the app does, which the PC's T3 Code can then read.
    async fn publish(&self, world: &World) {
        let mut page = self.ledger.page();
        page.conversations = Some(self.ledger.conversations(&self.roster));
        self.publish_page(world, page).await;
    }

    /// As GucciBot 0.4.0 did, which told of no conversations and claimed no first bot.
    async fn publish_as_0_4_0(&self, world: &World) {
        let page = Page { since: None, conversations: None, ..self.ledger.page() };
        self.publish_page(world, page).await;
    }

    async fn publish_page(&self, world: &World, mut page: Page) {
        let its_t3_code = TestServer::scripted(|call| {
            let output = match call.tool().as_str() {
                "t3_project_create" => json!({"id": "sync"}),
                "t3_project_list" => json!({"projects": []}),
                _ => json!({}),
            };
            Some((200, "application/json", json!({"result": {"structuredContent": output}}).to_string()))
        })
        .await;
        page.pictures = self.pngs.clone();
        Post::new(its_t3_code.connection(), "/mac/sync".as_ref()).publish(&page).await.unwrap();
        let scripts = its_t3_code.calls("t3_project_update")[0].args()["scripts"].clone();
        let project = json!({"id": "sync", "workspaceRoot": "/mac/sync", "scripts": scripts});
        *world.threads.mac.lock().unwrap() = Some(json!({"projects": [project]}));
    }
}

/// What this computer last told the others, and the pictures it handed on.
fn told(world: &World) -> Option<(Page, Vec<String>)> {
    let updates = world.server.calls("t3_project_update");
    let last = updates.iter().map(Request::args).rfind(|it| it["title"] == "GucciBot sync")?;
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
    assert_eq!(name(&view), "GucciBot", "the user stays with whom they were talking to");
    // The first bot was on both from before, and is the same one.
    assert_eq!(view.roster.bots().iter().filter(|bot| bot.name == "GucciBot").count(), 1);

    // Her conversation is on the Mac, so that's where the user talks to her.
    mac.roster.get_mut(&amy).unwrap().thread = Some("amy".into());
    mac.publish(&world).await;
    world.act(switch(&amy));
    let is_there = |view: &View| view.roster.current().thread.as_deref() == Some("amy");
    let view = world.wait("Amy's thread", |view| name(view) == "Amy" && view.can_submit() && is_there(view)).await;
    assert_eq!(view.roster.current().home.as_deref(), Some("mac"));

    let face = guccibot_core::roster::Appearance { shape: 7, color: 0 };
    world.act(Act::Make { name: "Max".into(), job: "Cooks".into(), voice: String::new(), appearance: Some(face) });
    let (page, _) = world.wait_for("Max there", || told(&world).filter(|(page, _)| has(page, "Max"))).await;
    mac.hear(&page);
    assert_eq!(mac.roster.named("Max").unwrap().appearance(), face);
    let mut names: Vec<_> = mac.roster.bots().iter().map(|bot| bot.name.as_str()).collect();
    names.sort();
    assert_eq!(names, ["Amy", "GucciBot", "Max", "Pumpkin", "Waffle", "Zebra"]);
    // Only the bots whose home this is have their threads written down.
    assert!(page.cards.iter().all(|card| !serde_json::to_string(card).unwrap().contains("new-")));
    let conversations = page.conversations.unwrap();
    assert!(!conversations.contains_key(&amy) && conversations.contains_key("first"));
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
    let view = world.wait("the changes", |view| names(view) == ["GucciBot", "Waffles", "Zebra"]).await;
    assert_eq!(view.roster.get("z").unwrap().job, "Counts stripes");
    world.until("saved", || world.read("support/settings.json").contains("Waffles")).await;

    // And back: the user renames Zebra here and deletes Waffles.
    world.act(Act::Rename { id: "z".into(), name: "Zed".into() });
    world.act(Act::Delete { id: "w".into() });
    let (page, _) =
        world.wait_for("the PC's changes", || told(&world).filter(|(page, _)| has(page, "Zed") && !has(page, "Waffles"))).await;
    mac.hear(&page);
    let on_mac: Vec<_> = mac.roster.bots().iter().map(|bot| bot.name.as_str()).collect();
    assert_eq!(on_mac, ["GucciBot", "Zed"]);

    // Starting again keeps all of it, and doesn't bring anybody back.
    let mut world = world;
    world.open();
    let view = world.wait("the start", View::can_submit).await;
    assert_eq!(names(&view), ["GucciBot", "Zed"]);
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

/// Putting on a picture saves, and by then the other bots must be as the Mac has them.
#[tokio::test]
async fn a_picture_among_other_changes_undoes_none_of_them() {
    let world = start().await;
    let (page, _) = world.wait_for("the first page", || told(&world)).await;
    let mut mac = Mac::new();
    mac.hear(&page);
    let mut png = vec![];
    let picture = image::RgbaImage::from_pixel(256, 256, image::Rgba([200, 30, 30, 255]));
    picture.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
    mac.pictures.insert("first".into(), 0xabc);
    mac.pngs.insert(name_of(0xabc), png);
    mac.roster.get_mut("z").unwrap().job = "Counts stripes".into();
    let amy = mac.roster.add("Amy", "", None, &[]).id.clone();
    mac.save();
    mac.publish(&world).await;
    world.until("the picture", || world.bot().icon("first").is_some()).await;
    let view = world.wait("the rest", |view| view.roster.get("z").is_some_and(|bot| bot.job == "Counts stripes")).await;
    assert!(view.roster.get(&amy).is_some());
    let (page, _) = world.wait_for("the PC's page", || told(&world).filter(|(page, _)| page.cards.len() == 5)).await;
    assert!(has(&page, "Amy"));
}

#[tokio::test]
async fn teams_are_the_same_here_and_on_the_mac() {
    let world = start().await;
    let (page, _) = world.wait_for("the first page", || told(&world)).await;
    let mut mac = Mac::new();
    mac.hear(&page);
    mac.roster.team_up("z", "w");
    mac.save();
    mac.publish(&world).await;
    let view = world.wait("the team", |view| view.roster.team_of("w").is_some()).await;
    assert_eq!(view.roster.team_of("z").unwrap().name, "Waffle & Zebra");
    let team = view.roster.groups()[0].id.clone();

    world.act(Act::RenameGroup { id: team.clone(), name: "Stripes".into() });
    world.act(Act::Place { bots: vec!["p".into()], group: Some(team), before: None });
    let is_told = |page: &Page| page.groups.iter().any(|group| group.name.value == "Stripes");
    let is_in = |page: &Page| page.cards.iter().any(|card| card.id == "p" && card.group.value.is_some());
    let (page, _) = world.wait_for("the PC's", || told(&world).filter(|(page, _)| is_told(page) && is_in(page))).await;
    mac.hear(&page);
    let names = |bot: &str| mac.roster.team_of(bot).map(|team| (team.name, team.mates.len()));
    assert_eq!(names("w"), Some(("Stripes".into(), 2)));

    // Deleted there one after the other, they leave an empty team for the Mac to decide on.
    mac.roster.remove("w");
    mac.roster.remove("z");
    mac.roster.remove("p");
    mac.save();
    mac.publish(&world).await;
    let view = world.wait("only GucciBot", |view| view.roster.bots().len() == 1).await;
    assert_eq!(view.roster.groups().len(), 1);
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
    world.act(Act::Make { name: "max".into(), job: "Cleans".into(), voice: String::new(), appearance: None });
    world.wait("max", |view| names(view).contains(&"max")).await;
    mac.publish(&world).await;
    let view = world.wait("both", |view| names(view).contains(&"Max") && names(view).contains(&"max 2")).await;
    assert_eq!(view.roster.named("max 2").unwrap().job, "Cleans");
}

// MARK: One conversation per bot

/// Machine ids for the PC's GucciBot that sort before the Mac's, and after.
const PCS: [&str; 2] = ["1a2b3c4d", "a7f57312"];
const MAC: &str = "3f5ddf16";

/// The user's Mac and PC as they were with GucciBot 0.4.0, which stamped every first bot at 0 and gave every
/// computer its own conversation with every bot. Overlord, Dr. Eggbot and Potato were made on the Mac, all at 0,
/// and have their threads there. The PC was set up again, so its GucciBot has a new id, its untouched first bot
/// got a thread of its own, and so did Dr. Eggbot and Potato. Bugsy was made on the PC before that, under its old
/// id, which has no page any more. Then the Mac got this GucciBot, which claims the first bot with its old thread.
async fn mac_and_pc(pc_id: &str) -> (World, Mac) {
    let mut world = World::new(|thread, _| done(if thread.ends_with("on-mac") { "Here, on the Mac." } else { "Okay." })).await;
    world.sync_every = Duration::from_millis(60);
    let lesson = guccibot_core::brain::lesson("");
    let made_on_mac = |id: &str, name: &str| Profile {
        id: id.into(),
        thread: Some(format!("{id}-on-mac")),
        taught: Some(lesson.clone()),
        ..Profile::new(name, "Alfie")
    };
    let mut roster = Roster::new(Profile { thread: Some("overlord-on-mac".into()), ..made_on_mac("first", "Overlord") });
    roster.adopt(made_on_mac("egg", "Dr. Eggbot"));
    roster.adopt(made_on_mac("potato", "Potato"));
    let mut mac =
        Mac { roster, ledger: Ledger { machine: MAC.into(), ..Ledger::new() }, pictures: HashMap::new(), pngs: BTreeMap::new() };
    mac.save();
    let mut old_pc = Ledger { machine: "ebeadd55".into(), ..Ledger::new() };
    let mut bugsy = Profile { id: "bugsy".into(), ..Profile::new("Bugsy", "Alfie") };
    old_pc.observe(&Roster::new(bugsy.clone()), &HashMap::new(), 10);
    old_pc.cards[0].id = "bugsy".into();
    mac.ledger.merge(&old_pc.page());
    mac.roster.adopt(bugsy.clone());
    // 0.4.0 knew nothing of untouched first bots, and the user renamed the Mac's later.
    let first = mac.ledger.cards.iter_mut().find(|card| card.id == "first").unwrap();
    first.name.stamp.at = 20;
    mac.ledger.first = None;
    mac.save();
    assert_eq!(mac.ledger.first, Some(Stamp { at: 0, by: MAC.into() }), "as this GucciBot works it out from 0.4.0's");
    assert!(mac.ledger.claim("2025-03-01T09:00:00.000Z"));

    let bot = |id: &str, name: &str, thread: &str| {
        let mut bot = Profile { id: id.into(), thread: Some(thread.into()), ..Profile::new(name, "Alfie") };
        (bot.placed, bot.shown) = (Some(thread.into()), Some(format!("{thread} {name}")));
        bot
    };
    // It already goes by the name the Mac gave it.
    let mut first = bot("first", "Overlord", "main");
    first.taught = Some(lesson.clone());
    let mut roster = Roster::new(first);
    roster.adopt(bot("w", "Waffle", "waffle-on-pc"));
    let mut pc = Ledger { machine: pc_id.into(), ..Ledger::new() };
    pc.observe(&roster, &HashMap::new(), 10);
    pc.cards.iter_mut().find(|card| card.id == "first").unwrap().made = Stamp { at: 0, by: pc_id.into() };
    roster.adopt(bot("egg", "Dr. Eggbot", "egg-on-pc"));
    roster.adopt(bot("potato", "Potato", "potato-on-pc"));
    bugsy.thread = Some("bugsy-on-pc".into());
    roster.adopt(bugsy);
    let mut page = mac.ledger.page();
    (page.since, page.conversations) = (None, None);
    pc.merge(&page);
    pc.first = None;
    write(world.folder.path().join("support/settings.json"), json!({"bots": roster, "sync": pc}).to_string());
    let support = world.folder.path().join("support");
    let project = |folder: &str, id: &str| json!({"id": id, "workspaceRoot": support.join(folder).to_string_lossy()});
    *world.threads.projects.lock().unwrap() = vec![
        project("brain", "brain project"),
        project("bots/egg", "egg project"),
        project("bots/potato", "potato project"),
        project("bots/bugsy", "bugsy project"),
    ];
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
async fn moved(pc_id: &str) -> (World, Mac) {
    let (mut world, mac) = mac_and_pc(pc_id).await;
    mac.publish(&world).await;
    world.open();
    let in_mac_thread = |view: &View| view.roster.bots().iter().filter(|bot| bot.home.as_deref() == Some("mac")).count() == 3;
    world.wait("the move", |view| view.can_submit() && in_mac_thread(view) && name(view) == "Overlord").await;
    (world, mac)
}

#[tokio::test]
async fn bots_from_the_mac_talk_in_its_threads_and_what_the_pc_made_for_them_is_put_away_once() {
    for pc_id in PCS {
        let (world, mut mac) = moved(pc_id).await;
        let view = world.view();
        let on_mac = |id: &str| view.roster.get(id).map(|bot| (bot.thread.clone().unwrap_or_default(), bot.home.clone()));
        assert_eq!(on_mac("first"), Some(("overlord-on-mac".into(), Some("mac".into()))), "its thread is the oldest");
        assert_eq!(on_mac("egg"), Some(("egg-on-mac".into(), Some("mac".into()))));
        assert_eq!(on_mac("w"), Some(("waffle-on-pc".into(), None)), "Waffle was made here");
        assert_eq!(on_mac("bugsy"), Some(("bugsy-on-pc".into(), None)), "Bugsy's home is gone");
        world.until("put away", || put_away(&world).len() == 2).await;
        let mut threads: Vec<_> = archived(&world).iter().map(|it| it["threadId"].as_str().unwrap().to_string()).collect();
        threads.sort();
        assert_eq!(threads, ["egg-on-pc", "main", "potato-on-pc"], "{pc_id}");
        assert!(archived(&world).iter().all(|it| it["environmentId"].is_null()));
        let mut projects = put_away(&world);
        projects.sort();
        assert_eq!(projects, ["egg project", "potato project"], "the brain and Bugsy's stay");

        // The PC tells the Mac only of the bots it is home to, and the Mac takes no thread from it.
        let (page, _) = world
            .wait_for("the PC's page", || {
                told(&world).filter(|(page, _)| page.conversations.as_ref().is_some_and(|it| !it.is_empty()))
            })
            .await;
        assert_eq!(page.conversations.as_ref().unwrap().keys().collect::<Vec<_>>(), ["w"]);
        assert_eq!(page.since, None, "the PC's first bot isn't its own any more");
        let mut page = page;
        page.found = Some(Machine { environment: "pc".into(), label: "PC".into() });
        mac.hear(&page);
        let first = mac.roster.get("first").unwrap();
        assert_eq!((first.thread.as_deref(), first.home.as_deref()), (Some("overlord-on-mac"), None));
        assert_eq!(mac.roster.get("w").unwrap().home.as_deref(), Some("pc"));
        assert_eq!(mac.roster.get("bugsy").unwrap().home, None);

        // Later looks put nothing more away.
        let looks = world.server.calls("t3_environment_links").len();
        world.until("two more looks", || world.server.calls("t3_environment_links").len() > looks + 2).await;
        assert_eq!((archived(&world).len(), put_away(&world).len()), (3, 2));
    }
}

#[tokio::test]
async fn the_pc_talks_and_listens_in_the_macs_thread() {
    let (world, _) = moved(PCS[0]).await;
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

    // Spoken in a call, and the reply is spoken.
    world.act(Act::StartCall);
    world.wait("the call", |view| view.phase == Phase::Listening).await;
    world.pretend.say("What's up?");
    world.pretend.quiet(5).await;
    world.until("the spoken reply", || world.pretend.has_heard("Here, on the Mac.")).await;
    assert_eq!(world.sent_to("overlord-on-mac").len(), 2);

    // Nothing that belongs to the Mac happens here.
    world.act(Act::NewConversation);
    let problem = "Overlord's conversation lives on Mac, so start a new one there.";
    world.wait("the refusal", |view| view.problem.as_deref() == Some(problem)).await;
    assert!(archived(&world).iter().all(|it| it["threadId"] != "overlord-on-mac"));
}

/// It writes the ids of its own computer, and doesn't say that they're from there.
#[tokio::test]
async fn a_thread_a_bot_starts_on_its_own_computer_is_watched_and_labelled_there() {
    let (world, _) = moved(PCS[0]).await;
    world.answer(|_, message| done(if message.starts_with("Fix") { "(watch gone-to-mac)\nOn it." } else { "Okay." }));
    world.threads.start("gone-to-mac", "Fix the login page", Some("mac"));
    let view = world.say("Fix the login page").await;
    assert_eq!((last(&view), view.problem.as_deref()), ("On it.", None));
    world.until("the label", || world.threads.title("gone-to-mac") == "[Overlord] Fix the login page").await;
    let settings = || serde_json::from_str::<Value>(&world.read("support/settings.json")).unwrap_or_default();
    world.until("the save", || !settings()["labels"].as_array().is_none_or(Vec::is_empty)).await;
    assert_eq!(
        settings()["labels"],
        json!([{"thread": {"id": "gone-to-mac", "environment": "mac"}, "bot": "Overlord","owner":view.roster.current().id}])
    );
}

#[tokio::test]
async fn a_mac_that_cannot_be_reached_is_said_so_and_the_draft_stays() {
    let (world, _) = moved(PCS[0]).await;
    world.threads.is_mac_off.store(true, SeqCst);
    world.submit("Are you there?");
    let words = "Overlord lives on Mac, which isn't reachable right now.";
    let view = world.wait("the problem", |view| view.problem.as_deref() == Some(words) && view.can_submit()).await;
    assert_eq!((view.draft.text.as_str(), view.draft.is_sending), ("Are you there?", false));
    assert_eq!(view.roster.current().thread.as_deref(), Some("overlord-on-mac"), "no conversation of its own here");
    world.act(Act::StartCall);
    world.wait("the call", |view| view.phase == Phase::Listening).await;
    world.pretend.say("Hello?");
    world.pretend.quiet(5).await;
    world.until("the words out loud", || world.pretend.has_heard(words)).await;
    // The others are still there to talk to.
    world.act(switch("w"));
    world.wait("Waffle", |view| name(view) == "Waffle" && view.can_submit()).await;
    assert_eq!(last(&world.say("Hi").await), "Okay.");
    assert!(world.sent_to("main").is_empty() && !world.read("t3.log").contains("thread start"));
}

#[tokio::test]
async fn news_waits_for_a_bot_whose_computer_cannot_be_reached() {
    let (mut world, _) = moved(PCS[0]).await;
    world.answer(|_, message| {
        done(match message {
            _ if message.starts_with("[News from a thread]") => "The login page is fixed.",
            _ if message.starts_with("Fix") => "(watch login)\nOn it.",
            _ => "Okay.",
        })
    });
    world.threads.start("login", "Fix the login page", None);
    world.threads.started.lock().unwrap()[0]["status"] = "running".into();
    world.say("Fix the login page").await;
    world.act(switch("w"));
    world.wait("Waffle", |view| name(view) == "Waffle" && view.can_submit()).await;
    world.second = Duration::from_millis(10);
    world.threads.is_mac_off.store(true, SeqCst);
    world.open();
    world.wait("the start", View::can_submit).await;
    world.threads.started.lock().unwrap()[0]["status"] = "completed".into();
    world.until("the save", || world.read("support/settings.json").contains("needsAnswer")).await;
    let is_news = |(_, message): &&(String, String)| message.starts_with("[News from a thread]");
    let told = || world.threads.sent.lock().unwrap().iter().filter(is_news).map(|(to, _)| to.clone()).collect::<Vec<_>>();
    assert_eq!((told(), texts(&world.view())), (vec![], vec!["Okay."; 0]));

    world.threads.is_mac_off.store(false, SeqCst);
    world.until("the news", || !told().is_empty()).await;
    assert_eq!(told(), ["overlord-on-mac"]);
    world.act(switch("first"));
    let view = world.wait("Overlord", |view| name(view) == "Overlord" && last(view) == "The login page is fixed.").await;
    assert!(matches!(&view.lines.last().unwrap().kind, guccibot_core::brain::Kind::News(thread) if thread.contains("login")));

    // This time it's gone right after it got the news. The bot has it, so it isn't told again.
    world.act(switch("w"));
    world.wait("Waffle", |view| name(view) == "Waffle" && view.can_submit()).await;
    let threads = world.threads.clone();
    world.answer(move |_, message| {
        let is_news = message.contains("Its turn ended: failed.");
        threads.is_mac_off.fetch_or(is_news, SeqCst);
        if is_news { running("") } else { done("(watch login)\nOn it.") }
    });
    world.threads.started.lock().unwrap()[0]["status"] = "running".into();
    world.say("Watch the login page").await;
    world.threads.started.lock().unwrap()[0]["status"] = "failed".into();
    world.until("the news", || told().len() == 2).await;
    world.wait("the mark", |view| view.attention.contains_key("first")).await;
    world.threads.is_mac_off.store(false, SeqCst);
    tokio::time::sleep(world.second * 150).await;
    assert_eq!(told(), ["overlord-on-mac"; 2]);
}

#[tokio::test]
async fn deleting_puts_away_only_on_the_bots_home() {
    let (world, mut mac) = moved(PCS[1]).await;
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
    world.wait("no Dr. Eggbot or Waffle", |view| names(view) == ["Overlord", "Bugsy"]).await;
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
    let (world, mut mac) = moved(PCS[1]).await;
    world.act(Act::Make { name: "Max".into(), job: "Cooks".into(), voice: String::new(), appearance: None });
    let view = world.wait("Max", |view| name(view) == "Max" && view.can_submit() && view.roster.current().thread.is_some()).await;
    let max = view.roster.current().clone();
    assert_eq!(max.home, None);
    let tells_of_max = |page: &Page| page.conversations.as_ref().is_some_and(|it| it.contains_key(&max.id));
    let (page, _) = world.wait_for("Max's thread", || told(&world).filter(|(page, _)| tells_of_max(page))).await;
    let mut page = page;
    page.found = Some(Machine { environment: "pc".into(), label: "PC".into() });
    mac.hear(&page);
    assert_eq!(mac.ledger.home(&max.id), Some(PCS[1]));
    let there = mac.roster.get(&max.id).unwrap();
    assert_eq!((there.thread.as_ref(), there.home.as_deref()), (max.thread.as_ref(), Some("pc")));
}

#[tokio::test]
async fn a_conversation_closed_on_the_mac_stays_closed_and_the_new_one_is_picked_up() {
    let (world, mut mac) = moved(PCS[0]).await;
    world.threads.closed.lock().unwrap().push("overlord-on-mac".into());
    world.submit("Are you there?");
    let words = "Overlord's conversation on Mac was closed. I'll pick up the new one in a moment.";
    let view = world.wait("the problem", |view| view.problem.as_deref() == Some(words) && view.can_submit()).await;
    assert_eq!((view.draft.text.as_str(), view.draft.is_sending), ("Are you there?", false));
    world.act(Act::StartCall);
    world.wait("the call", |view| view.phase == Phase::Listening).await;
    world.pretend.say("Hello?");
    world.pretend.quiet(5).await;
    world.until("the words out loud", || world.pretend.has_heard(words)).await;
    // Nothing went to it, and it wasn't opened again from here.
    assert!(world.sent_to("overlord-on-mac").is_empty());
    let organized = world.server.calls("t3_thread_organize").into_iter().map(|call| call.args());
    assert!(organized.filter(|it| it["threadId"] == "overlord-on-mac").count() == 0);
    assert!(!world.read("t3.log").contains("thread start"), "no conversation of its own here");

    // The user starts a new one on the Mac, and the PC talks there.
    mac.roster.get_mut("first").unwrap().thread = Some("overlord-again-on-mac".into());
    mac.save();
    mac.publish(&world).await;
    let is_there = |view: &View| view.roster.current().thread.as_deref() == Some("overlord-again-on-mac");
    world.wait("the new one", |view| is_there(view) && view.can_submit()).await;
    assert_eq!(last(&world.say("Hello").await), "Here, on the Mac.");
    assert_eq!(world.sent_to("overlord-again-on-mac").len(), 1);
}

#[tokio::test]
async fn a_mac_on_0_4_0_leaves_every_bot_its_own_thread_here() {
    let (mut world, mac) = mac_and_pc(PCS[1]).await;
    mac.publish_as_0_4_0(&world).await;
    world.open();
    world.wait("the start", View::can_submit).await;
    let looks = world.server.calls("t3_environment_links").len();
    world.until("two more looks", || world.server.calls("t3_environment_links").len() > looks + 2).await;
    let view = world.view();
    assert!(view.roster.bots().iter().all(|bot| bot.home.is_none()));
    assert_eq!(view.roster.get("egg").unwrap().thread.as_deref(), Some("egg-on-pc"));
    assert!(archived(&world).is_empty() && put_away(&world).is_empty());
    world.act(switch("egg"));
    world.wait("Dr. Eggbot", |view| name(view) == "Dr. Eggbot" && view.can_submit()).await;
    assert_eq!(last(&world.say("Hi").await), "Okay.");
    assert!(world.sent_to("egg-on-pc").last().is_some_and(|it| it.starts_with("Hi\n")));
}

#[tokio::test]
async fn a_bot_whose_home_is_gone_keeps_talking_in_its_thread_here() {
    let (world, _) = moved(PCS[1]).await;
    world.act(switch("bugsy"));
    world.wait("Bugsy", |view| name(view) == "Bugsy" && view.can_submit()).await;
    assert_eq!(last(&world.say("Hi").await), "Okay.");
    assert!(world.sent_to("bugsy-on-pc").last().is_some_and(|it| it.starts_with("Hi\n")));
    let sends = world.server.sends();
    assert!(sends.iter().map(Request::args).filter(|it| it["threadId"] == "bugsy-on-pc").all(|it| it["environmentId"].is_null()));
    assert!(archived(&world).iter().all(|it| it["threadId"] != "bugsy-on-pc"));
    assert!(!put_away(&world).contains(&"bugsy project".to_string()));
    assert_eq!(world.view().problem, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_thread_that_finishes_starting_here_after_the_move_is_put_away() {
    let (mut world, mut mac) = mac_and_pc(PCS[0]).await;
    // Made on the Mac while it was still on 0.4.0, so the PC knows of no conversation for it yet.
    let ham = mac.roster.add("Ham", "Grills", None, &[]).id.clone();
    mac.save();
    mac.publish_as_0_4_0(&world).await;
    world.open();
    world.wait("Ham", |view| names(view).contains(&"Ham") && view.can_submit()).await;
    world.threads.held.lock().unwrap().push("new-1".into());
    world.act(switch(&ham));
    world.until("a thread started here", || world.read("t3.log").contains("thread start")).await;

    // The Mac gets this GucciBot meanwhile and tells of Ham's conversation there.
    mac.roster.get_mut(&ham).unwrap().thread = Some("ham-on-mac".into());
    mac.publish(&world).await;
    world.wait("the move", |view| view.roster.get(&ham).is_some_and(|bot| bot.home.as_deref() == Some("mac"))).await;
    world.threads.held.lock().unwrap().clear();
    world.until("the second one put away", || archived(&world).iter().any(|it| it["threadId"] == "new-1")).await;
    let view = world.wait("Ham", |view| name(view) == "Ham" && view.can_submit()).await;
    assert_eq!(view.roster.current().thread.as_deref(), Some("ham-on-mac"));
    assert_eq!(last(&world.say("Hi").await), "Here, on the Mac.");
}

#[tokio::test]
async fn the_first_bot_stays_here_until_the_age_of_its_thread_is_known() {
    let (mut world, mut mac) = mac_and_pc(PCS[0]).await;
    // Here the first bot's thread is older than the Mac's, but T3 Code doesn't say so at first.
    mac.ledger.since = Some("2026-12-18T12:00:00.000Z".into());
    world.threads.undated.lock().unwrap().push("main".into());
    mac.publish(&world).await;
    world.open();
    world.wait("the others moved", |view| view.roster.get("egg").is_some_and(|bot| bot.home.is_some())).await;
    let looks = world.server.calls("t3_environment_links").len();
    world.until("two more looks", || world.server.calls("t3_environment_links").len() > looks + 2).await;
    let first = |world: &World| world.view().roster.get("first").map(|bot| (bot.thread.clone(), bot.home.clone()));
    assert_eq!(first(&world), Some((Some("main".into()), None)));
    assert!(archived(&world).iter().all(|it| it["threadId"] != "main"));

    world.threads.undated.lock().unwrap().clear();
    let (mut page, _) = world.wait_for("the PC's claim", || told(&world).filter(|(page, _)| page.since.is_some())).await;
    assert_eq!(page.since.as_deref(), Some("2026-12-18T00:00:00.000Z"));
    assert_eq!(first(&world), Some((Some("main".into()), None)));
    assert!(archived(&world).iter().all(|it| it["threadId"] != "main"));
    // So the Mac comes here.
    page.found = Some(Machine { environment: "pc".into(), label: "PC".into() });
    mac.hear(&page);
    let there = mac.roster.get("first").unwrap();
    assert_eq!((there.thread.as_deref(), there.home.as_deref()), (Some("main"), Some("pc")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tidy_up_that_waited_for_a_move_leaves_the_old_thread_put_away() {
    let (mut world, mac) = mac_and_pc(PCS[0]).await;
    world.threads.held_archive.lock().unwrap().push("egg-on-pc".into());
    mac.publish(&world).await;
    world.open();
    world.until("archiving", || archived(&world).iter().any(|it| it["threadId"] == "egg-on-pc")).await;
    // Renamed meanwhile, which tidies it up in T3 Code after that.
    world.act(Act::Rename { id: "egg".into(), name: "Eggbert".into() });
    world.wait("the new name", |view| view.roster.get("egg").is_some_and(|bot| bot.name == "Eggbert")).await;
    let before = world.server.requests().len();
    world.threads.held_archive.lock().unwrap().clear();
    world.wait("the move", |view| view.roster.get("egg").is_some_and(|bot| bot.home.as_deref() == Some("mac"))).await;
    world.until("put away", || put_away(&world).len() == 2).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let requests = world.server.requests();
    let touched: Vec<_> = requests[before..].iter().map(Request::args).filter(|it| it["threadId"] == "egg-on-pc").collect();
    assert!(touched.is_empty(), "{touched:?}");
}

#[tokio::test]
async fn a_mac_set_up_again_is_heard_under_its_new_name_and_nothing_is_put_away() {
    let (world, mut mac) = moved(PCS[0]).await;
    world.until("put away", || put_away(&world).len() == 2).await;
    let before = archived(&world).len();
    // Its GucciBot signs with a new name now, in the same T3 Code, and Overlord's conversation there is a new one.
    mac.ledger.machine = "4e5f6a7b".into();
    mac.ledger.since = Some("2026-12-18T05:00:00.000Z".into());
    mac.roster.get_mut("first").unwrap().thread = Some("overlord-again-on-mac".into());
    mac.save();
    mac.publish(&world).await;
    let is_there = |view: &View| view.roster.current().thread.as_deref() == Some("overlord-again-on-mac");
    world.wait("the new one", |view| is_there(view) && view.can_submit()).await;
    assert_eq!(last(&world.say("Hello").await), "Here, on the Mac.");
    assert_eq!(world.view().roster.get("egg").unwrap().thread.as_deref(), Some("egg-on-mac"));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(archived(&world).len(), before);
}
