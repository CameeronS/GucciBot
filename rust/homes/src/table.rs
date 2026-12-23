//! Everything the pages can ask for, and what becomes of it when the bots live on another computer. Both sides read this
//! list: a device sends nothing that isn't on it, and a home does nothing that isn't. A test compares it with the app, so
//! a new command has to be put here before it works.

use serde_json::Value;

use Asking::{Changes, Reads};
use Gap::{Latest, Now, Wait};
use Way::*;

/// Where a command goes on a joined device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// Something the user did, by its `do`. The home does it at the device's seat.
    Act(Gap),
    /// Has an answer from the bots.
    Ask(Asking),
    /// The app has the user choose a file, or has one already, and gives the bytes with [`Homes::give`](crate::Homes::give).
    File,
    /// A picture the page shows, from [`Homes::bytes`](crate::Homes::bytes).
    Bytes,
    /// About a computer that devices join. [`Host::command`](crate::Host::command) does it, also for a joined device.
    Host,
    /// About the homes this device knows. [`Homes::command`](crate::Homes::command) does it.
    Homes,
    /// Something the user did to talk, an act by its `do`. This device's [`Sound`](crate::Sound) does it at once and then
    /// tells the home, by way of [`Homes::command`](crate::Homes::command) like any other act.
    Voice,
    /// The app does it by itself: it's about this device's windows, keys or clipboard, or how it sounds.
    Device,
    /// Not from a joined device, for the reason that the user reads.
    AtHome(&'static str),
}

/// What happens to an act while the home is out of reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gap {
    /// It waits a few seconds for the home to come back, and fails after that.
    Wait,
    /// It fails at once, as it's only about this moment.
    Now,
    /// Only the last one counts, and each new connection begins with it. It never fails.
    Latest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asking {
    /// Asking twice does no harm, so a device asks again after a lost connection.
    Reads,
    /// It's never done twice.
    Changes,
}

const COMES_BACK: &str =
    "The sign-in page can only come back to the computer your bots live on. Open GucciBot there to connect this.";
const FOLDER_THERE: &str = "The folder is on the computer your bots live on. Type where it is there.";

