//! The bots, the same on every computer.

mod support;

use std::collections::HashMap;

use guccibot_core::{
    orders::ThreadRef,
    roster::{Appearance, Profile, Roster},
    rules::{self, Author, Change},
    speed::Speed,
    sync::{Conversation, Ledger, Machine, Page, Post, Stamp, Step, name_of},
};
use serde_json::{Value, json};
use support::TestServer;

/// One of the user's computers, with what the app would do there.
struct Computer {
    roster: Roster,
    ledger: Ledger,
    /// The mark of each bot's picture file.
    pictures: HashMap<String, u64>,
    /// The time here, in milliseconds.
    now: i64,
    /// It runs GucciBot 0.4.0, from before bots had a home: every computer talks to every bot itself.
    is_old: bool,
    /// What the others' T3 Code calls this computer.
    t3_code: String,
}

impl Computer {
    /// A computer the way it was before there was syncing: just its first bot.
    fn new(machine: &str, first: &str) -> Self {
        let mut bot = Profile::new(first, "Harper");
        bot.id = "first".into();
        let ledger = Ledger { machine: machine.into(), ..Ledger::new() };
        let t3_code = format!("{machine} in T3 Code");
        let mut computer =
            Self { roster: Roster::new(bot), ledger, pictures: HashMap::new(), now: 1_000, is_old: false, t3_code };
        computer.save();
        computer
    }

    /// A computer that started syncing with GucciBot 0.4.0, which stamped every first bot at 0, untouched or not,
    /// and kept nothing of homes. Its first bot has had a thread for a while.
    fn old(machine: &str, first: &str, thread: &str) -> Self {
        let mut computer = Self::new(machine, first);
        let zero = Stamp { at: 0, by: machine.into() };
        for card in &mut computer.ledger.cards {
            card.made = zero.clone();
            for stamp in [&mut card.name.stamp, &mut card.job.stamp, &mut card.voice.stamp, &mut card.color.stamp] {
                *stamp = zero.clone();
            }
            (card.shape, card.speed) = Default::default();
            card.icon.stamp = zero.clone();
        }
        computer.is_old = true;
        computer.edit("first", |bot| bot.thread = Some(thread.into()));
        computer
    }

    /// Now with this GucciBot, which claims the first bot's home with the age of the thread it has for it, if any.
    fn upgrade(&mut self, thread_started: &str) {
        self.is_old = false;
        self.save();
        if self.roster.get("first").is_some_and(|bot| bot.home.is_none() && bot.thread.is_some()) {
            self.ledger.claim(thread_started);
        }
    }

    /// What the app does after every change.
    fn save(&mut self) -> bool {
        self.now += 10;
        let is_changed = self.ledger.observe(&self.roster, &self.pictures, self.now);
        if self.is_old {
            // 0.4.0 knew none of these.
            let ledger = &mut self.ledger;
            (ledger.first, ledger.since) = (None, None);
            (ledger.claims, ledger.machines, ledger.homes) = (HashMap::new(), HashMap::new(), HashMap::new());
        }
        is_changed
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
        page.conversations = (!self.is_old).then(|| self.ledger.conversations(&self.roster));
        let label = format!("the {}", self.ledger.machine);
        page.found = Some(Machine { environment: self.t3_code.clone(), label });
        page
    }

    /// Reads what the other one wrote, and does what that takes. Returns the steps.
    fn hear(&mut self, other: &Computer) -> Vec<Step> {
        self.save();
        let page = other.page();
        self.ledger.forget_replaced([&page]);
        self.ledger.merge(&page);
        let mut steps = self.ledger.plan(&self.roster);
        if self.is_old {
            steps.retain(|step| !matches!(step, Step::Move { .. } | Step::Return(_)));
        }
        for step in &steps {
            match step {
                Step::Group(groups) => self.roster.adopt_groups(groups.clone()),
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
                Step::Move { bot, thread, taught, told_rules } => {
                    if bot == "first" {
                        self.ledger.give_up_first();
                    }
                    let here = self.roster.get_mut(bot).unwrap();
                    (here.thread, here.home, here.taught, here.told_rules) =
                        (Some(thread.id.clone()), thread.environment.clone(), taught.clone(), told_rules.clone());
                }
                Step::Return(bot) => {
                    let here = self.roster.get_mut(bot).unwrap();
                    (here.thread, here.home, here.taught, here.told_rules) = (None, None, None, None);
                }
            }
        }
        assert!(!self.save() || self.is_old, "taking in another computer's changes is no change of this one's");
        steps
    }

