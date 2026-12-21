//! The bots, the threads they watch, and where those threads go in T3 Code.

mod support;

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

use guccibot_core::{
    Error,
    brain_model::BrainModel,
    client::Snapshot,
    deletion::{Answer, Deletion},
    label, lean_workspace,
    orders::ThreadRef,
    overview::{self, Contact, Machine, Overview},
    place,
    roster::{Profile, Roster},
    shelf::{self, Group, Shelf, StartedThread},
    tag,
    watcher::{self, News, Watch, Watcher},
};
use jiff::{SignedDuration, Timestamp};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use support::{Request, TestServer};

fn decoded<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

fn time(text: &str) -> Timestamp {
    text.parse().unwrap()
}

fn chat(id: &str) -> ThreadRef {
    ThreadRef { id: id.into(), environment: None }
}

/// A tool's answer, the way `TestServer::scripted` wants it.
fn answer(output: Value) -> Option<(u16, &'static str, String)> {
    Some((200, "application/json", json!({"result": {"structuredContent": output}}).to_string()))
}

/// Every tool called, in order, with what it was given.
fn calls(server: &TestServer) -> Vec<(String, Value)> {
    let all = server.requests();
    all.iter().filter(|call| !call.tool().is_empty()).map(|call| (call.tool(), call.args())).collect()
}

fn called(tool: &str, arguments: Value) -> (String, Value) {
    (tool.into(), arguments)
}

#[test]
fn new_bots_look_and_sound_different() {
    let mut first = Profile::new("Overlord", "Zoey");
    (first.id, first.model) = ("first".into(), Some("claudeAgent/x".into()));
    let mut roster = Roster::new(first);
    let max = roster.add("Max", "Cook", None, &["Alfie", "Zoey"]).clone();
    let zed = roster.add("Zed", "", None, &["Alfie", "Zoey"]).clone();
    assert_eq!((max.voice.as_str(), max.model.as_deref()), ("Alfie", Some("claudeAgent/x")));
    assert_eq!(roster.bots().iter().map(|bot| bot.color).collect::<HashSet<_>>().len(), 3);
    assert_eq!(roster.current().id, "first");
    assert_eq!(roster.others().iter().map(|bot| bot.name.as_str()).collect::<Vec<_>>(), ["Max", "Zed"]);
    assert_eq!(roster.named("max").map(|bot| &bot.id), Some(&max.id));
    assert_eq!(roster.named("Ma"), None);
    roster.choose(&zed.id);
    assert_eq!(serde_json::from_str::<Roster>(&serde_json::to_string(&roster).unwrap()).unwrap(), roster);
    roster.remove(&zed.id);
    assert_eq!(roster.current().id, "first");
    roster.remove(&max.id);
    roster.remove("first");
    assert_eq!(roster.bots().iter().map(|bot| bot.id.as_str()).collect::<Vec<_>>(), ["first"]);
}

/// Overlord, Chef, Coach and Scout, by id, all on their own.
fn four() -> (Roster, [String; 4]) {
    let mut roster = Roster::new(Profile::new("Overlord", "Zoey"));
    let mut add = |name| roster.add(name, "", None, &[]).id.clone();
    let [chef, coach, scout] = ["Chef", "Coach", "Scout"].map(&mut add);
    let overlord = roster.current().id.clone();
    (roster, [overlord, chef, coach, scout])
}

/// The name of each group, with whether it's a team, and who's in it.
fn groups(roster: &Roster) -> Vec<(String, Vec<&str>)> {
    let is_in = |bot: &&Profile, id: &str| roster.group_of(&bot.id).is_some_and(|group| group.id == id);
    let names = |id: &str| roster.bots().iter().filter(|bot| is_in(bot, id)).map(|bot| bot.name.as_str()).collect();
    let kind = |is_team| if is_team { " (team)" } else { "" };
    roster.groups().iter().map(|group| (format!("{}{}", group.name, kind(group.is_team)), names(&group.id))).collect()
}

#[test]
fn two_bots_become_a_team_and_others_join_it() {
    let (mut roster, [overlord, chef, coach, scout]) = four();
    roster.team_up(&chef, &chef);
    assert!(roster.groups().is_empty());
    roster.team_up(&coach, &chef);
    assert_eq!(groups(&roster), [("Chef & Coach (team)".into(), vec!["Chef", "Coach"])]);
    roster.team_up(&scout, &coach);
    assert_eq!(groups(&roster), [("Chef & Coach (team)".into(), vec!["Chef", "Coach", "Scout"])]);
    let before = roster.clone();
    roster.team_up(&chef, &scout);
    assert_eq!(roster, before, "they're on the same team already");

    let team = roster.team_of(&coach).unwrap();
    assert_eq!(team.name, "Chef & Coach");
    assert_eq!(team.mates.iter().map(|bot| bot.name.as_str()).collect::<Vec<_>>(), ["Chef", "Scout"]);
    assert_eq!(roster.team_of(&overlord), None);
}

#[test]
fn bots_leave_the_group_they_were_in_to_start_a_team() {
    let (mut roster, [_, chef, coach, scout]) = four();
    roster.make_group(Some(&chef));
    let kitchen = roster.groups()[0].id.clone();
    roster.move_to(&coach, Some(&kitchen));
    assert_eq!(groups(&roster), [("New Group".into(), vec!["Chef", "Coach"])]);
    assert_eq!(roster.team_of(&chef), None, "a group is no team");
    roster.team_up(&scout, &coach);
    assert_eq!(groups(&roster), [("New Group".into(), vec!["Chef"]), ("Coach & Scout (team)".into(), vec!["Coach", "Scout"])]);
    roster.group_mut(&kitchen).unwrap().is_team = true;
    assert_eq!(roster.team_of(&chef), None, "nobody else is on it");
}

