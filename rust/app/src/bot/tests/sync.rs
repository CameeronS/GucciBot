//! The same bots here and on the user's Mac.

use std::collections::{BTreeMap, HashMap};

use base64::{Engine, engine::general_purpose::STANDARD};
use jiff::Timestamp;
use t3bot_core::{
    roster::{Profile, Roster},
    sync::{Ledger, Page, Post, Step, name_of},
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

    // Talking to her starts a conversation of her own on this computer.
    world.act(switch(&amy));
    let has_own = |view: &View| view.roster.current().thread.as_ref().is_some_and(|thread| thread.starts_with("new-"));
    world.wait("Amy's thread", |view| name(view) == "Amy" && view.can_submit() && has_own(view)).await;

    world.act(Act::Make { name: "Max".into(), job: "Cooks".into(), voice: String::new() });
    let (page, _) = world.wait_for("Max there", || told(&world).filter(|(page, _)| has(page, "Max"))).await;
    mac.hear(&page);
    let mut names: Vec<_> = mac.roster.bots().iter().map(|bot| bot.name.as_str()).collect();
    names.sort();
    assert_eq!(names, ["Amy", "Max", "Pumpkin", "T3Bot", "Waffle", "Zebra"]);
    // What the bot thinks in stays here.
    assert!(page.cards.iter().all(|card| !serde_json::to_string(card).unwrap().contains("new-")));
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