/// By name. The acts are those of `Act` in rust/home, and the rest are the commands of rust/app.
#[rustfmt::skip]
pub const TABLE: &[(&str, Way)] = &[
    // MARK: What the user does with the bots

    ("addBotFolder", Act(Wait)),
    ("addEvent", Act(Wait)),
    ("addRule", Act(Wait)),
    ("answerProposal", Act(Wait)),
    ("autoChats", Act(Wait)),
    ("cancelConnect", Act(Wait)),
    ("cancelMail", Act(Wait)),
    ("cancelSignIn", Act(Wait)),
    ("changeJob", Act(Wait)),
    ("checkAgents", Act(Wait)),
    ("chooseAlerts", Act(Wait)),
    ("chooseAppearance", Act(Wait)),
    ("chooseBotComputer", Act(Wait)),
    ("chooseBotSpeed", Act(Wait)),
    ("chooseComputer", Act(Wait)),
    // Except for one that needs signing in again: see `way`.
    ("chooseMailAccess", Act(Wait)),
    ("chooseModel", Act(Wait)),
    ("chooseNotionPage", Act(Wait)),
    ("choosePause", Act(Wait)),
    ("chooseReasoning", Act(Wait)),
    ("chooseSpeed", Act(Wait)),
    ("chooseVoice", Act(Wait)),
    ("copyRules", Act(Wait)),
    ("decide", Act(Wait)),
    ("decideNotion", Act(Wait)),
    ("delete", Act(Wait)),
    ("deleteHistory", Act(Wait)),
    ("disconnectMail", Act(Wait)),
    ("disconnectT3", Act(Wait)),
    ("dismissDraftProblem", Act(Wait)),
    ("dismissMail", Act(Wait)),
    ("dismissNewMail", Act(Wait)),
    ("dismissProblem", Act(Wait)),
    ("editQueued", Act(Wait)),
    ("editRule", Act(Wait)),
    // The home answers with something to copy, and the device puts it on its own clipboard.
    ("exportBundle", Act(Wait)),
    ("giveCode", Act(Wait)),
    ("letBotUseMail", Act(Wait)),
    ("loadEarlier", Act(Wait)),
    ("look", Act(Latest)),
    ("make", Act(Wait)),
    ("makeGroup", Act(Wait)),
    ("newChat", Act(Wait)),
    ("place", Act(Wait)),
    // The home has the device say something, with the device's own voice.
    ("previewVoice", Act(Now)),
    ("putThrough", Act(Wait)),
    ("removeBotFolder", Act(Wait)),
    ("removeGroup", Act(Wait)),
    ("removeImage", Act(Wait)),
    ("removeNote", Act(Wait)),
    ("removeQueued", Act(Wait)),
    ("removeRound", Act(Wait)),
    ("removeRule", Act(Wait)),
    ("rename", Act(Wait)),
    ("renameGroup", Act(Wait)),
    ("replyToProvider", Act(Wait)),
    ("resumeQueue", Act(Wait)),
    ("runRound", Act(Wait)),
    ("runWith", Act(Wait)),
    ("saveRound", Act(Wait)),
    ("sendMail", Act(Wait)),
    ("setRuleKind", Act(Wait)),
    ("setTag", Act(Wait)),
    ("setTeam", Act(Wait)),
    ("signIn", Act(Wait)),
    ("speakUp", Act(Wait)),
    ("startWith", Act(Wait)),
    ("steer", Act(Wait)),
    // Later it could stop another reply.
    ("stop", Act(Now)),
    ("submit", Act(Wait)),
    ("switchRound", Act(Wait)),
    ("switchRule", Act(Wait)),
    ("switchTo", Act(Wait)),
    ("talkTo", Act(Wait)),
    ("teamUp", Act(Wait)),
    ("tryAgain", Act(Wait)),
    ("type", Act(Wait)),
    ("unwatchMail", Act(Wait)),
    ("useOriginalIcon", Act(Wait)),
    ("watchMail", Act(Wait)),

    ("connect", AtHome(COMES_BACK)),
    ("connectOutlook", AtHome(COMES_BACK)),
    ("reconnectMail", AtHome(COMES_BACK)),

    // The home never opens a microphone. Only these do, on the device they were done on.
    ("cancelDictation", Voice),
    ("cancelRecording", Voice),
    ("finishDictation", Voice),
    ("hangUp", Voice),
    ("sendRecording", Voice),
    ("startCall", Voice),
    ("startDictation", Voice),
    ("talk", Voice),
    ("toggleMute", Voice),

    // The hotkey, whether the microphone stands by, and how the app looks.
    ("chooseAppIcon", Device),
    ("chooseShortcut", Device),
    ("chooseTheme", Device),
    ("keepReady", Device),
    ("launchAtLogin", Device),
    ("pauseHotkey", Device),
    ("showInTray", Device),

    // MARK: What has an answer from the bots

    ("answer_question", Ask(Changes)),
    ("answer_secret", Ask(Changes)),
    ("bot_notes", Ask(Reads)),
    ("forget_secret", Ask(Changes)),
    ("grant_destination", Ask(Changes)),
    ("import_bundle", Ask(Changes)),
    ("notion_cancel", Ask(Changes)),
    // Except for signing in to all of Notion: see `way`.
    ("notion_connect", Ask(Changes)),
    ("notion_connections", Ask(Reads)),
    ("revoke_destination", Ask(Changes)),
    ("round_skills", Ask(Reads)),
    ("save_secret", Ask(Changes)),
    ("set_skill", Ask(Changes)),
    ("set_vault_link", Ask(Changes)),
    ("skill_connections", Ask(Reads)),
    ("usage", Ask(Reads)),
    ("vault_grants", Ask(Reads)),
    ("vault_links", Ask(Reads)),
    ("vault_names", Ask(Reads)),

    // MARK: Files and pictures

    ("import_skill", File),
    ("paste_image", File),
    ("pick_icon", File),
    ("icon", Bytes),
    ("image", Bytes),
    ("pick_bot_folder", AtHome(FOLDER_THERE)),
    ("pick_gmail_client", AtHome(COMES_BACK)),
    // The app reads the files itself, and gives each picture as `paste_image` and a bundle as `import_bundle`.
    ("attach_dropped", Device),
    ("pick_images", Device),
    ("read_dropped", Device),

    // MARK: Homes and devices

    ("act", Homes),
    ("ask_home", Homes),
    ("cancel_ask", Homes),
    ("cancel_sign_in", Homes),
    ("delete_account", Homes),
    ("drop_home", Homes),
    ("end_move", Homes),
    ("end_sign_in", Homes),
    ("enter_code", Homes),
    ("forget_home", Homes),
    ("homes", Homes),
    ("join_home", Homes),
    ("look_at_move", Homes),
    ("move_bots", Homes),
    ("rename_here", Homes),
    ("send_code", Homes),
    ("share_here", Homes),
    ("sign_out", Homes),
    ("use_home", Homes),
    ("view", Homes),
    ("add_home", Host),
    ("block_ask", Host),
    ("cancel_invite", Host),
    ("invite_device", Host),
    // What the home does so that the bots move there or away, one of `moving::Step`. All of it is about the bots that a
    // device can use anyway, and none of it opens a file by a name from the device.
    ("move_step", Host),
    ("remove_device", Host),
    ("turn_down", Host),

    // MARK: This device

    ("check_update", Device),
    ("close_bar", Device),
    ("copy", Device),
    // The device makes the voice.
    ("elevenlabs_settings", Device),
    ("forget_elevenlabs", Device),
    ("install_update", Device),
    ("open_bar_menu", Device),
    ("open_link", Device),
    ("open_microphone_settings", Device),
    ("open_window", Device),
    ("report", Device),
    ("set_elevenlabs", Device),
    ("show_logs", Device),
    ("show_microphone_modes", Device),
    ("show_sidebar", Device),
    ("update_state", Device),
];

