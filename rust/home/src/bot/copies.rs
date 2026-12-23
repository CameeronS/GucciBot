//! GucciBot up to 0.9.8 copied the user's bots to all of their computers. Here the bots that are only a copy are told
//! from the others once, by what that version saved, so that no round runs twice. What it saved stays in the file for it.

use std::collections::{BTreeMap, HashMap};

use guccibot_core::roster::FIRST_ID;
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Map, Value, json};

/// By the id of a bot that is a copy, what the user calls the computer with its chat and rounds.
pub type LivesOn = BTreeMap<String, String>;

const SOME_COMPUTER: &str = "another computer";

/// What the older version knew of the bots on all the computers. It called this the ledger.
#[derive(Deserialize)]
struct Ledger {
    /// This computer.
    machine: String,
    cards: Vec<Card>,
    /// Since when this computer's own first bot has its chat.
    since: Option<String>,
    /// The same for the other computers.
    #[serde(default)]
    claims: HashMap<String, String>,
    #[serde(default)]
    machines: HashMap<String, Machine>,
}

#[derive(Deserialize)]
struct Card {
    id: String,
    made: Made,
}

#[derive(Deserialize)]
struct Made {
    by: String,
}

#[derive(Deserialize)]
struct Machine {
    #[serde(default)]
    label: String,
}

impl Ledger {
    /// The computer that a bot lives on: the one that made it, and for the first bot the one with the oldest chat. None when
    /// the older version didn't know, or had forgotten that computer.
    fn home(&self, bot: &str) -> Option<&str> {
        if bot == FIRST_ID {
            let own = self.since.iter().map(|since| (since, &self.machine));
            let claims = own.chain(self.claims.iter().map(|(machine, since)| (since, machine)));
            claims.filter_map(|(since, machine)| Some((since.parse::<Timestamp>().ok()?, machine.as_str()))).min().map(|it| it.1)
        } else {
            self.cards.iter().find(|card| card.id == bot).map(|card| card.made.by.as_str())
        }
    }

    fn label(&self, machine: &str) -> &str {
        let label = self.machines.get(machine).map(|machine| machine.label.as_str());
        label.filter(|label| !label.is_empty()).unwrap_or(SOME_COMPUTER)
    }
}