#[test]
fn a_team_goes_with_its_last_bot_and_a_group_stays() {
    let (mut roster, [_, chef, coach, _]) = four();
    roster.make_group(Some(&chef));
    let kitchen = roster.groups()[0].id.clone();
    roster.team_up(&coach, &chef);
    roster.move_to(&chef, None);
    assert_eq!(groups(&roster), [("New Group".into(), vec![]), ("Chef & Coach (team)".into(), vec!["Coach"])]);
    roster.move_to(&coach, Some(&kitchen));
    assert_eq!(groups(&roster), [("New Group".into(), vec!["Coach"])]);
    roster.remove_group(&kitchen);
    assert!(roster.groups().is_empty() && roster.get(&coach).unwrap().group.is_none());
}

#[test]
fn a_bot_whose_group_is_gone_is_on_its_own() {
    let (mut roster, [_, chef, coach, _]) = four();
    roster.get_mut(&chef).unwrap().group = Some("gone".into());
    roster.get_mut(&coach).unwrap().group = Some("gone".into());
    assert_eq!((roster.group_of(&chef), roster.team_of(&chef)), (None, None));
    let before = roster.clone();
    roster.move_to(&chef, Some("gone too"));
    assert_eq!(roster, before);
    roster.team_up(&chef, &coach);
    assert_eq!(groups(&roster), [("Coach & Chef (team)".into(), vec!["Chef", "Coach"])]);
    assert_eq!(serde_json::from_str::<Roster>(&serde_json::to_string(&roster).unwrap()).unwrap(), roster);
}

fn order(roster: &Roster) -> Vec<&str> {
    roster.bots().iter().map(|bot| bot.name.as_str()).collect()
}

#[test]
fn bots_are_placed_before_another_or_last() {
    let (mut roster, [overlord, chef, coach, scout]) = four();
    roster.place(&[&scout], None, Some(&chef));
    assert_eq!(order(&roster), ["Overlord", "Scout", "Chef", "Coach"]);
    roster.place(&[&overlord], None, None);
    assert_eq!(order(&roster), ["Scout", "Chef", "Coach", "Overlord"]);
    roster.place(&[&overlord, &scout, &overlord, &"gone".to_string()], None, Some(&chef));
    assert_eq!(order(&roster), ["Overlord", "Scout", "Chef", "Coach"], "in the order given, once each");
    let before = roster.clone();
    roster.place(&[&scout, &chef], None, Some(&chef));
    assert_eq!(roster, before, "before one of the bots it's placing is where they are");
    roster.place(&[&chef], Some("gone"), None);
    assert_eq!(roster, before);
    roster.place(&[&coach, &scout], None, Some(&coach));
    assert_eq!(order(&roster), ["Overlord", "Chef", "Coach", "Scout"], "nothing after them, so last");
}

#[test]
fn bots_are_placed_in_and_out_of_groups() {
    let (mut roster, [overlord, chef, coach, scout]) = four();
    roster.make_group(Some(&chef));
    let kitchen = roster.groups()[0].id.clone();
    roster.place(&[&scout, &overlord], Some(&kitchen), Some(&chef));
    assert_eq!(groups(&roster), [("New Group".into(), vec!["Scout", "Overlord", "Chef"])]);
    roster.place(&[&coach], Some(&kitchen), None);
    assert_eq!(order(&roster), ["Scout", "Overlord", "Chef", "Coach"]);
    roster.place(&[&chef], None, None);
    assert_eq!(order(&roster), ["Scout", "Overlord", "Coach", "Chef"]);
    assert_eq!(groups(&roster), [("New Group".into(), vec!["Scout", "Overlord", "Coach"])]);

    roster.get_mut(&overlord).unwrap().group = Some("gone".into());
    roster.place(&[&chef], None, Some(&overlord));
    assert_eq!(order(&roster), ["Scout", "Chef", "Overlord", "Coach"], "a bot whose group is gone is on its own");
}

#[test]
fn a_team_goes_when_its_last_bots_are_placed_elsewhere() {
    let (mut roster, [overlord, chef, coach, scout]) = four();
    roster.team_up(&coach, &chef);
    let team = roster.groups()[0].id.clone();
    roster.place(&[&scout], Some(&team), Some(&coach));
    assert_eq!(groups(&roster), [("Chef & Coach (team)".into(), vec!["Chef", "Scout", "Coach"])]);
    roster.place(&[&chef, &coach, &scout], None, Some(&overlord));
    assert!(roster.groups().is_empty());
    assert_eq!(order(&roster), ["Chef", "Coach", "Scout", "Overlord"]);
}

/// Each answer is what Foundation's compare gives.
#[test]
fn names_match_whatever_their_case_and_accents() {
    let is_same = |one: &str, other: &str| Roster::new(Profile::new(one, "Zoey")).named(other).is_some();
    for (one, other) in [
        ("José", "JOSE"),
        ("Jose\u{301}", "josé"),
        ("Straße", "STRASSE"),
        ("か\u{3099}", "が"),
        ("ẞ", "ß"),
        ("İpek", "ipek"),
        ("Σίσυφος", "σισυφοσ"),
        ("Фёдор", "федор"),
        ("ﬁn", "FIN"),
    ] {
        assert!(is_same(one, other), "{one} is {other}");
    }
    for (one, other) in [("Max", "Ma"), ("Øre", "ore"), ("Işık", "isik"), ("が", "か"), ("Ａ", "a"), ("각", "가")] {
        assert!(!is_same(one, other), "{one} isn't {other}");
    }
}