    fn bots(&self) -> Vec<(String, String, String)> {
        let mut all: Vec<_> =
            self.roster.bots().iter().map(|bot| (bot.name.clone(), bot.job.clone(), bot.voice.clone())).collect();
        all.sort();
        all
    }

    /// Every group's name, whether it's a team, and the names of its bots.
    fn groups(&self) -> Vec<(String, bool, Vec<String>)> {
        let is_in = |bot: &&Profile, id: &str| self.roster.group_of(&bot.id).is_some_and(|group| group.id == id);
        let names = |id: &str| {
            let mut names: Vec<_> = self.roster.bots().iter().filter(|bot| is_in(bot, id)).map(|bot| bot.name.clone()).collect();
            names.sort();
            names
        };
        let mut all: Vec<_> =
            self.roster.groups().iter().map(|group| (group.name.clone(), group.is_team, names(&group.id))).collect();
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
    assert_eq!(mac.groups(), pc.groups());
    let cards = |computer: &Computer| {
        let mut cards = computer.ledger.cards.clone();
        cards.sort_by(|a, b| a.id.cmp(&b.id));
        cards
    };
    assert_eq!(cards(mac), cards(pc));
    let groups = |computer: &Computer| {
        let mut groups = computer.ledger.groups.clone();
        groups.sort_by(|a, b| a.id.cmp(&b.id));
        groups
    };
    assert_eq!(groups(mac), groups(pc));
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
fn faces_sync_on_creation_and_change_even_with_older_cards() {
    let (mut mac, mut pc) = (Computer::new("mac", "Overlord"), Computer::new("pc", "Overlord"));
    let id = mac.make("Amy", "Plans meals");
    let face = Appearance { shape: 7, color: 9 };
    mac.edit(&id, |bot| bot.choose_appearance(face));
    meet(&mut mac, &mut pc);
    assert_eq!(pc.roster.get(&id).unwrap().appearance(), face);

    let mut old = serde_json::to_value(&pc.ledger).unwrap();
    for card in old["cards"].as_array_mut().unwrap() {
        card.as_object_mut().unwrap().remove("shape");
    }
    pc.ledger = serde_json::from_value(old).unwrap();
    pc.roster.get_mut(&id).unwrap().shape = None;
    pc.edit(&id, |bot| bot.name = "Amelia".into());
    meet(&mut mac, &mut pc);
    assert_eq!(pc.roster.get(&id).unwrap().appearance(), face);

    let changed = Appearance { shape: 3, ..face };
    pc.edit(&id, |bot| bot.choose_appearance(changed));
    meet(&mut mac, &mut pc);
    assert_eq!(mac.roster.get(&id).unwrap().appearance(), changed);
}

#[test]
fn a_tag_syncs_apart_from_the_job_and_stays_cleared() {
    let (mut mac, mut pc) = (Computer::new("mac", "Overlord"), Computer::new("pc", "Overlord"));
    let amy = mac.make("Amy", "Review code");
    mac.edit(&amy, |bot| bot.tag = "Rust".to_string().into());
    meet(&mut mac, &mut pc);
    assert_eq!(pc.roster.get(&amy).unwrap().tag.as_str(), "Rust");

    let mut old = json!(pc.page());
    for card in old["cards"].as_array_mut().unwrap() {
        card.as_object_mut().unwrap().remove("tag");
    }
    let old: Page = serde_json::from_value(old).unwrap();
    assert!(!mac.ledger.merge(&old), "older versions leave the tag alone");

    mac.now = 10_000;
    mac.edit(&amy, |bot| bot.tag = "UI".to_string().into());
    pc.edit(&amy, |bot| bot.job = "Review design".into());
    meet(&mut mac, &mut pc);
    let bot = pc.roster.get(&amy).unwrap();
    assert_eq!((bot.tag.as_str(), bot.job.as_str()), ("UI", "Review design"));
    let stale = mac.page();
    pc.edit(&amy, |bot| bot.tag = Default::default());
    let clear: Page = serde_json::from_value(json!(pc.page())).unwrap();
    mac.ledger.merge(&clear);
    assert!(!mac.ledger.merge(&stale));
    assert!(matches!(&mac.ledger.plan(&mac.roster)[..], [Step::Change(bot)] if bot.id == amy && bot.tag.is_empty()));
}

#[test]
fn tags_from_another_computer_are_short_and_single_line() {
    let mac = Computer::new("mac", "Overlord");
    let mut page = json!(mac.page());
    page["cards"][0]["tag"]["value"] = "  Review\n\t123456789012345678901234👩‍💻extra ".into();
    let page: Page = serde_json::from_value(page).unwrap();
    assert_eq!(page.cards[0].tag.value.as_str(), "Review 123456789012345678901234👩‍💻");
}

#[test]
fn a_speed_goes_everywhere_and_cards_from_before_speeds_still_read() {
    let (mut mac, mut pc) = (Computer::new("mac", "Overlord"), Computer::new("pc", "Overlord"));
    let amy = mac.make("Amy", "");
    let fast = Speed::try_from(1.3).ok();
    mac.edit(&amy, |bot| bot.speed = fast);
    meet(&mut mac, &mut pc);
    assert_eq!(pc.roster.get(&amy).unwrap().speed, fast);

    let mut old = serde_json::to_value(pc.page()).unwrap();
    for card in old["cards"].as_array_mut().unwrap() {
        card.as_object_mut().unwrap().remove("speed");
    }
    let old: Page = serde_json::from_value(old).unwrap();
    assert!(old.cards.iter().all(|card| card.speed.value.is_none()));
    assert!(!mac.ledger.merge(&old), "a computer that knows no speeds doesn't undo one");
    pc.edit(&amy, |bot| bot.speed = None);
    meet(&mut mac, &mut pc);
    assert_eq!(mac.roster.get(&amy).unwrap().speed, None);
}

/// Amy and Bugsy on a team, Cleo in a group, on both computers.
/// What the user does in a bot's window.
fn change_rules(computer: &mut Computer, bot: &str, change: &Change<String>) {
    computer.edit(bot, |bot| assert!(rules::apply(&mut bot.rules, change, Author::User, 1)));
}

fn rules_of(computer: &Computer, bot: &str) -> Vec<(String, bool)> {
    computer.roster.get(bot).unwrap().rules.iter().map(|rule| (rule.text.clone(), rule.is_on)).collect()
}

#[test]
fn rules_go_everywhere_and_the_newer_change_wins() {
    let (mut mac, mut pc) = (Computer::new("mac", "Overlord"), Computer::new("pc", "Overlord"));
    let amy = mac.make("Amy", "");
    change_rules(&mut mac, &amy, &Change::Add { text: "Be brief".into() });
    meet(&mut mac, &mut pc);
    let rules = mac.roster.get(&amy).unwrap().rules.clone();
    assert_eq!(pc.roster.get(&amy).unwrap().rules, rules, "a new bot comes with its rules");
    change_rules(&mut pc, &amy, &Change::Add { text: "Be kind".into() });
    meet(&mut mac, &mut pc);
    assert_eq!(rules_of(&mac, &amy), [("Be brief".into(), true), ("Be kind".into(), true)]);

    // Copied to another bot on one computer, they're with that bot on the other.
    let bugsy = mac.make("Bugsy", "");
    meet(&mut mac, &mut pc);
    let both = pc.roster.get(&amy).unwrap().rules.clone();
    pc.edit(&bugsy, |bot| assert!(rules::copy(&mut bot.rules, &both, 2)));
    meet(&mut mac, &mut pc);
    assert_eq!(rules_of(&mac, &bugsy), rules_of(&mac, &amy));

    // Made apart, the later one wins on both, whichever hears first.
    let id = rules[0].id.clone();
    change_rules(&mut mac, &amy, &Change::Remove { rule: id.clone() });
    pc.now = mac.now + 100;
    change_rules(&mut pc, &amy, &Change::Switch { rule: id, is_on: false });
    meet(&mut mac, &mut pc);
    let newer = [("Be brief".into(), false), ("Be kind".into(), true)];
    assert_eq!([rules_of(&mac, &amy), rules_of(&pc, &amy)], [newer.clone(), newer.clone()]);

    // A GucciBot from before there were rules leaves them out of its page.
    let mut page = serde_json::to_value(mac.page()).unwrap();
    for card in page["cards"].as_array_mut().unwrap() {
        card.as_object_mut().unwrap().remove("rules");
    }
    let old: Page = serde_json::from_value(page).unwrap();
    assert!(!mac.ledger.merge(&old));
    assert_eq!(rules_of(&mac, &amy), newer);
}

fn grouped() -> (Computer, Computer, [String; 3]) {
    let (mut mac, mut pc) = (Computer::new("mac", "Overlord"), Computer::new("pc", "Overlord"));
    let bots = ["Amy", "Bugsy", "Cleo"].map(|name| mac.make(name, ""));
    mac.roster.team_up(&bots[1], &bots[0]);
    mac.roster.make_group(Some(&bots[2]));
    mac.save();
    meet(&mut mac, &mut pc);
    (mac, pc, bots)
}

fn group(name: &str, is_team: bool, bots: &[&str]) -> (String, bool, Vec<String>) {
    (name.into(), is_team, bots.iter().map(|bot| bot.to_string()).collect())
}

#[test]
fn groups_and_teams_go_everywhere_and_changes_made_apart_all_survive() {
    let (mut mac, mut pc, [amy, _, cleo]) = grouped();
    assert_eq!(pc.groups(), [group("Amy & Bugsy", true, &["Amy", "Bugsy"]), group("New Group", false, &["Cleo"])]);

    let [team, plain] = [&amy, &cleo].map(|bot| pc.roster.group_of(bot).unwrap().id.clone());
    pc.roster.group_mut(&team).unwrap().name = "Kitchen".into();
    pc.roster.move_to("first", Some(&plain));
    pc.save();
    mac.roster.group_mut(&team).unwrap().is_team = false;
    mac.roster.group_mut(&plain).unwrap().is_team = true;
    mac.roster.move_to(&amy, None);
    mac.save();
    meet(&mut mac, &mut pc);
    assert_eq!(mac.groups(), [group("Kitchen", false, &["Bugsy"]), group("New Group", true, &["Cleo", "Overlord"])]);
}

#[test]
fn a_group_that_was_removed_stays_gone_even_with_a_bot_moved_there_meanwhile() {
    let (mut mac, mut pc, [amy, _, cleo]) = grouped();
    let team = mac.roster.group_of(&amy).unwrap().id.clone();
    mac.roster.remove_group(&team);
    mac.save();
    pc.roster.move_to(&cleo, Some(&team));
    pc.roster.group_mut(&team).unwrap().name = "Kitchen".into();
    pc.save();
    meet(&mut mac, &mut pc);
    assert_eq!(pc.groups(), [group("New Group", false, &[])]);
    assert_eq!((mac.roster.group_of(&cleo), pc.roster.group_of(&cleo)), (None, None));
}

#[test]
fn a_team_that_empties_while_hearing_from_another_computer_waits_for_the_rest() {
    let (mut mac, mut pc, [amy, bugsy, _]) = grouped();
    pc.delete(&amy);
    pc.edit(&bugsy, |bot| bot.group = None);
    meet(&mut mac, &mut pc);
    assert_eq!(mac.groups(), [group("Amy & Bugsy", true, &[]), group("New Group", false, &["Cleo"])]);
}

#[test]
fn a_computer_that_knows_no_groups_undoes_none_and_gets_them_once_it_does() {
    let (mut mac, mut pc, [amy, ..]) = grouped();
    // The page and the ledger of a GucciBot from before groups.
    let forget = |mut saved: Value| {
        saved.as_object_mut().unwrap().remove("groups");
        for card in saved["cards"].as_array_mut().unwrap() {
            card.as_object_mut().unwrap().remove("group");
        }
        saved
    };
    let old: Page = serde_json::from_value(forget(json!(pc.page()))).unwrap();
    let before = mac.groups();
    assert!(!mac.ledger.merge(&old));
    assert!(mac.ledger.plan(&mac.roster).is_empty());

    pc.ledger = serde_json::from_value(forget(json!(pc.ledger))).unwrap();
    pc.roster.adopt_groups(vec![]);
    let ids: Vec<_> = pc.roster.bots().iter().map(|bot| bot.id.clone()).collect();
    ids.iter().for_each(|id| pc.roster.get_mut(id).unwrap().group = None);
    pc.edit(&amy, |bot| bot.job = "Plans meals".into());
    meet(&mut mac, &mut pc);
    assert_eq!((mac.groups(), mac.roster.get(&amy).unwrap().job.as_str()), (before, "Plans meals"));
}

#[test]
fn groups_made_apart_keep_their_order_on_each_computer_without_any_back_and_forth() {
    let (mut mac, mut pc) = (Computer::new("mac", "Overlord"), Computer::new("pc", "Overlord"));
    mac.roster.make_group(None);
    pc.roster.make_group(None);
    let first = |computer: &Computer| computer.roster.groups()[0].id.clone();
    let before = (first(&mac), first(&pc));
    meet(&mut mac, &mut pc);
    assert_eq!((first(&mac), first(&pc)), before);
    assert!(mac.hear(&pc).is_empty() && pc.hear(&mac).is_empty());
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

    mac.edit(&amy, |bot| {
        (bot.thread, bot.taught, bot.told_rules) =
            (Some("amy-on-mac".into()), Some("12 Plans meals".into()), Some("1. Be brief".into()));
    });
    pc.edit(&bugsy, |bot| bot.thread = Some("bugsy-on-pc".into()));
    let steps = pc.hear(&mac);
    let thread = ThreadRef { id: "amy-on-mac".into(), environment: Some("mac in T3 Code".into()) };
    assert_eq!(
        steps,
        [Step::Move { bot: amy.clone(), thread, taught: Some("12 Plans meals".into()), told_rules: Some("1. Be brief".into()) }]
    );
    meet(&mut mac, &mut pc);
    assert_eq!(talks_in(&pc, &amy), on("mac in T3 Code", "amy-on-mac"));
    assert_eq!(talks_in(&mac, &bugsy), on("pc in T3 Code", "bugsy-on-pc"));
    assert_eq!(pc.ledger.label("mac"), Some("the mac"));
    // Each tells only of its own, and nothing moves twice.
    assert_eq!(pc.page().conversations.unwrap().keys().collect::<Vec<_>>(), [&bugsy]);
    assert!(pc.hear(&mac).is_empty() && mac.hear(&pc).is_empty());

    // A new conversation at home is where the others talk from then on.
    mac.edit(&amy, |bot| bot.thread = Some("amy-again".into()));
    pc.hear(&mac);
    assert_eq!(talks_in(&pc, &amy), on("mac in T3 Code", "amy-again"));
    let expected = Conversation {
        thread: "amy-again".into(),
        taught: Some("12 Plans meals".into()),
        told_rules: Some("1. Be brief".into()),
    };
    assert_eq!(pc.ledger.homes["mac"].get(&amy), Some(&expected));
}

/// The Mac's GucciBot has an id that sorts after the PC's, and before.
const PCS: [&str; 2] = ["1a2b3c4d", "a7f57312"];
const MAC: &str = "3f5ddf16";
const LONG_AGO: &str = "2025-03-01T09:00:00.000Z";
const TODAY: &str = "2026-12-18T01:00:00.000Z";

fn overlord() -> (Option<String>, Option<String>) {
    on(&format!("{MAC} in T3 Code"), "overlord")
}

#[test]
fn the_first_bot_lives_where_its_thread_is_oldest_whichever_upgrades_first() {
    for pc_id in PCS {
        // The Mac upgrades first. The PC, fresh on 0.4.0, stamped its untouched first bot at 0 like a real one.
        let (mut mac, mut pc) = (Computer::old(MAC, "Overlord", "overlord"), Computer::old(pc_id, "GucciBot", "pc-first"));
        meet(&mut mac, &mut pc);
        mac.upgrade(LONG_AGO);
        meet(&mut mac, &mut pc);
        assert_eq!(mac.ledger.home("first"), None, "{pc_id}");
        assert!(mac.ledger.plan(&mac.roster).is_empty(), "{pc_id}");
        pc.upgrade(TODAY);
        meet(&mut mac, &mut pc);
        assert_eq!((mac.ledger.home("first"), pc.ledger.home("first")), (None, Some(MAC)), "{pc_id}");
        assert_eq!((talks_in(&mac, "first"), talks_in(&pc, "first")), ((Some("overlord".into()), None), overlord()));
        assert_eq!(pc.page().since, None, "it gave up its claim");

        // The PC upgrades first. Until the Mac claims, it keeps talking in its own thread.
        let (mut mac, mut pc) = (Computer::old(MAC, "Overlord", "overlord"), Computer::old(pc_id, "GucciBot", "pc-first"));
        meet(&mut mac, &mut pc);
        pc.upgrade(TODAY);
        meet(&mut mac, &mut pc);
        assert_eq!(talks_in(&pc, "first"), (Some("pc-first".into()), None), "{pc_id}");
        mac.upgrade(LONG_AGO);
        meet(&mut mac, &mut pc);
        assert_eq!((mac.ledger.home("first"), pc.ledger.home("first")), (None, Some(MAC)), "{pc_id}");
        assert_eq!((talks_in(&mac, "first"), talks_in(&pc, "first")), ((Some("overlord".into()), None), overlord()));
    }
}

/// The Mac upgrades after the PC, and the first time it can't read how old its thread is.
#[test]
fn a_first_bot_with_a_thread_here_stays_until_this_computers_claim_is_known() {
    for pc_id in PCS {
        let (mut mac, mut pc) = (Computer::old(MAC, "Overlord", "overlord"), Computer::old(pc_id, "GucciBot", "pc-first"));
        meet(&mut mac, &mut pc);
        pc.upgrade(TODAY);
        meet(&mut mac, &mut pc);
        (mac.is_old, mac.ledger.since) = (false, None);
        mac.save();
        assert!(mac.ledger.may_claim(mac.roster.get("first")));
        assert_eq!(mac.hear(&pc), [], "{pc_id}");
        assert_eq!(talks_in(&mac, "first"), (Some("overlord".into()), None));
        // Read the next time, it's the oldest.
        assert!(mac.ledger.claim(LONG_AGO));
        meet(&mut mac, &mut pc);
        assert_eq!((talks_in(&mac, "first"), talks_in(&pc, "first")), ((Some("overlord".into()), None), overlord()));
    }
    // Once it's known and newer, it moves.
    let (mut mac, mut pc) = (Computer::old(MAC, "Overlord", "overlord"), Computer::old(PCS[0], "GucciBot", "pc-first"));
    pc.upgrade(LONG_AGO);
    mac.upgrade(TODAY);
    meet(&mut mac, &mut pc);
    assert_eq!(talks_in(&mac, "first"), on(&format!("{} in T3 Code", PCS[0]), "pc-first"));
    assert!(!mac.ledger.may_claim(mac.roster.get("first")), "it gave up");
}

/// The Mac's GucciBot was set up again: it signs with a new name, from the same T3 Code.
#[test]
fn a_computer_set_up_again_counts_only_under_its_new_name() {
    let again = "4e5f6a7b";
    let both = || {
        let (mut mac, mut pc) = (Computer::old(MAC, "Overlord", "overlord"), Computer::old(PCS[0], "GucciBot", "pc-first"));
        mac.upgrade(LONG_AGO);
        pc.upgrade(TODAY);
        meet(&mut mac, &mut pc);
        assert_eq!(talks_in(&pc, "first"), overlord());
        (mac, pc)
    };
    // Its first bot is in use, with a new thread: the PC talks there.
    let (mac, mut pc) = both();
    let mut mac_again = Computer { t3_code: mac.t3_code.clone(), ..Computer::old(again, "Overlord", "overlord-again") };
    mac_again.upgrade("2026-12-18T05:00:00.000Z");
    let steps = pc.hear(&mac_again);
    let thread = ThreadRef { id: "overlord-again".into(), environment: Some(mac.t3_code.clone()) };
    assert!(steps.contains(&Step::Move { bot: "first".into(), thread, taught: None, told_rules: None }), "{steps:?}");
    assert!(!pc.ledger.claims.contains_key(MAC) && !pc.ledger.homes.contains_key(MAC) && !pc.ledger.machines.contains_key(MAC));
    // Its first bot is untouched, so nobody claims it, and each computer keeps its own again.
    let (mac, mut pc) = both();
    let mac_again = Computer { t3_code: mac.t3_code.clone(), ..Computer::new(again, "GucciBot") };
    assert_eq!(pc.hear(&mac_again), [Step::Return("first".into())]);
    // While its old page is still there too, which one is newer isn't known, so nothing is forgotten.
    let (mac, mut pc) = both();
    let mac_again = Computer { t3_code: mac.t3_code.clone(), ..Computer::new(again, "GucciBot") };
    let (old, new) = (mac.page(), mac_again.page());
    pc.ledger.forget_replaced([&old, &new]);
    assert!(pc.ledger.claims.contains_key(MAC) && pc.ledger.homes.contains_key(MAC));
}

#[test]
fn an_untouched_first_bot_or_one_without_a_thread_makes_no_claim() {
    for pc_id in PCS {
        // Installed after 0.4.0, so its untouched first bot was stamped -1, and the user then talked to it.
        let mut pc = Computer::new(pc_id, "GucciBot");
        pc.edit("first", |bot| bot.thread = Some("pc-first".into()));
        assert!(!pc.ledger.claim(LONG_AGO));
        let mut mac = Computer::old(MAC, "Overlord", "overlord");
        mac.upgrade(TODAY);
        meet(&mut mac, &mut pc);
        assert_eq!((mac.ledger.home("first"), pc.ledger.home("first")), (None, Some(MAC)), "{pc_id}");
        // A Mac without a thread for it claims nothing either, so each keeps its own.
        let (mut mac, mut pc) = (Computer::new(MAC, "Overlord"), Computer::new(pc_id, "GucciBot"));
        mac.upgrade(LONG_AGO);
        meet(&mut mac, &mut pc);
        assert_eq!((mac.ledger.home("first"), pc.ledger.home("first")), (None, None));
    }
    // The same claim twice: the computer's name decides, the same way on both.
    let (mut one, mut two) = (Computer::old("one", "GucciBot", "a"), Computer::old("two", "GucciBot", "b"));
    one.upgrade(TODAY);
    two.upgrade(TODAY);
    meet(&mut one, &mut two);
    assert_eq!((one.ledger.home("first"), two.ledger.home("first")), (None, Some("one")));
}

#[test]
fn a_new_conversation_at_home_keeps_the_claim() {
    let (mut mac, mut pc) = (Computer::old(MAC, "Overlord", "overlord"), Computer::old(PCS[0], "GucciBot", "pc-first"));
    mac.upgrade(LONG_AGO);
    pc.upgrade(TODAY);
    meet(&mut mac, &mut pc);
    mac.edit("first", |bot| bot.thread = Some("overlord-again".into()));
    assert!(!mac.ledger.claim("2026-12-18T02:00:00.000Z"));
    meet(&mut mac, &mut pc);
    assert_eq!(talks_in(&pc, "first"), on(&format!("{MAC} in T3 Code"), "overlord-again"));
}

/// The user's PC was set up again, so its GucciBot has a new name, and the old one has no page any more.
#[test]
fn a_bot_whose_home_is_gone_keeps_talking_here() {
    let mut old_pc = Computer::new("ebeadd55", "Overlord");
    let bugsy = old_pc.make("Bugsy", "Tracks bugs");
    let mut mac = Computer::new(MAC, "Overlord");
    meet(&mut mac, &mut old_pc);
    let mut pc = Computer::new(PCS[1], "GucciBot");
    meet(&mut mac, &mut pc);
    // The PC's T3 Code may still have the old one's page, from 0.4.0.
    old_pc.is_old = true;
    pc.hear(&old_pc);
    pc.edit(&bugsy, |bot| bot.thread = Some("bugsy-on-pc".into()));
    meet(&mut mac, &mut pc);
    assert_eq!((pc.ledger.home(&bugsy), pc.ledger.tells_homes("ebeadd55")), (Some("ebeadd55"), false));
    assert_eq!(talks_in(&pc, &bugsy), (Some("bugsy-on-pc".into()), None));
    assert!(pc.ledger.plan(&pc.roster).is_empty() && pc.page().conversations.unwrap().is_empty());
}

#[test]
fn a_thread_only_counts_on_the_computer_that_told_of_it() {
    let (mut mac, mut pc, mut vm) =
        (Computer::new(MAC, "Overlord"), Computer::new(PCS[0], "Overlord"), Computer::new("vm", "Overlord"));
    let amy = mac.make("Amy", "");
    meet(&mut mac, &mut pc);
    meet(&mut vm, &mut pc);
    // Another computer claims to have her thread, which isn't her home's.
    vm.edit(&amy, |bot| bot.thread = Some("amy-on-vm".into()));
    vm.ledger.cards.iter_mut().find(|card| card.id == amy).unwrap().made.by = "vm".into();
    let mut page = vm.page();
    page.conversations = Some(vm.ledger.conversations(&vm.roster));
    page.cards.clear();
    pc.ledger.merge(&page);
    assert!(pc.ledger.plan(&pc.roster).is_empty());
    mac.edit(&amy, |bot| bot.thread = Some("amy-on-mac".into()));
    pc.hear(&mac);
    assert_eq!(talks_in(&pc, &amy), on(&format!("{MAC} in T3 Code"), "amy-on-mac"));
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
    let (mut mac, mut pc) = (Computer::new("mac", "Overlord"), Computer::new("pc", "GucciBot"));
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
        let (mut mac, mut pc) = (Computer::new("mac", "Overlord"), Computer::new("pc", "GucciBot"));
        mac.edit("first", |bot| bot.voice = "Zoey".into());
        mac.ledger.cards[0].voice.stamp.at = 0;
        if mac_hears_first {
            mac.hear(&pc);
        }
        meet(&mut mac, &mut pc);
        assert_eq!(pc.bots(), [("Overlord".into(), String::new(), "Zoey".into())]);
    }
    // Two new computers: the same first bot, either way.
    let (mut one, mut two) = (Computer::new("one", "GucciBot"), Computer::new("two", "GucciBot"));
    meet(&mut one, &mut two);
    assert_eq!(one.names(), ["GucciBot"]);
    // Once named on the new computer, it's a change like any other, and wins.
    let (mut mac, mut pc) = (Computer::new("mac", "Overlord"), Computer::new("pc", "GucciBot"));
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
    // A page from a newer GucciBot is left for that one.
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
