use std::{collections::BTreeMap, fs, io, path::Path};

use guccibot_core::{label::Label, replies::Replies, roster::Roster, speed::Speed, watcher::News};
use jiff::Timestamp;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use uuid::Uuid;

use super::{
    copies::{self, LivesOn},
    shortcut,
};
use crate::view::{Alerts, AppIcon, Asking, Attention, Pause, Theme};

/// What the app remembers between starts, all in one file. The sign-in has its own.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub bots: Option<Roster>,
    pub skills: Option<super::skills::Library>,
    pub pause: Option<Pause>,
    /// How fast bots talk that have no speed of their own.
    pub speed: Option<Speed>,
    pub speaks_up: Option<bool>,
    pub shows_in_tray: Option<bool>,
    pub theme: Option<Theme>,
    pub app_icon: Option<AppIcon>,
    /// Whether the microphone stays open between recordings.
    pub keeps_ready: Option<bool>,
    pub alerts: Option<Alerts>,
    /// What each bot has that the user hasn't seen yet, by bot.
    pub attention: Option<BTreeMap<String, Attention>>,
    /// The hold-to-talk keys, such as "Control+Alt+Space".
    pub shortcut: Option<String>,
    /// The threads the user is waiting for, the way `Watcher` saves them.
    pub watches: Option<Value>,
    /// What those threads did that their bots haven't been told yet.
    pub news: Option<Vec<News>>,
    /// The question a bot asked that the user hasn't answered yet.
    pub question: Option<Asking>,
    /// How much each bot has been writing, by bot.
    pub replies: Option<BTreeMap<String, Replies>>,
    /// The last threads bots started, and which bot each is labelled with in T3 Code.
    pub labels: Option<Vec<Label>>,
    /// The id of the group in T3 Code that the bots' chats are in, made once for this computer.
    pub group: Option<String>,
    /// See `copies`.
    pub lives_on: Option<LivesOn>,
    /// None only on a new install. Older settings that say nothing of it have T3 Code run the bots.
    #[cfg(feature = "direct")]
    pub direct: Option<super::direct::Saved>,
    /// What bots may do on this computer without asking.
    #[cfg(feature = "direct")]
    pub computer: Option<guccibot_core::permissions::Computer>,
    /// What new mail the user wants to hear about, what they heard of already, and which bots may not look.
    #[cfg(feature = "direct")]
    pub gmail: Option<super::mail::Saved>,
    #[cfg(feature = "direct")]
    pub outlook: Option<super::mail::Saved>,
    #[cfg(feature = "direct")]
    pub moves: Option<super::moving::Moves>,
    /// The seats of the other devices, by their id. The home's own is in the keys above, as it always was.
    pub seats: Option<BTreeMap<String, Seat>>,
    /// What this version knows nothing of. Another one saved it, and may be the next to run.
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// What a device's seat has across restarts.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Seat {
    /// The bot whose chat is open.
    pub bot: Option<String>,
    #[serde(flatten)]
    pub likes: Likes,
}

/// How the user wants GucciBot to be on one device.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Likes {
    pub pause: Pause,
    pub speaks_up: bool,
    pub shows_in_tray: bool,
    pub theme: Theme,
    pub app_icon: AppIcon,
    pub keeps_ready: bool,
    pub shortcut: String,
}

impl Default for Likes {
    fn default() -> Self {
        Self {
            pause: Pause::default(),
            speaks_up: true,
            shows_in_tray: true,
            theme: Theme::default(),
            app_icon: AppIcon::default(),
            keeps_ready: true,
            shortcut: shortcut::STANDARD.into(),
        }
    }
}

impl Settings {
    /// What the home's own device had, as the only one there was before there could be several.
    pub fn own_likes(&self) -> Likes {
        let usual = Likes::default();
        Likes {
            pause: self.pause.unwrap_or(usual.pause),
            speaks_up: self.speaks_up.unwrap_or(usual.speaks_up),
            shows_in_tray: self.shows_in_tray.unwrap_or(usual.shows_in_tray),
            theme: self.theme.unwrap_or(usual.theme),
            app_icon: self.app_icon.unwrap_or(usual.app_icon),
            keeps_ready: self.keeps_ready.unwrap_or(usual.keeps_ready),
            // Another version may know keys that this one doesn't.
            shortcut: self.shortcut.clone().filter(|keys| shortcut::labels(keys).is_some()).unwrap_or(usual.shortcut),
        }
    }