#[test]
fn a_thread_says_which_bot_started_it_and_only_once() {
    let bots = ["Potato", "José", "Dr. Eggbot"];
    for (title, labelled) in [
        ("Fix the login page", "[Potato] Fix the login page"),
        ("[Potato] Fix the login page", "[Potato] Fix the login page"),
        ("[potato]Fix the login page", "[Potato] Fix the login page"),
        ("[Potato] [Potato] Fix the login page", "[Potato] Fix the login page"),
        ("[JOSE] Fix the login page", "[Potato] Fix the login page"),
        ("[Dr. Eggbot] [José] Fix the login page", "[Potato] Fix the login page"),
        ("[WIP] Fix the login page", "[Potato] [WIP] Fix the login page"),
        ("[WIP] [Potato] Fix the login page", "[Potato] [WIP] Fix the login page"),
        ("Ask [José] about it", "[Potato] Ask [José] about it"),
        ("[unfinished", "[Potato] [unfinished"),
        ("", "[Potato]"),
    ] {
        assert_eq!(label::put_on(title, "Potato", &bots), labelled, "{title}");
        assert_eq!(label::put_on(labelled, "Potato", &bots), labelled, "{labelled}");
    }
    // Its bot was deleted, so the name isn't among the others any more.
    assert_eq!(label::put_on("[Max] Fix it", "Max", &bots), "[Max] Fix it");
}

#[test]
fn a_thread_is_called_by_its_name_without_the_label() {
    let bots = ["Potato", "José"];
    for (title, name) in [
        ("[Potato] Fix the login page", "Fix the login page"),
        ("[jose] Fix the login page", "Fix the login page"),
        ("[José] [Potato] Fix the login page", "Fix the login page"),
        ("[Potato] [WIP] Fix the login page", "[WIP] Fix the login page"),
        ("[WIP] Fix the login page", "[WIP] Fix the login page"),
        ("Fix the login page", "Fix the login page"),
        ("[Potato]", "[Potato]"),
    ] {
        assert_eq!(label::take_off(title, &bots), name, "{title}");
    }
}

#[test]
fn a_bot_is_tagged_by_its_whole_name() {
    let names = ["Scout", "Scout Two", "Dr. Eggbot", "José"];
    for (text, tagged) in [
        ("@Scout look", vec!["Scout"]),
        ("Ask @scout, (@DR. EGGBOT) and @jose.", vec!["Scout", "Dr. Eggbot", "José"]),
        ("@Scout Two's work", vec!["Scout Two"]),
        ("@Scout Twos", vec!["Scout"]),
        ("@Scout’s work", vec!["Scout"]),
        ("First\n@Scout", vec!["Scout"]),
        ("@Scout and @scout", vec!["Scout"]),
        ("Mail me@scout.com or me_@Scout", vec![]),
        ("@Scouting", vec![]),
        ("@Scout2", vec![]),
        ("@ Scout, Scout and @Dr. Egg", vec![]),
        ("@", vec![]),
    ] {
        assert_eq!(tag::tagged(text, &names), tagged, "{text}");
    }
}

#[test]
fn saying_at_tags_a_bot() {
    let names = ["Scout", "Scout Two", "Home", "max"];
    for (said, written) in [
        ("At Scout, how does Hex do it?", "@Scout, how does Hex do it?"),
        ("Ask at Scout Two and at Scout.", "Ask @Scout Two and @Scout."),
        ("I'm at home", "I'm at home"),
        ("Put it at Home", "Put it @Home"),
        ("Look at Scout's work", "Look at Scout's work"),
        ("Look at Scout’s work", "Look at Scout’s work"),
        ("That Scout is at Scouting", "That Scout is at Scouting"),
        ("At max volume", "At max volume"),
        ("Was ist Scout?", "Was ist Scout?"),
        ("", ""),
    ] {
        assert_eq!(tag::from_speech(said, &names), written, "{said}");
    }
}

fn deletion(names: &[&str]) -> Deletion {
    Deletion { speaker: "first".into(), bots: names.iter().map(|name| Profile::new(name, "Zoey")).collect() }
}

#[test]
fn only_a_clear_yes_deletes_bots() {
    let yes = [
        "Yes.",
        "yes",
        "Yes, please.",
        "Yes, delete Max and Chef.",
        "Yeah, delete them both.",
        "Um, yes.",
        "Yep, do it.",
        "Go ahead and delete them.",
        "Do it.",
        "Sure, go for it.",
        "Okay, please do.",
    ];
    // A noise often comes through as one of these, and the bot's own question could come back as an echo.
    let unclear = [
        "Yeah.",
        "Okay. Yeah.",
        "Mm-hmm, sure.",
        "Delete Max and Chef.",
        "Uh.",
        "Oh, please.",
        "Okay, go.",
        "Huh, delete Max and Chef.",
    ];
    let other = [
        "",
        "No.",
        "No, don't do it.",
        "Yes, but keep Max.",
        "Yes, delete Max.",
        "Yes, only Chef.",
        "Yes?",
        "Do not delete them.",
        "Yes, delete Zed.",
        "Wait, yes or no?",
        "Yeah, so what's the weather?",
        "Okay, that's it, stop.",
    ];
    for (all, answer) in [(&yes[..], Answer::Yes), (&unclear, Answer::Unclear), (&other, Answer::Other)] {
        for text in all {
            assert_eq!(deletion(&["Max", "Chef"]).answer(text), answer, "{text}");
        }
    }
}

