//! The bots, the same on every computer.

mod support;

use std::collections::HashMap;

use serde_json::{Value, json};
use support::TestServer;
use t3bot_core::{
    orders::ThreadRef,
    roster::{Profile, Roster},
    sync::{Conversation, Ledger, Machine, Page, Post, Stamp, Step, name_of},
};

/// One of the user's computers, with what the app would do there.
struct Computer {
    roster: Roster,
    ledger: Ledger,
    /// The mark of each bot's picture file.
    pictures: HashMap<String, u64>,
    /// The time here, in milliseconds.
    now: i64,
}

impl Computer {
    /// A computer the way it was before there was syncing: just its first bot.
    fn new(machine: &str, first: &str) -> Self {
        let mut bot = Profile::new(first, "Harper");
        bot.id = "first".into();
        let ledger = Ledger { machine: machine.into(), ..Ledger::new() };
        let mut computer = Self { roster: Roster::new(bot), ledger, pictures: HashMap::new(), now: 1_000 };
        computer.save();
        computer
    }

    /// What the app does after every change.
    fn save(&mut self) -> bool {
        self.now += 10;
        self.ledger.observe(&self.roster, &self.pictures, self.now)
    }

    fn make(&mut self, name: &str, job: &str) -> String {
        let id = self.roster.add(name, job, None, &["Alfie", "Zoey"]).id.clone();
        self.save();
        id
    }

    fn edit(&mut self, id: &str, change: impl FnOnce(&mut Profile)) {
        change(self.roster.get_mut(id).unwrap());
        self.save();
    }

    fn delete(&mut self, id: &str) {
        self.roster.remove(id);
        self.save();
    }

    /// What this one tells the others, as the reader finds it.
    fn page(&self) -> Page {
        let mut page = self.ledger.page();
        page.conversations = self.ledger.conversations(&self.roster);
        let machine = &self.ledger.machine;
        page.found = Some(Machine { environment: format!("{machine} in T3 Code"), label: format!("the {machine}") });
        page
    }

    /// Reads what the other one wrote, and does what that takes. Returns the steps.
    fn hear(&mut self, other: &Computer) -> Vec<Step> {
        self.save();
        self.ledger.merge(&other.page());
        let steps = self.ledger.plan(&self.roster);
        for step in &steps {
            match step {
                Step::Add(bot) => self.roster.adopt(bot.clone()),
                Step::Change(bot) => *self.roster.get_mut(&bot.id).unwrap() = bot.clone(),
                Step::Delete(id) => self.roster.remove(id),
                Step::Wear { bot, picture: Some(name) } => {
                    // A smaller copy, so its file is another one than where the picture was chosen.
                    let file = u64::from_str_radix(name, 16).unwrap() + 1;
                    self.pictures.insert(bot.clone(), file);
                    self.ledger.wear(bot, file, name.clone());
                }
                Step::Wear { bot, picture: None } => {
                    self.pictures.remove(bot);
                    self.ledger.worn.remove(bot);
                }
                Step::Move { bot, thread, taught } => {
                    let here = self.roster.get_mut(bot).unwrap();
                    (here.thread, here.home, here.taught) = (Some(thread.id.clone()), thread.environment.clone(), taught.clone());
                }
                Step::Return(bot) => {
                    let here = self.roster.get_mut(bot).unwrap();
                    (here.thread, here.home, here.taught) = (None, None, None);
                }
            }
        }
        assert!(!self.save(), "taking in another computer's changes is no change of this one's");
        steps
    }

    fn bots(&self) -> Vec<(String, String, String)> {
        let mut all: Vec<_> =
            self.roster.bots().iter().map(|bot| (bot.name.clone(), bot.job.clone(), bot.voice.clone())).collect();
        all.sort();
        all
    }

    fn names(&self) -> Vec<String> {
        self.bots().into_iter().map(|(name, _, _)| name).collect()
    }
}

/// Both hear each other, and then have the same bots.
fn meet(mac: &mut Computer, pc: &mut Computer) {
    pc.hear(mac);
    mac.hear(pc);
    pc.hear(mac);
    assert_eq!(mac.bots(), pc.bots());
    let cards = |computer: &Computer| {
        let mut cards = computer.ledger.cards.clone();
        cards.sort_by(|a, b| a.id.cmp(&b.id));
        cards
    };
    assert_eq!(cards(mac), cards(pc));
}