    /// What can't be read is left out. The file is then kept under another name, so the next save doesn't lose it.
    pub fn load(file: &Path) -> Self {
        let data = match fs::read(file) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Self::default(),
            data => data.unwrap_or_default(),
        };
        let saved: Option<Map<String, Value>> = serde_json::from_slice(&data).ok();
        let mut is_whole = saved.is_some();
        let mut saved = saved.unwrap_or_default();
        copies::carry_over(&mut saved);
        let mut settings = Self {
            bots: take(&mut saved, "bots", &mut is_whole),
            skills: take(&mut saved, "skills", &mut is_whole),
            pause: take(&mut saved, "pause", &mut is_whole),
            speed: take(&mut saved, "speed", &mut is_whole),
            speaks_up: take(&mut saved, "speaksUp", &mut is_whole),
            shows_in_tray: take(&mut saved, "showsInTray", &mut is_whole),
            theme: take(&mut saved, "theme", &mut is_whole),
            app_icon: take(&mut saved, "appIcon", &mut is_whole),
            keeps_ready: take(&mut saved, "keepsReady", &mut is_whole),
            alerts: take(&mut saved, "alerts", &mut is_whole),
            attention: take(&mut saved, "attention", &mut is_whole),
            shortcut: take(&mut saved, "shortcut", &mut is_whole),
            watches: take(&mut saved, "watches", &mut is_whole),
            news: take(&mut saved, "news", &mut is_whole),
            question: take(&mut saved, "question", &mut is_whole),
            replies: take(&mut saved, "replies", &mut is_whole),
            labels: take(&mut saved, "labels", &mut is_whole),
            group: take(&mut saved, "group", &mut is_whole),
            lives_on: take(&mut saved, "livesOn", &mut is_whole),
            #[cfg(feature = "direct")]
            direct: Some(take(&mut saved, "direct", &mut is_whole).unwrap_or_default()),
            #[cfg(feature = "direct")]
            computer: take(&mut saved, "computer", &mut is_whole),
            #[cfg(feature = "direct")]
            gmail: take(&mut saved, "gmail", &mut is_whole),
            #[cfg(feature = "direct")]
            outlook: take(&mut saved, "outlook", &mut is_whole),
            #[cfg(feature = "direct")]
            moves: take(&mut saved, "moves", &mut is_whole),
            seats: take(&mut saved, "seats", &mut is_whole),
            rest: Map::new(),
        };
        settings.rest = saved;
        if !is_whole {
            _ = fs::rename(file, file.with_extension(format!("broken-{}.json", Timestamp::now().as_millisecond())));
        }
        settings
    }

    pub fn save(&self, file: &Path) -> io::Result<()> {
        write_whole(file, &serde_json::to_vec_pretty(self)?)
    }

    /// The same, for what must still be so after the power went out.
    #[cfg(feature = "direct")]
    pub fn save_for_good(&self, file: &Path) -> io::Result<()> {
        guccibot_core::lasting::write(file, &serde_json::to_vec_pretty(self)?)
    }
}

fn take<T: DeserializeOwned>(saved: &mut Map<String, Value>, name: &str, is_whole: &mut bool) -> Option<T> {
    let value = saved.remove(name).filter(|value| !value.is_null())?;
    serde_json::from_value(value).inspect_err(|_| *is_whole = false).ok()
}

/// Moved into place at once, so nobody ever finds half a file.
pub fn write_whole(file: &Path, data: &[u8]) -> io::Result<()> {
    fs::create_dir_all(file.parent().unwrap_or(file))?;
    let new = file.with_extension(format!("{}.tmp", Uuid::new_v4()));
    fs::write(&new, data).and_then(|()| fs::rename(&new, file)).inspect_err(|_| _ = fs::remove_file(&new))
}