#[test]
fn deleting_bots_with_names_of_several_words() {
    for (names, text, answer) in [
        (&["Chef Max", "Chef Zed"][..], "Yes, delete Chef Max.", Answer::Other),
        (&["Chef Max", "Chef Zed"], "Yes, delete Chef Max and Chef Zed.", Answer::Yes),
        (&["Dr. Eggbot"], "Yes, delete Eggbot.", Answer::Yes),
        (&["Chef", "Chef Max"], "Yes, delete Chef Max.", Answer::Other),
        (&["Chef", "Max", "Zed"], "Yes, both.", Answer::Other),
    ] {
        assert_eq!(deletion(names).answer(text), answer, "{names:?}: {text}");
    }
}

/// A bot's name can also be a no. When it's not clear which one they mean, the answer must not be yes.
#[test]
fn a_no_that_is_also_a_name_deletes_nothing() {
    for (name, text) in [
        ("Dr. No", "Okay, no, please."),
        ("Dr. No", "No."),
        ("Dr. No", "Yes, delete Dr. No. No!"),
        ("Keep", "Yes, keep them."),
        ("Do Not", "Yes, do not delete that bot."),
        ("Never mind", "Okay, never mind, thanks. Please."),
        ("Don't", "Okay, don’t do it, please."),
        ("Stop", "Go ahead and stop."),
        ("Leave", "Yes, leave them."),
    ] {
        assert_eq!(deletion(&[name]).answer(text), Answer::Other, "{name}: {text}");
    }
    // They may have changed their mind half way, so the bot asks for a plain yes.
    for (name, text) in [
        ("Stop", "Yes, delete. Stop!"),
        ("Stop", "Yes, delete, stop."),
        ("wait", "Yes, delete wait."),
        ("Never mind", "Yes, delete never mind."),
        ("Dr. No", "Yes, delete dr no"),
    ] {
        assert_eq!(deletion(&[name]).answer(text), Answer::Unclear, "{name}: {text}");
    }
    for name in ["Dr. No", "Keep", "Not", "Never mind", "Don't", "Don’t", "Wait", "Stop", "Cancel", "But"] {
        assert_eq!(deletion(&[name]).answer(&format!("Yes, delete {name}.")), Answer::Yes, "{name}");
        assert_eq!(deletion(&[name, "Max"]).answer(&format!("Yes, delete {name} and Max!")), Answer::Yes, "{name}");
        assert_eq!(deletion(&[name]).answer("Yes."), Answer::Yes, "{name}");
    }
}

#[test]
fn a_question_in_any_script_is_not_a_yes() {
    for text in ["Yes？", "Yes؟", "Yes\u{37e}", "¿Yes", "Yes⁇", "Yes⁉️", "Yes❓", "Yes?\u{fe0f}"] {
        assert_eq!(deletion(&["Max"]).answer(text), Answer::Other, "{text}");
    }
}

#[test]
fn the_question_names_every_bot_and_ends_with_it() {
    assert_eq!(deletion(&["Max", "Chef", "Zed"]).question()[1], "Should I delete Max, Chef, and Zed?");
}

#[test]
fn work_a_bot_starts_goes_with_its_project() {
    let group = |id: &str, name: &str| Some(Group { id: id.into(), name: name.into(), icon: None });
    let (bots, potato, app, side) = (group("b", "Bots"), group("p", "Potato"), group("a", "GucciBot"), group("s", "Side"));
    let made = |id: &str, group: &Option<Group>, by: &str, at: &str| StartedThread {
        thread_id: id.into(),
        project_id: "x".into(),
        created_by: Some(by.into()),
        created_at: at.into(),
        group: group.clone(),
    };
    let thread = |id: &str, group: &Option<Group>| made(id, group, "agent", "2026-12-17T15:14:36.254Z");
    let all = [
        thread("1", &bots),
        thread("2", &potato),
        thread("3", &app),
        thread("4", &None),
        thread("5", &side),
        thread("6", &app),
        made("7", &bots, "user", "2026-12-17T15:14:36.254Z"),
        made("8", &bots, "agent", "2026-12-17T14:00:00.000Z"),
    ];
    let strays = shelf::strays(&all, "b", &["Potato"], time("2026-12-17T15:00:00Z"));
    assert_eq!(strays.iter().map(|thread| thread.thread_id.as_str()).collect::<Vec<_>>(), ["1", "2"]);
    assert_eq!(shelf::home(&all, "b", &["Potato"]), app.as_ref());
    assert_eq!(shelf::home(&[thread("1", &bots), thread("4", &None)], "b", &[]), None);
}