#[test]
fn a_bot_made_on_either_computer_shows_up_on_both() {
    let (mut mac, mut pc) = (Computer::new("mac", "Overlord"), Computer::new("pc", "Overlord"));
    let amy = mac.make("Amy", "Plans meals");
    let bugsy = pc.make("Bugsy", "Tracks bugs");
    let steps = pc.hear(&mac);
    let Some(Step::Add(added)) = steps.first() else { panic!("{steps:?}") };
    assert_eq!((&added.id, &added.name, &added.job), (&amy, &"Amy".to_string(), &"Plans meals".to_string()));
    assert_eq!((added.thread.as_ref(), added.model.as_ref()), (None, None), "it gets a thread of its own here");
    meet(&mut mac, &mut pc);
    assert_eq!(mac.names(), ["Amy", "Bugsy", "Overlord"]);
    assert_eq!(mac.roster.get(&bugsy).unwrap().voice, pc.roster.get(&bugsy).unwrap().voice);
    assert_eq!(mac.roster.current().id, "first", "who the user talks to stays each computer's own");
}

#[test]
fn what_stays_on_each_computer_isnt_touched() {
    let (mut mac, mut pc) = (Computer::new("mac", "Overlord"), Computer::new("pc", "Overlord"));
    let amy = mac.make("Amy", "");
    meet(&mut mac, &mut pc);
    pc.edit(&amy, |bot| (bot.model, bot.placed) = (Some("codex/x".into()), Some("pc-thread".into())));
    assert!(!pc.save());
    mac.edit(&amy, |bot| (bot.thread, bot.placed) = (Some("mac-thread".into()), Some("mac-thread".into())));
    mac.edit(&amy, |bot| bot.name = "Amelia".into());
    meet(&mut mac, &mut pc);
    let (on_mac, on_pc) = (mac.roster.get(&amy).unwrap(), pc.roster.get(&amy).unwrap());
    assert_eq!((on_mac.name.as_str(), on_pc.name.as_str()), ("Amelia", "Amelia"));
    assert_eq!((on_mac.model.as_deref(), on_pc.model.as_deref()), (None, Some("codex/x")));
    assert_eq!((on_mac.placed.as_deref(), on_pc.placed.as_deref()), (Some("mac-thread"), Some("pc-thread")));
}

// MARK: One conversation per bot

fn on(environment: &str, thread: &str) -> (Option<String>, Option<String>) {
    (Some(thread.into()), Some(environment.into()))
}

fn talks_in(computer: &Computer, bot: &str) -> (Option<String>, Option<String>) {
    let bot = computer.roster.get(bot).unwrap();
    (bot.thread.clone(), bot.home.clone())
}

#[test]
fn a_bot_lives_on_the_computer_that_made_it_and_the_others_talk_to_it_there() {
    let (mut mac, mut pc) = (Computer::new("mac", "Overlord"), Computer::new("pc", "Overlord"));
    let amy = mac.make("Amy", "Plans meals");
    let bugsy = pc.make("Bugsy", "Tracks bugs");
    meet(&mut mac, &mut pc);
    assert_eq!((mac.ledger.home(&amy), pc.ledger.home(&amy)), (None, Some("mac")));
    assert_eq!((mac.ledger.home(&bugsy), pc.ledger.home(&bugsy)), (Some("pc"), None));
    // Nowhere to talk to them until their home has a thread.
    assert_eq!((talks_in(&pc, &amy), talks_in(&mac, &bugsy)), ((None, None), (None, None)));

    mac.edit(&amy, |bot| (bot.thread, bot.taught) = (Some("amy-on-mac".into()), Some("12 Plans meals".into())));
    pc.edit(&bugsy, |bot| bot.thread = Some("bugsy-on-pc".into()));
    let steps = pc.hear(&mac);
    let thread = ThreadRef { id: "amy-on-mac".into(), environment: Some("mac in T3 Code".into()) };
    assert_eq!(steps, [Step::Move { bot: amy.clone(), thread, taught: Some("12 Plans meals".into()) }]);
    meet(&mut mac, &mut pc);
    assert_eq!(talks_in(&pc, &amy), on("mac in T3 Code", "amy-on-mac"));
    assert_eq!(talks_in(&mac, &bugsy), on("pc in T3 Code", "bugsy-on-pc"));
    assert_eq!(pc.ledger.label("mac"), Some("the mac"));
    // Each tells only of its own, and nothing moves twice.
    assert_eq!(pc.page().conversations.keys().collect::<Vec<_>>(), [&bugsy]);
    assert!(pc.hear(&mac).is_empty() && mac.hear(&pc).is_empty());

    // A new conversation at home is where the others talk from then on.
    mac.edit(&amy, |bot| bot.thread = Some("amy-again".into()));
    pc.hear(&mac);
    assert_eq!(talks_in(&pc, &amy), on("mac in T3 Code", "amy-again"));
    let expected = Conversation { thread: "amy-again".into(), taught: Some("12 Plans meals".into()) };
    assert_eq!(pc.ledger.conversations.get(&amy), Some(&expected));
}