#[cfg(target_os = "macos")]
impl Settings {
    /// Starts from the Swift app's settings while this app has none of its own.
    pub fn take_over(file: &Path, swift: impl FnOnce() -> Option<Map<String, Value>>) {
        if file.exists() {
            return;
        }
        let Some(saved) = swift() else { return };
        if let Err(error) = Self::from_swift(&saved).save(file) {
            log::warn!("GucciBot couldn't take over the Swift app's settings: {error}");
        }
    }

    /// What doesn't fit is left to the defaults, as the Swift app would have done.
    fn from_swift(saved: &Map<String, Value>) -> Self {
        use guccibot_core::roster::Profile;

        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Hotkey {
            key_code: u32,
            modifiers: u32,
        }
        fn json<T: DeserializeOwned>(saved: &Map<String, Value>, key: &str) -> Option<T> {
            serde_json::from_value(saved.get(key)?.clone()).ok()
        }
        let text = |key: &str| Some(saved.get(key)?.as_str()?.to_string());
        let number = |key: &str| saved.get(key)?.as_f64();
        // Before there could be several bots, the only one was saved under keys of its own.
        let first = || {
            let name = text("name").unwrap_or(super::ORIGINAL_NAME.into());
            let voice = text("voice").unwrap_or(super::DEFAULT_VOICE.into());
            let (model, thread) = (text("model"), text("thread"));
            Roster::new(Profile { id: super::FIRST_ID.into(), model, thread, ..Profile::new(&name, &voice) })
        };
        let pauses = [(0.75, Pause::Short), (1., Pause::Normal), (2., Pause::Long)];
        let seconds = number("replyPause");
        Self {
            bots: Some(json(saved, "bots").unwrap_or_else(first)),
            skills: None,
            app_icon: None,
            pause: pauses.into_iter().find(|(known, _)| Some(*known) == seconds).map(|(_, pause)| pause),
            speed: None,
            speaks_up: number("speaksUp").map(|yes| yes != 0.),
            shows_in_tray: number("showInMenuBar").map(|yes| yes != 0.),
            theme: None,
            keeps_ready: None,
            alerts: None,
            attention: None,
            shortcut: json(saved, "hotkey").and_then(|keys: Hotkey| super::shortcut::from_carbon(keys.key_code, keys.modifiers)),
            watches: json(saved, "watches"),
            news: None,
            question: None,
            replies: None,
            labels: None,
            group: text("group"),
            lives_on: None,
            #[cfg(feature = "direct")]
            direct: None,
            #[cfg(feature = "direct")]
            computer: None,
            #[cfg(feature = "direct")]
            gmail: None,
            #[cfg(feature = "direct")]
            outlook: None,
            #[cfg(feature = "direct")]
            moves: None,
            seats: None,
            rest: Map::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "direct")]
    #[test]
    fn the_choice_for_this_computer_survives_a_restart() {
        use guccibot_core::permissions::Computer;
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.json");
        assert_eq!(Settings::load(&file).computer, None);
        Settings { computer: Some(Computer::AlwaysAllow), ..Settings::default() }.save(&file).unwrap();
        assert!(fs::read_to_string(&file).unwrap().contains(r#""computer": "alwaysAllow""#));
        assert_eq!(Settings::load(&file).computer, Some(Computer::AlwaysAllow));
        fs::write(&file, r#"{"computer": "sometimes", "speaksUp": false}"#).unwrap();
        let saved = Settings::load(&file);
        assert_eq!((saved.computer, saved.speaks_up), (None, Some(false)));
    }

    #[test]
    fn what_another_version_saved_stays() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.json");
        fs::write(&file, r#"{"speaksUp": false, "fromTomorrow": {"bots": ["first"]}}"#).unwrap();
        let saved = Settings { speaks_up: Some(true), ..Settings::load(&file) };
        saved.save(&file).unwrap();
        let now: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert_eq!((&now["speaksUp"], &now["fromTomorrow"]), (&true.into(), &serde_json::json!({"bots": ["first"]})));
    }

    #[test]
    fn an_open_question_survives_a_restart_and_a_broken_one_is_left_out() {
        use crate::view::AskId;
        use guccibot_core::question::Question;
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.json");
        assert_eq!(Settings::load(&file).question, None);
        let question = Question::parse("several: Which toppings? | Cheese | Ham").unwrap();
        let asking = Asking { id: AskId::fresh(), bot: "first".into(), question: question.clone() };
        Settings { question: Some(asking.clone()), ..Settings::default() }.save(&file).unwrap();
        let saved: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        let shape = serde_json::json!({"id": asking.id, "bot": "first", "text": "Which toppings?", "options": ["Cheese", "Ham"], "several": true});
        assert_eq!(saved["question"], shape);
        assert_eq!(Settings::load(&file).question, Some(asking.clone()));
        // Older versions saved no id.
        let mut older = saved.clone();
        older["question"].as_object_mut().unwrap().remove("id");
        fs::write(&file, older.to_string()).unwrap();
        assert_eq!(Settings::load(&file).question.map(|it| it.question), Some(question));
        fs::write(&file, r#"{"question": {"bot": "first"}, "speaksUp": false}"#).unwrap();
        let saved = Settings::load(&file);
        assert_eq!((saved.question, saved.speaks_up), (None, Some(false)));
    }

    /// Opens the app's settings the way a restart does, with the dots the bots had.
    fn restart(file: &Path) -> crate::view::View {
        let saved = Settings::load(file);
        let mut view = crate::view::View::new(saved.bots.unwrap());
        view.alerts = saved.alerts.unwrap_or_default();
        view.remember(saved.attention.unwrap_or_default());
        view
    }

    fn save(view: &crate::view::View, file: &Path) {
        let settings = Settings {
            bots: Some(view.roster.clone()),
            alerts: Some(view.alerts),
            attention: Some(view.attention.clone()),
            ..Settings::default()
        };
        settings.save(file).unwrap();
    }

    #[test]
    fn a_dot_stays_across_restarts_until_the_user_opens_that_bot() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.json");
        let mut roster = Roster::new(guccibot_core::roster::Profile::new("Max", "Alfie"));
        let chef = roster.add("Chef", "", None, &[]).id.clone();
        let coach = roster.add("Coach", "", None, &[]).id.clone();
        let mut view = crate::view::View::new(roster);
        view.notice(&chef, Attention::Question);
        view.notice(&coach, Attention::Finished);
        save(&view, &file);

        let mut view = restart(&file);
        assert_eq!(view.attention, BTreeMap::from([(chef.clone(), Attention::Question), (coach.clone(), Attention::Finished)]));
        assert!(view.read(&chef));
        save(&view, &file);
        assert_eq!(restart(&file).attention, BTreeMap::from([(coach, Attention::Finished)]));
    }

    #[test]
    fn dots_of_gone_bots_and_unreadable_ones_are_left_out() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.json");
        assert_eq!(Settings::load(&file).attention, None);
        let roster = Roster::new(guccibot_core::roster::Profile::new("Max", "Alfie"));
        let max = roster.current().id.clone();
        let bots = serde_json::to_value(&roster).unwrap();
        let saved = serde_json::json!({"bots": bots, "attention": {max.clone(): "message", "gone": "question"}});
        fs::write(&file, saved.to_string()).unwrap();
        assert_eq!(restart(&file).attention, BTreeMap::from([(max.clone(), Attention::Message)]));
        // With alerts off nothing comes back.
        let off = serde_json::json!({"bots": bots, "alerts": "off", "attention": {max: "message"}});
        fs::write(&file, off.to_string()).unwrap();
        assert!(restart(&file).attention.is_empty());
        fs::write(&file, r#"{"attention": {"first": "loud"}, "speaksUp": false}"#).unwrap();
        let saved = Settings::load(&file);
        assert_eq!((saved.attention, saved.speaks_up), (None, Some(false)));
    }
}