#[test]
fn only_ready_providers_are_offered() {
    let folder = tempfile::tempdir().unwrap();
    let provider = |id: &str, enabled: bool| {
        json!({"instanceId": id, "displayName": "X", "enabled": enabled, "installed": true, "status": "ready", "models": [
            {"slug": "m", "capabilities": {"optionDescriptors": [
                {"id": "thinking", "type": "boolean"}, {"id": "effort", "options": [{"id": "low"}]},
            ]}},
        ]})
        .to_string()
    };
    fs::write(folder.path().join("on.json"), provider("on", true)).unwrap();
    fs::write(folder.path().join("off.json"), provider("off", false)).unwrap();
    fs::write(folder.path().join("other.json"), "{}").unwrap();
    let models = BrainModel::available(folder.path());
    assert_eq!(models.iter().map(BrainModel::id).collect::<Vec<_>>(), ["on/m"]);
    assert_eq!(models[0].arguments(), ["--provider", "on", "--model", "m", "--option", "effort=low"]);
}

#[test]
fn a_current_model_is_preferred() {
    let model = |provider: &str, slug: &str, is_legacy| BrainModel {
        provider: provider.into(),
        provider_name: provider.into(),
        slug: slug.into(),
        name: slug.into(),
        is_legacy,
        fast_option: None,
    };
    let all = [model("a", "old", true), model("a", "new", false), model("claudeAgent", "claude-sonnet-5-5", false)];
    let pick = |models: &[BrainModel], saved| BrainModel::preferred(models, saved).map(BrainModel::id);
    assert_eq!(pick(&all, Some("a/old")).as_deref(), Some("a/old"));
    assert_eq!(pick(&all, Some("gone")).as_deref(), Some("claudeAgent/claude-sonnet-5-5"));
    assert_eq!(pick(&all[..2], None).as_deref(), Some("a/new"));
    assert_eq!(pick(&all[..1], None).as_deref(), Some("a/old"));
    assert_eq!(pick(&[], None), None);
}

#[test]
fn the_newest_sonnet_is_preferred() {
    let claude = |slug: &str, is_legacy| BrainModel {
        provider: "claudeAgent".into(),
        provider_name: "Claude".into(),
        slug: slug.into(),
        name: slug.into(),
        is_legacy,
        fast_option: None,
    };
    let old = claude("claude-sonnet-5-5", true);
    let updated = [claude("claude-opus-5-6", false), claude("claude-sonnet-5-6", false), old.clone()];
    let outdated = [claude("claude-fable-5-2", false), old];
    let pick = |models: &[BrainModel], saved| BrainModel::preferred(models, saved).unwrap().slug.clone();
    assert_eq!(pick(&updated, None), "claude-sonnet-5-6");
    assert_eq!(pick(&updated, Some("claudeAgent/claude-sonnet-5-5")), "claude-sonnet-5-5", "a choice is kept");
    assert_eq!(pick(&outdated, None), "claude-sonnet-5-5");
}

#[test]
fn overview_says_what_is_running_where() {
    let thread = |title: &str, status: &str, waiting: bool| -> overview::Thread {
        decoded(json!({
            "threadId": format!("t-{title}"), "projectId": "p", "title": title, "status": status, "waitingForInput": waiting,
            "pendingBackgroundTasks": [], "updatedAt": "2026-12-17T01:00:00.000Z",
        }))
    };
    let project = |id: &str, title: &str, root: Option<&str>| overview::Project {
        id: id.into(),
        title: title.into(),
        workspace_root: root.map(String::from),
    };
    let now = time("2026-12-17T01:05:00Z");
    let machines = [(None, "This Mac"), (Some("e1"), "PC"), (Some("e2"), "VM")]
        .map(|(id, name)| Machine { id: id.map(String::from), name: name.into() });
    let own = "/Users/me/Library/Application Support/GucciBot/bots/1";
    let states = HashMap::from([
        (
            "This Mac".to_string(),
            overview::State {
                threads: vec![thread("Old", "completed", false)],
                projects: vec![project("p", "App", None), project("b", "Max", Some(own))],
                checked: now,
            },
        ),
        (
            "PC".to_string(),
            overview::State {
                threads: vec![thread("Login", "running", false), thread("Tests", "completed", true)],
                projects: vec![],
                checked: now - SignedDuration::from_secs(180),
            },
        ),
    ]);
    let report = overview::write(&machines, &states, now);
    let expected = [
        "This Mac:",
        "- nothing running",
        "- completed: \"Old\" in App, 5 min ago [t-Old]",
        "- projects: App [p]",
        "PC (environmentId e1), checked 3 min ago:",
        "- running: \"Login\", 5 min ago [t-Login]",
        "- needs the user's answer: \"Tests\", 5 min ago [t-Tests]",
        "VM: still being checked.",
    ];
    assert_eq!(report.text, expected.join("\n"));
    // Time passing alone isn't news.
    assert_eq!(overview::write(&machines, &states, now + SignedDuration::from_mins(10)).key, report.key);
}

#[test]
fn brain_folder_turns_off_what_the_user_has_installed() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let brain = home.join("brain");
    let file = brain.join(".claude/settings.json");
    let written = || serde_json::from_slice::<Value>(&fs::read(&file).unwrap()).unwrap();
    let settings = |plugins: Value, servers: Value| {
        json!({
            "disableClaudeAiConnectors": true, "env": {"ENABLE_CLAUDEAI_MCP_SERVERS": "false"},
            "enabledPlugins": plugins, "deniedMcpServers": servers,
        })
    };
    lean_workspace::prepare(&brain, home).unwrap();
    assert_eq!(written(), settings(json!({}), json!([])));

    fs::create_dir(home.join(".claude")).unwrap();
    fs::write(home.join(".claude/settings.json"), r#"{"enabledPlugins":{"a@b":true}}"#).unwrap();
    fs::write(home.join(".claude.json"), r#"{"mcpServers":{"slow":{"env":{"KEY":"hidden"}}}}"#).unwrap();
    lean_workspace::prepare(&brain, home).unwrap();
    assert_eq!(written(), settings(json!({"a@b": false}), json!([{"serverName": "slow"}])));

    let before = fs::metadata(&file).unwrap().modified().unwrap();
    lean_workspace::prepare(&brain, home).unwrap();
    assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), before);
    assert_eq!(fs::read_dir(brain.join(".claude")).unwrap().count(), 1);
}