#[test]
fn the_first_bot_lives_where_it_is_the_real_one() {
    for mac_hears_first in [true, false] {
        let (mut mac, mut pc) = (Computer::new("mac", "Overlord"), Computer::new("pc", "T3Bot"));
        mac.edit("first", |bot| bot.thread = Some("overlord".into()));
        pc.edit("first", |bot| bot.thread = Some("pc-first".into()));
        if mac_hears_first {
            mac.hear(&pc);
        }
        meet(&mut mac, &mut pc);
        assert_eq!((mac.ledger.home("first"), pc.ledger.home("first")), (None, Some("mac")));
        assert_eq!(talks_in(&pc, "first"), on("mac in T3 Code", "overlord"));
        assert_eq!(talks_in(&mac, "first"), (Some("overlord".into()), None));
    }
    // Two new computers agree on one.
    let (mut one, mut two) = (Computer::new("one", "T3Bot"), Computer::new("two", "T3Bot"));
    meet(&mut one, &mut two);
    assert_eq!((one.ledger.home("first"), two.ledger.home("first")), (None, Some("one")));
}

#[test]
fn a_first_bot_that_lost_its_stamp_before_this_was_kept_wins_it_back() {
    let (mut mac, mut pc) = (Computer::new("mac", "Overlord"), Computer::new("pc", "T3Bot"));
    meet(&mut mac, &mut pc);
    // What both wrote down when the earliest stamp always won.
    let untouched = Stamp { at: -1, by: "pc".into() };
    for computer in [&mut mac, &mut pc] {
        computer.ledger.cards.iter_mut().find(|card| card.id == "first").unwrap().made = untouched.clone();
        computer.ledger.first = None;
    }
    assert!(mac.save());
    meet(&mut mac, &mut pc);
    assert_eq!((mac.ledger.home("first"), pc.ledger.home("first")), (None, Some("mac")));
    assert_eq!(pc.ledger.first, Some(untouched));
}

#[test]
fn changes_made_apart_all_carry_over_and_the_latest_of_each_part_wins() {
    let (mut mac, mut pc) = (Computer::new("mac", "Overlord"), Computer::new("pc", "Overlord"));
    let amy = mac.make("Amy", "Plans meals");
    meet(&mut mac, &mut pc);
    // The PC is off for a while, and both change Amy.
    mac.edit(&amy, |bot| bot.name = "Amelia".into());
    pc.edit(&amy, |bot| bot.job = "Plans meals and shopping".into());
    pc.edit(&amy, |bot| bot.voice = "Zoey".into());
    mac.now = pc.now + 100;
    mac.edit(&amy, |bot| bot.voice = "Sterling".into());
    meet(&mut mac, &mut pc);
    assert!(mac.bots().contains(&("Amelia".into(), "Plans meals and shopping".into(), "Sterling".into())));
}

#[test]
fn a_change_after_hearing_from_a_computer_wins_even_when_its_clock_is_behind() {
    let (mut mac, mut pc) = (Computer::new("mac", "Overlord"), Computer::new("pc", "Overlord"));
    mac.now = 1_000_000;
    let amy = mac.make("Amy", "");
    meet(&mut mac, &mut pc);
    pc.edit(&amy, |bot| bot.name = "Amelia".into());
    meet(&mut mac, &mut pc);
    assert_eq!(mac.roster.get(&amy).unwrap().name, "Amelia");
}

#[test]
fn a_deleted_bot_goes_everywhere_and_stays_gone() {
    let (mut mac, mut pc) = (Computer::new("mac", "Overlord"), Computer::new("pc", "Overlord"));
    let amy = mac.make("Amy", "");
    meet(&mut mac, &mut pc);
    let old = pc.ledger.clone();
    mac.delete(&amy);
    // The PC was off, and renamed her before it heard.
    pc.edit(&amy, |bot| bot.name = "Amelia".into());
    let steps = pc.hear(&mac);
    assert!(steps.contains(&Step::Delete(amy.clone())), "{steps:?}");
    meet(&mut mac, &mut pc);
    assert_eq!(pc.names(), ["Overlord"]);
    // A computer that still knows her from before can't bring her back.
    let stale = Computer { ledger: old, ..Computer::new("pc", "Overlord") };
    mac.hear(&stale);
    assert_eq!(mac.names(), ["Overlord"]);
}