/// Adds `livesOn` to settings that an older version saved last. It wrote a bot's `home`, which this one never does.
pub fn carry_over(saved: &mut Map<String, Value>) {
    let read = |saved: &Map<String, Value>, key: &str| saved.get(key).cloned().unwrap_or_default();
    let ledger: Option<Ledger> = serde_json::from_value(read(saved, "sync")).ok();
    // The computers with guccibot-node. A bot could be sent to one of those too, but its chat stayed here.
    let nodes = read(saved, "environments");
    let nodes: Vec<&Value> = nodes.as_array().into_iter().flatten().map(|node| &node["id"]).collect();
    let mut lives_on: LivesOn = serde_json::from_value(read(saved, "livesOn")).unwrap_or_default();
    let is_done = saved.contains_key("livesOn");
    let bots = saved.get_mut("bots").and_then(|roster| roster.get_mut("bots")).and_then(Value::as_array_mut);
    let bots: Vec<_> = bots.into_iter().flatten().filter_map(Value::as_object_mut).collect();
    if is_done && !bots.iter().any(|bot| bot.contains_key("home")) {
        return;
    }
    for bot in bots {
        let id = bot.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let is_far = bot.remove("home").is_some_and(|home| !home.is_null() && !nodes.contains(&&home));
        let known = ledger.as_ref().and_then(|ledger| Some((ledger, ledger.home(&id)?)));
        let home = match known {
            Some((ledger, home)) => (home != ledger.machine).then(|| ledger.label(home)),
            None => is_far.then_some(SOME_COMPUTER),
        };
        if is_far {
            // They are about the thread on the other computer, so the next chat here starts without them.
            ["thread", "taught", "told_rules", "placed", "shown"].iter().for_each(|key| _ = bot.remove(*key));
        }
        if let Some(home) = home {
            lives_on.insert(id, home.into());
        }
    }
    saved.insert("livesOn".into(), json!(lives_on));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Saved by GucciBot 0.9.8 with made-up bots. Overlord, Dr. Eggbot and Potato were made on the Mac and Waffle on the PC,
    /// where the user sent it to a guccibot-node. Bugsy's maker is a GucciBot that's gone.
    const MAC: &str = include_str!("tests/v0.9.8/mac.json");
    const PC: &str = include_str!("tests/v0.9.8/pc.json");

    fn carried(old: &str) -> Map<String, Value> {
        let mut saved = serde_json::from_str(old).unwrap();
        carry_over(&mut saved);
        saved
    }

    fn bot<'a>(saved: &'a Map<String, Value>, id: &str) -> &'a Value {
        saved["bots"]["bots"].as_array().unwrap().iter().find(|bot| bot["id"] == id).unwrap()
    }

    #[test]
    fn the_computer_that_made_the_bots_keeps_them_as_they_were() {
        let (old, new) = (serde_json::from_str(MAC).unwrap(), carried(MAC));
        assert_eq!(new["livesOn"], json!({"bugsy": "another computer", "w": "PC"}));
        for id in ["first", "egg", "potato", "bugsy"] {
            assert_eq!(bot(&new, id), bot(&old, id));
        }
    }

    #[test]
    fn a_computer_with_copies_keeps_them_and_knows_where_they_live() {
        let (old, new) = (serde_json::from_str(PC).unwrap(), carried(PC));
        let lives_on = json!({"bugsy": "another computer", "egg": "Mac", "first": "Mac", "potato": "Mac"});
        assert_eq!(new["livesOn"], lives_on);
        // Its thread is on the Mac, and everything about the bot itself stays.
        let mut overlord = bot(&old, "first").clone();
        ["home", "thread", "taught"].iter().for_each(|key| _ = overlord.as_object_mut().unwrap().remove(*key));
        assert_eq!(bot(&new, "first"), &overlord);
        assert_eq!(bot(&new, "bugsy"), bot(&old, "bugsy"), "it had its chat here");
        // For the older version, should the user go back to it.
        assert!(["sync", "environments", "connectUrl"].iter().all(|key| new[*key] == old[*key]));
    }

    #[test]
    fn a_bot_sent_to_a_guccibot_node_has_its_chat_and_rounds_here_again() {
        let (old, new) = (serde_json::from_str(PC).unwrap(), carried(PC));
        let mut waffle = bot(&old, "w").clone();
        assert_eq!(waffle.as_object_mut().unwrap().remove("home"), Some(json!("studio")));
        assert_eq!(bot(&new, "w"), &waffle);
        assert!(new["livesOn"].get("w").is_none());
    }

    #[test]
    fn it_happens_once_unless_the_older_version_ran_again() {
        let mut saved = carried(PC);
        let done = saved.clone();
        saved["sync"]["machine"] = "someone else".into();
        carry_over(&mut saved);
        assert_eq!((&saved["livesOn"], &saved["bots"]), (&done["livesOn"], &done["bots"]));

        let mut saved = done.clone();
        let potato = saved["bots"]["bots"].as_array_mut().unwrap().iter_mut().find(|bot| bot["id"] == "potato").unwrap();
        (potato["home"], potato["thread"]) = ("mac".into(), "potato-on-mac".into());
        carry_over(&mut saved);
        assert_eq!(saved, done);
    }

    /// The older version forgot what it knew of a computer whose GucciBot was set up again, and ran no rounds of a bot with
    /// its thread elsewhere.
    #[test]
    fn a_bot_with_its_thread_elsewhere_is_a_copy_when_the_ledger_doesnt_know_it() {
        let mut saved: Map<String, Value> = serde_json::from_str(PC).unwrap();
        saved["sync"]["claims"] = json!({});
        saved["sync"].as_object_mut().unwrap().remove("since");
        saved["sync"]["cards"].as_array_mut().unwrap().retain(|card| card["id"] != "potato");
        carry_over(&mut saved);
        let there = "another computer";
        assert_eq!(saved["livesOn"], json!({"bugsy": there, "egg": "Mac", "first": there, "potato": there}));
    }

    /// Such as one sent to a guccibot-node that was taken off the list since. No other computer runs its rounds.
    #[test]
    fn a_bot_made_here_is_never_a_copy() {
        let mut saved: Map<String, Value> = serde_json::from_str(PC).unwrap();
        saved["environments"] = json!([]);
        carry_over(&mut saved);
        assert!(saved["livesOn"].get("w").is_none());
    }

    #[test]
    fn without_a_ledger_only_a_bot_with_its_thread_elsewhere_is_a_copy() {
        let mut saved: Map<String, Value> = serde_json::from_str(PC).unwrap();
        saved.remove("sync");
        carry_over(&mut saved);
        let there = "another computer";
        assert_eq!(saved["livesOn"], json!({"egg": there, "first": there, "potato": there}));
        assert_eq!(carried(r#"{"theme": "dark"}"#)["livesOn"], json!({}));
    }
}