fn look(status: &str, run: &str, requests: usize, background: usize) -> Snapshot {
    decoded(json!({
        "thread": {"status": status, "latestRunId": run, "title": "Bob", "pendingRequestCount": requests,
                   "pendingBackgroundTasks": vec![json!({}); background]},
        "messages": [{"role": "assistant", "runId": run, "text": format!("Done {run}")}],
    }))
}

#[test]
fn watcher_speaks_up_once_when_it_matters() {
    let now = Timestamp::now();
    let start = Watch { owner: None, thread: chat("t1"), since: now, told: None, has_asked: false };
    let step = |watch: &Watch, snapshot: Snapshot| watcher::step(watch, Some(&snapshot), now);
    assert_eq!(watcher::step(&start, None, now), (Some(start.clone()), None));
    assert_eq!(step(&start, look("running", "r1", 0, 0)), (Some(start.clone()), None));

    let (asked, news) = step(&start, look("waiting", "r1", 1, 0));
    let (asked, news) = (asked.unwrap(), news.unwrap());
    assert_eq!((news.needs_answer, news.name.as_str()), (true, "Bob"));
    assert_eq!(step(&asked, look("waiting", "r1", 1, 0)).1, None);

    let (next, news) = step(&asked, look("completed", "r1", 0, 0));
    let news = news.unwrap();
    assert_eq!((next, news.text.as_str(), news.needs_answer), (None, "Done r1", false));

    // It left something running, so there is more to come.
    let (pausing, news) = step(&start, look("completed", "r1", 0, 1));
    let pausing = pausing.unwrap();
    assert!(news.is_some());
    assert_eq!(step(&pausing, look("completed", "r1", 0, 1)).1, None);
    let (next, news) = step(&pausing, look("completed", "r2", 0, 0));
    assert_eq!((next, news.unwrap().text.as_str()), (None, "Done r2"));
    let later = now + SignedDuration::from_hours(25);
    assert_eq!(watcher::step(&start, Some(&look("running", "r1", 0, 0)), later).0, None);
}

/// What a watcher under test saved and told, oldest first.
#[derive(Clone, Default)]
struct Heard {
    saved: Arc<Mutex<Vec<Vec<String>>>>,
    told: Arc<Mutex<Vec<News>>>,
}

impl Heard {
    fn watcher(&self, saved: Option<&[u8]>, look: watcher::Look) -> Watcher {
        let (saves, told) = (self.saved.clone(), self.told.clone());
        let save = move |data: Vec<u8>| {
            let watches: Vec<Watch> = serde_json::from_slice(&data).unwrap();
            saves.lock().unwrap().push(watches.into_iter().map(|watch| watch.thread.id).collect());
        };
        let tell = move |news| {
            told.lock().unwrap().push(news);
            Box::pin(async {}) as _
        };
        Watcher::new(saved, look, Arc::new(save), Arc::new(tell))
    }

    fn told(&self) -> Vec<String> {
        self.told.lock().unwrap().iter().map(|news| news.thread.id.clone()).collect()
    }

    /// The last save, once `count` threads were told about.
    async fn after(&self, count: usize) -> Vec<String> {
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.told().len() < count && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(self.told().len(), count);
        self.saved.lock().unwrap().last().cloned().unwrap_or_default()
    }
}

#[tokio::test]
async fn watcher_tells_once_and_saves() {
    let old = Watch { owner: None, thread: chat("old"), since: Timestamp::now(), told: None, has_asked: false };
    let heard = Heard::default();
    let look: watcher::Look = Arc::new(|thread| {
        Box::pin(async move {
            match thread.id.as_str() {
                "lost" => Err(Error::new("T3 Code is closed.")),
                _ => Ok(look("completed", "r1", 0, 0)),
            }
        })
    });
    let watcher = heard.watcher(Some(&serde_json::to_vec(&[old]).unwrap()), look);
    watcher.add(chat("new"));
    watcher.add(chat("new"));
    watcher.add(chat("lost"));
    assert_eq!(heard.told(), [""; 0]);
    assert_eq!(heard.after(2).await, ["lost"]);
    assert_eq!(heard.told(), ["old", "new"]);
    // The next look finds nothing more to say.
    tokio::time::sleep(Duration::from_millis(3500)).await;
    assert_eq!(heard.told(), ["old", "new"]);
    assert_eq!(heard.saved.lock().unwrap().len(), 5);
}