#[test]
fn bots_from_before_syncing_lose_to_any_change() {
    let (mut mac, mut pc) = (Computer::new("mac", "Overlord"), Computer::new("pc", "T3Bot"));
    assert_eq!(mac.ledger.cards[0].name.stamp.at, 0);
    pc.edit("first", |bot| bot.job = "Helps".into());
    meet(&mut mac, &mut pc);
    let first = mac.roster.get("first").unwrap();
    // The Mac's name was there from before; the PC's is the one the app gave it. The job is a change.
    assert_eq!((first.name.as_str(), first.job.as_str()), ("Overlord", "Helps"));
}

#[test]
fn a_new_computers_untouched_first_bot_never_replaces_the_first_bot_of_another() {
    for mac_hears_first in [true, false] {
        // "pc" sorts after "mac", so a tie between the two would go the PC's way.
        let (mut mac, mut pc) = (Computer::new("mac", "Overlord"), Computer::new("pc", "T3Bot"));
        mac.edit("first", |bot| bot.voice = "Zoey".into());
        mac.ledger.cards[0].voice.stamp.at = 0;
        if mac_hears_first {
            mac.hear(&pc);
        }
        meet(&mut mac, &mut pc);
        assert_eq!(pc.bots(), [("Overlord".into(), String::new(), "Zoey".into())]);
    }
    // Two new computers: the same first bot, either way.
    let (mut one, mut two) = (Computer::new("one", "T3Bot"), Computer::new("two", "T3Bot"));
    meet(&mut one, &mut two);
    assert_eq!(one.names(), ["T3Bot"]);
    // Once named on the new computer, it's a change like any other, and wins.
    let (mut mac, mut pc) = (Computer::new("mac", "Overlord"), Computer::new("pc", "T3Bot"));
    pc.edit("first", |bot| bot.name = "Robin".into());
    meet(&mut mac, &mut pc);
    assert_eq!(mac.names(), ["Robin"]);
}

#[test]
fn namesakes_made_apart_get_told_apart_the_same_way_everywhere() {
    let (mut mac, mut pc) = (Computer::new("mac", "Overlord"), Computer::new("pc", "Overlord"));
    let older = mac.make("Max", "Cooks");
    pc.now += 500;
    let younger = pc.make("max", "Cleans");
    meet(&mut mac, &mut pc);
    assert_eq!(mac.roster.get(&older).unwrap().name, "Max");
    assert_eq!(mac.roster.get(&younger).unwrap().name, "max 2");
    // The user can call it anything after that.
    pc.edit(&younger, |bot| bot.name = "Maxine".into());
    meet(&mut mac, &mut pc);
    assert_eq!(mac.names(), ["Max", "Maxine", "Overlord"]);
}

#[test]
fn a_picture_goes_along_and_only_where_it_was_chosen_counts_as_a_change() {
    let (mut mac, mut pc) = (Computer::new("mac", "Overlord"), Computer::new("pc", "Overlord"));
    let amy = mac.make("Amy", "");
    mac.pictures.insert(amy.clone(), 0xabc);
    assert!(mac.save());
    assert_eq!(mac.ledger.own_pictures(), [(amy.as_str(), "00000abc")]);
    let steps = pc.hear(&mac);
    assert!(steps.contains(&Step::Wear { bot: amy.clone(), picture: Some(name_of(0xabc)) }), "{steps:?}");
    assert_eq!(pc.pictures[&amy], 0xabd);
    assert_eq!(pc.ledger.own_pictures(), [(amy.as_str(), "00000abc")], "the PC can hand it on");
    meet(&mut mac, &mut pc);
    // Back to its own face, from the PC.
    pc.pictures.remove(&amy);
    pc.save();
    let steps = mac.hear(&pc);
    assert!(steps.contains(&Step::Wear { bot: amy.clone(), picture: None }), "{steps:?}");
    assert!(mac.pictures.is_empty() && mac.ledger.own_pictures().is_empty());
}