/// Where this command goes on a joined device, or an act by its `do`. Nothing when it isn't on the list.
pub fn way(name: &str, with: &Value) -> Option<Way> {
    // Reading mail needs no new sign-in, and writing it does.
    let signs_in =
        (name == "notion_connect" && with["mode"] == "whole") || (name == "chooseMailAccess" && with["access"] == "write");
    if signs_in {
        return Some(AtHome(COMES_BACK));
    }
    TABLE.iter().find(|(known, _)| *known == name).map(|(_, way)| *way)
}

#[cfg(test)]
mod tests {
    use std::{collections::HashSet, fs, path::Path};

    use super::*;

    fn read(path: &str) -> String {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(path);
        fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
    }

    fn between<'a>(text: &'a str, start: &str, end: &str) -> &'a str {
        let (_, rest) = text.split_once(start).unwrap_or_else(|| panic!("no {start}"));
        rest.split_once(end).unwrap_or_else(|| panic!("no {end} after {start}")).0
    }

    /// The names of the acts the page sends, from the source of rust/home.
    fn acts() -> Vec<String> {
        let source = read("home/src/view.rs");
        let body = between(&source, "pub enum Act {", "\n}");
        let mut acts = vec![];
        let mut is_skipped = false;
        for line in body.lines() {
            let Some(line) = line.strip_prefix("    ").filter(|line| !line.starts_with(' ')) else { continue };
            is_skipped |= line.contains("serde(skip)");
            let name: String = line.chars().take_while(|letter| letter.is_ascii_alphanumeric()).collect();
            let is_act = name.starts_with(|letter: char| letter.is_ascii_uppercase());
            if is_act && !std::mem::take(&mut is_skipped) {
                acts.push(name[..1].to_lowercase() + &name[1..]);
            }
        }
        acts
    }

    fn commands() -> Vec<String> {
        let source = read("app/src/main.rs");
        let words = between(&source, "generate_handler![", "])").split([',', ' ', '\r', '\n']);
        let paths = words.filter(|word| word.starts_with(|letter: char| letter.is_ascii_lowercase()));
        paths.filter_map(|path| path.rsplit("::").next()).map(String::from).collect()
    }

    /// What the pages call, from `ask("…")` and `invoke("…")`.
    fn called() -> Vec<String> {
        let source = read("app/ui/app.js");
        let calls = ["ask(\"", "invoke(\""].into_iter().flat_map(|call| source.split(call).skip(1));
        calls.map(|rest| rest.split('"').next().unwrap().to_string()).collect()
    }

    #[test]
    fn has_every_act_and_nothing_else() {
        let acts = acts();
        assert!(acts.len() > 80, "found only {acts:?}");
        let known: HashSet<&str> = TABLE.iter().map(|(name, _)| *name).collect();
        let missing: Vec<_> = acts.iter().filter(|act| !known.contains(act.as_str())).collect();
        assert!(missing.is_empty(), "add these acts to TABLE in rust/homes/src/table.rs: {missing:?}");
        let gone = TABLE.iter().filter(|(name, way)| matches!(way, Act(_)) && !acts.iter().any(|act| act == name));
        let gone: Vec<_> = gone.collect();
        assert!(gone.is_empty(), "these aren't acts any more: {gone:?}");
    }

    /// The app does what's about its windows itself, and has the rest go to the bots by this table.
    #[test]
    fn the_app_has_the_commands_that_are_its_own() {
        let commands = commands();
        let is_own = |way: &Way| matches!(way, Device | File | AtHome(_));
        for name in &commands {
            assert!(TABLE.iter().any(|(known, way)| known == name && is_own(way)), "{name} goes to the bots by itself");
        }
        let called = called();
        for (name, way) in TABLE.iter().filter(|(name, _)| called.iter().any(|call| call == name)) {
            assert!(!is_own(way) || commands.iter().any(|command| command == name), "the app has no {name}");
        }
    }

    #[test]
    fn has_every_command() {
        let (commands, called) = (commands(), called());
        assert!(commands.len() > 20 && called.len() > 60, "found only {commands:?} and {called:?}");
        let known: HashSet<&str> = TABLE.iter().map(|(name, _)| *name).collect();
        let missing: HashSet<_> = commands.iter().chain(&called).filter(|name| !known.contains(name.as_str())).collect();
        assert!(missing.is_empty(), "add these commands to TABLE in rust/homes/src/table.rs: {missing:?}");
    }

    #[test]
    fn each_name_is_there_once() {
        let names: HashSet<_> = TABLE.iter().map(|(name, _)| name).collect();
        assert_eq!(names.len(), TABLE.len());
    }

    #[test]
    fn signing_in_to_all_of_notion_stays_at_the_home() {
        assert_eq!(way("notion_connect", &serde_json::json!({"mode": "selected"})), Some(Ask(Changes)));
        assert_eq!(way("notion_connect", &serde_json::json!({"mode": "whole"})), Some(AtHome(COMES_BACK)));
    }
}