#[tokio::test]
async fn a_watch_replaced_while_being_looked_at_is_looked_at_again() {
    let heard = Heard::default();
    let (looking, mut started) = tokio::sync::mpsc::unbounded_channel();
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    let opened = gate.clone();
    let watcher = heard.watcher(
        None,
        Arc::new(move |_| {
            looking.send(()).unwrap();
            let gate = opened.clone();
            Box::pin(async move {
                gate.acquire().await.unwrap().forget();
                Ok(look("completed", "r1", 0, 0))
            })
        }),
    );
    watcher.add(chat("t1"));
    started.recv().await;
    watcher.add(chat("t1"));
    gate.add_permits(1);
    // The old look came too late to count, so it takes a second one.
    started.recv().await;
    assert_eq!(heard.told(), [""; 0]);
    gate.add_permits(1);
    assert_eq!(heard.after(1).await, [""; 0]);

    // It stopped with nothing left to watch, and starts again.
    gate.add_permits(1);
    watcher.add(chat("t2"));
    assert_eq!(heard.after(2).await, [""; 0]);
    assert_eq!(heard.told(), ["t1", "t2"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_machine_that_never_answers_does_not_hold_up_the_overview() {
    // Dropping this lets the stuck machine go, so the test can end.
    let (_stuck, gate) = mpsc::channel::<()>();
    let gate = Mutex::new(gate);
    let server = TestServer::scripted(move |call: &Request| {
        let args = call.args();
        if args["environmentId"] == "e1" {
            tokio::task::block_in_place(|| gate.lock().unwrap().recv().ok());
        }
        let thread = |id: &str, title: &str, status: &str| {
            json!({"threadId": id, "projectId": "p", "title": title, "status": status, "updatedAt": "never"})
        };
        match call.tool().as_str() {
            "t3_environment_links" => answer(json!({"links": [
                {"environmentId": "e1", "label": "Stuck", "status": "reachable"},
                {"environmentId": "e2", "label": "Away", "status": "offline"},
            ]})),
            "t3_thread_list" if args["statuses"].is_array() => answer(json!({"threads": [thread("t1", "Login", "running")]})),
            "t3_thread_list" => {
                answer(json!({"threads": [thread("t1", "Login", "running"), thread("t2", "Old", "completed")]}))
            }
            "t3_project_list" => answer(json!({"projects": [{"id": "p", "title": "App"}]})),
            _ => None,
        }
    })
    .await;
    let overview = Overview::new(server.connection());
    assert_eq!(overview.report(Duration::from_millis(400)).await, None);
    overview.refresh();
    overview.refresh();

    let mine = format!("This {}", place::COMPUTER);
    let expected = format!(
        "{mine}:\n- running: \"Login\" in App [t1]\n- completed: \"Old\" in App [t2]\n- projects: App [p]\nStuck: still being checked."
    );
    let began = Instant::now();
    let report = overview.report(Duration::from_millis(400)).await.unwrap();
    let took = began.elapsed();
    assert_eq!(report.text, expected);
    assert!(took >= Duration::from_millis(400) && took < Duration::from_millis(900), "{took:?}");

    let contact = |id: &str, name: &str| Contact { thread: chat(id), name: name.into(), machine: mine.clone() };
    assert_eq!(overview.contacts(), [contact("t1", "Login"), contact("t2", "Old")]);

    // Checking again leaves the stuck machine's first check to finish.
    overview.refresh();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let count = |machine: Value| {
        let all = calls(&server);
        all.iter().filter(|(tool, args)| tool != "t3_environment_links" && args["environmentId"] == machine).count()
    };
    assert_eq!((count(Value::Null), count("e1".into())), (6, 3));
    assert_eq!(server.calls("t3_environment_links").len(), 2);
}

#[tokio::test]
async fn a_chat_is_placed_in_plain_sight() {
    let server = TestServer::scripted(|call| match (call.tool().as_str(), call.args()["threadId"].as_str()) {
        ("t3_thread_read", Some("hidden")) => {
            answer(json!({"thread": {"title": "Max", "archived": true, "snoozed": true, "group": {"id": "other"}}}))
        }
        ("t3_thread_read", Some("home")) => answer(json!({"thread": {"title": "Max", "group": {"id": "g"}}})),
        _ => None,
    })
    .await;
    let shelf = Shelf::new(server.connection(), "g", "Bots");
    shelf.place("hidden").await.unwrap();
    shelf.place("home").await.unwrap();
    shelf.rename("home", "Max").await.unwrap();
    shelf.rename("home", "Zed").await.unwrap();
    let icon = json!({"kind": "lucide", "name": "bot", "color": "violet"});
    let read = |thread: &str| called("t3_thread_read", json!({"threadId": thread, "limit": 1}));
    assert_eq!(
        calls(&server),
        [
            read("hidden"),
            called("t3_thread_organize", json!({"threadId": "hidden", "action": "unarchive"})),
            called("t3_thread_organize", json!({"threadId": "hidden", "action": "unsnooze"})),
            called("t3_thread_group", json!({"action": "ungroup", "threadId": "hidden"})),
            called(
                "t3_thread_group",
                json!({"action": "group", "threadId": "hidden", "group": {"id": "g", "name": "Bots", "icon": icon}}),
            ),
            read("home"),
            read("home"),
            read("home"),
            called("t3_thread_update", json!({"action": "rename", "threadId": "home", "title": "Zed"})),
        ]
    );
}

#[tokio::test]
async fn a_title_is_changed_from_what_it_is_right_now_on_any_machine() {
    let server = TestServer::scripted(|call| {
        (call.tool() == "t3_thread_read").then(|| answer(json!({"thread": {"title": "Fix the login page"}}))).flatten()
    })
    .await;
    let shelf = Shelf::new(server.connection(), "", "Bots");
    let far = ThreadRef { id: "1".into(), environment: Some("pc".into()) };
    shelf.retitle(&far, |title| format!("[Max] {title}")).await.unwrap();
    shelf.retitle(&chat("2"), str::to_string).await.unwrap();
    let rename = json!({"action": "rename", "threadId": "1", "title": "[Max] Fix the login page", "environmentId": "pc"});
    assert_eq!(
        calls(&server),
        [
            called("t3_thread_read", json!({"threadId": "1", "limit": 1, "environmentId": "pc"})),
            called("t3_thread_update", rename),
            called("t3_thread_read", json!({"threadId": "2", "limit": 1})),
        ]
    );
}

#[tokio::test]
async fn a_bot_gets_a_project_with_its_name_and_face() {
    let folder = Path::new("bots").join("max");
    let root = folder.to_str().unwrap().to_string();
    let icon = folder.join("a.png").to_str().unwrap().to_string();
    let known = root.clone();
    let server = TestServer::scripted(move |call| match (call.tool().as_str(), &call.args()["cursor"]) {
        ("t3_project_list", from) if from == 0 => {
            answer(json!({"projects": [{"id": "x", "workspaceRoot": "elsewhere"}], "nextCursor": 100}))
        }
        ("t3_project_list", _) => answer(json!({"projects": [{"id": "p", "workspaceRoot": known, "title": "Max"}]})),
        ("t3_project_create", _) => answer(json!({"id": "new"})),
        ("t3_thread_read", _) => answer(json!({"thread": {"projectId": "p", "group": {"id": "g"}}})),
        _ => None,
    })
    .await;
    let shelf = Shelf::new(server.connection(), "g", "Bots");
    let new = folder.with_file_name("zed");
    shelf.label(&folder, "Max", "a.png").await.unwrap();
    shelf.label(&new, "Zed", "a.png").await.unwrap();
    shelf.put_away(&folder).await.unwrap();
    let shown = shelf.look("chat").await.unwrap().unwrap();
    assert_eq!((shown.folder, shown.name.as_deref(), shown.icon, shown.is_grouped), (root, Some("Max"), None, true));
    let page = |from: i64| called("t3_project_list", json!({"limit": 100, "cursor": from}));
    let update = |arguments| called("t3_project_update", arguments);
    assert_eq!(
        calls(&server),
        [
            page(0),
            page(100),
            update(json!({"projectId": "p", "title": "Max", "faviconPath": icon})),
            page(0),
            page(100),
            called("t3_project_create", json!({"title": "Zed", "workspaceRoot": new})),
            update(json!({"projectId": "new", "title": "Zed", "faviconPath": new.join("a.png")})),
            page(0),
            page(100),
            update(json!({"projectId": "p", "archived": true})),
            called("t3_thread_read", json!({"threadId": "chat", "limit": 1})),
            page(0),
            page(100),
        ]
    );
}

#[tokio::test]
async fn work_is_filed_with_its_project() {
    let server = TestServer::scripted(|call| {
        let thread = |id: &str, project: &str, group: Value| {
            json!({"threadId": id, "projectId": project, "createdBy": "agent", "createdAt": "2026-12-17T15:14:36.254Z", "group": group})
        };
        let bots = json!({"id": "g", "name": "Bots"});
        match (call.tool().as_str(), call.args()["projectId"].as_str()) {
            ("t3_thread_list", None) => answer(json!({"threads": [
                thread("1", "app", bots.clone()), thread("2", "own", bots.clone()), thread("3", "app", Value::Null),
                thread("4", "site", json!({"id": "m", "name": "Max"})),
            ]})),
            ("t3_thread_list", Some("app")) => answer(json!({"threads": [
                thread("1", "app", bots), thread("5", "app", json!({"id": "a", "name": "App", "icon": {"kind": "emoji", "emoji": "x"}})),
            ]})),
            ("t3_thread_list", _) => answer(json!({"threads": []})),
            ("t3_project_list", _) => answer(json!({"projects": [
                {"id": "app", "workspaceRoot": "/Users/me/app"}, {"id": "site", "workspaceRoot": "/Users/me/site"},
                {"id": "own", "workspaceRoot": "C:\\Users\\me\\AppData\\Roaming\\GucciBot\\bots\\1"},
            ]})),
            _ => None,
        }
    })
    .await;
    let shelf = Shelf::new(server.connection(), "g", "Bots");
    let recent = called("t3_thread_list", json!({"allProjects": true, "limit": 30}));
    shelf.file_work(time("2026-12-17T16:00:00Z"), &["Max"]).await.unwrap();
    assert_eq!(calls(&server), std::slice::from_ref(&recent));

    shelf.file_work(time("2026-12-17T15:00:00Z"), &["Max"]).await.unwrap();
    let projects = called("t3_project_list", json!({"limit": 100, "cursor": 0}));
    let others = |project: &str| called("t3_thread_list", json!({"projectId": project, "limit": 100}));
    let ungroup = |thread: &str| called("t3_thread_group", json!({"action": "ungroup", "threadId": thread}));
    let home = json!({"id": "a", "name": "App", "icon": {"kind": "emoji", "emoji": "x"}});
    assert_eq!(
        calls(&server)[1..],
        [
            recent,
            projects.clone(),
            others("app"),
            ungroup("1"),
            called("t3_thread_group", json!({"action": "group", "threadId": "1", "group": home})),
            projects.clone(),
            projects,
            others("site"),
            ungroup("4"),
        ]
    );
}