#[test]
fn nothing_changes_while_nothing_does() {
    let (mut mac, mut pc) = (Computer::new("mac", "Overlord"), Computer::new("pc", "Overlord"));
    mac.make("Amy", "");
    meet(&mut mac, &mut pc);
    let before = (mac.ledger.clone(), pc.ledger.clone());
    assert!(!mac.save() && !pc.save());
    assert!(!mac.ledger.merge(&pc.ledger.page()) && !pc.ledger.merge(&mac.ledger.page()));
    assert_eq!(before.0.cards, mac.ledger.cards);
    // A page from a newer T3Bot is left for that one.
    let mut newer = Page { version: 99, ..pc.ledger.page() };
    newer.cards[0].id = "from the future".into();
    assert!(!mac.ledger.merge(&newer));
    assert_eq!(before.0.cards, mac.ledger.cards);
}

// MARK: Through T3 Code

fn answer(output: Value) -> Option<(u16, &'static str, String)> {
    Some((200, "application/json", json!({"result": {"structuredContent": output}}).to_string()))
}

#[tokio::test]
async fn each_computer_writes_its_page_in_its_own_t3_code_and_reads_the_others() {
    let mut mac = Computer::new("mac", "Overlord");
    let amy = mac.make("Amy", "Plans meals");
    mac.pictures.insert(amy.clone(), 0xabc);
    mac.save();
    let mut page = mac.ledger.page();
    page.pictures.insert(name_of(0xabc), b"png".to_vec());

    // The Mac's own T3 Code, which has no sync project yet.
    let here = TestServer::scripted(|call| match call.tool().as_str() {
        "t3_project_list" => answer(json!({"projects": [{"id": "other", "workspaceRoot": "/elsewhere"}]})),
        "t3_project_create" => answer(json!({"id": "sync"})),
        _ => answer(json!({})),
    })
    .await;
    let post = Post::new(here.connection(), "/support/sync".as_ref());
    post.publish(&page).await.unwrap();
    let made = here.calls("t3_project_create");
    assert_eq!(made[0].args()["workspaceRoot"], "/support/sync");
    let update = here.calls("t3_project_update")[0].args();
    assert_eq!((update["projectId"].as_str(), update["archived"].as_bool()), (Some("sync"), Some(true)));
    let scripts = update["scripts"].as_array().unwrap().clone();
    assert_eq!(scripts.len(), 2);
    for script in &scripts {
        let command = script["command"].as_str().unwrap();
        assert!(command.starts_with("exit 0 # ") && !command[9..].contains([' ', ';', '&', '|', '$', '`', '\n']), "{command}");
    }

    // The PC's T3 Code, linked to the Mac and to a machine that's off.
    let projects = json!({"projects": [{"id": "sync", "workspaceRoot": "/support/sync", "scripts": scripts}]});
    let there = TestServer::scripted(move |call| match (call.tool().as_str(), call.args()["environmentId"].as_str()) {
        ("t3_environment_links", _) => answer(json!({"links": [
            {"environmentId": "mac", "label": "Mac", "status": "reachable"},
            {"environmentId": "off", "label": "Old", "status": "unreachable"},
            {"environmentId": "broken", "label": "VM", "status": "reachable"},
        ]})),
        ("t3_project_list", Some("mac")) => answer(projects.clone()),
        ("t3_project_list", Some("broken")) => Some((503, "application/json", String::new())),
        ("t3_project_list", _) => answer(json!({"projects": []})),
        _ => answer(json!({})),
    })
    .await;
    let pages = Post::new(there.connection(), "/pc/sync".as_ref()).gather().await.unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!((pages[0].machine.as_str(), &pages[0].cards), ("mac", &mac.ledger.cards));
    assert_eq!(pages[0].pictures[&name_of(0xabc)], b"png");
    let asked: Vec<_> = there.calls("t3_project_list").iter().map(|call| call.args()["environmentId"].clone()).collect();
    assert_eq!(asked, [json!("mac"), json!("broken")], "only machines that answer, and never this one");

    // The next time, the project is there.
    let again = TestServer::scripted(|call| match call.tool().as_str() {
        "t3_project_list" => answer(json!({"projects": [{"id": "sync", "workspaceRoot": "/support/sync"}]})),
        _ => answer(json!({})),
    })
    .await;
    Post::new(again.connection(), "/support/sync".as_ref()).publish(&page).await.unwrap();
    assert!(again.calls("t3_project_create").is_empty());
    assert_eq!(again.calls("t3_project_update")[0].args()["projectId"], "sync");
}
