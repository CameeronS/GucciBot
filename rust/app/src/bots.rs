//! The bots that the windows show: this computer's own, or those of another home that the user went to. Whatever the
//! pages, the menus and the windows want of them goes through here, so nothing else has to know where they live. See
//! docs/homes.md.

use std::sync::{Arc, Mutex, MutexGuard};

use futures_util::{
    FutureExt,
    future::{BoxFuture, ready},
};
use guccibot_core::{orders::ThreadRef, place, roster::Appearance};
use guccibot_home::{
    JoinedSound,
    kept::{self, Kept},
};
use guccibot_homes::{
    Current, ELSEWHERE, File, Homes, HomesSetup, Host, HostSetup, Outcome, Picture, Seat as _, TABLE, Told, Way, link::Listen,
    way,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter, Manager, ipc::Invoke, ipc::InvokeBody};

use crate::{
    bot::{Change, Home, Seat},
    menus,
    view::{Act, AppIcon, Attention, Icon, Phase, Theme, View},
    windows,
};

const IN_A_WINDOW: &str = "Open GucciBot’s window to do that.";
#[cfg(debug_assertions)]
const IN_A_DEMO: &str = "That doesn’t work in demos.";

pub struct Bots {
    app: AppHandle,
    /// This computer's own bots, which go on while the windows show others. A demo has none.
    #[cfg_attr(not(feature = "direct"), allow(dead_code))]
    home: Option<Home>,
    /// This computer's seat at its own bots. Its microphone, hotkey and looks belong to that one.
    seat: Seat,
    /// All the homes this computer knows, and itself as one. A demo has none.
    homes: Option<Homes>,
    /// What the user says to the bots of another home, and hears from them. A demo has none.
    sound: Option<Arc<JoinedSound>>,
    #[cfg(debug_assertions)]
    pub host: Option<Host>,
    now: Mutex<Now>,
}

struct Now {
    /// The home that the windows show. The pages are told first, so it changes a moment after `Homes` did.
    place: Current,
    own: Own,
    /// The last view of another home.
    there: Option<Arc<Value>>,
    /// Why nothing can be done at the other home right now, in a few words.
    away: Option<String>,
    shown: Arc<Shown>,
    is_looking: bool,
}

/// What's this computer's own business in a view, wherever the bots live.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Own {
    theme: Theme,
    app_icon: AppIcon,
    shortcut: Vec<String>,
    can_launch_at_login: bool,
    launch_at_login: bool,
    shows_in_tray: bool,
    keeps_ready: bool,
    has_hotkey: bool,
    has_microphone: bool,
}

impl Own {
    fn new(view: &View) -> Self {
        Self {
            theme: view.theme,
            app_icon: view.app_icon,
            shortcut: view.shortcut.clone(),
            can_launch_at_login: cfg!(any(windows, target_os = "macos")),
            launch_at_login: view.launch_at_login,
            shows_in_tray: view.shows_in_tray,
            keeps_ready: view.keeps_ready,
            has_hotkey: view.has_hotkey,
            has_microphone: view.has_microphone,
        }
    }

    /// The view of another home as this computer's pages get it.
    fn over(&self, view: &Value) -> Value {
        let mut view = view.clone();
        if let (Value::Object(view), Value::Object(own)) = (&mut view, json!(self)) {
            view.extend(own);
        }
        view
    }
}

/// What the menus, the icons and the bar need of a view. It's read from what the pages get, so both say the same.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Shown {
    pub status: String,
    pub phase: Phase,
    pub bots: Vec<Bot>,
    current: String,
    glance: Option<Glance>,
    pub contact: Option<Contact>,
    pub contacts: Vec<Contact>,
    pub is_recording: bool,
    pub is_hands_free: bool,
    pub is_muted: bool,
    pub is_locked: bool,
    /// What Stop would end.
    pub turn: Option<u64>,
    pub has_microphone: bool,
    pub shows_in_tray: bool,
    pub theme: Theme,
    pub app_icon: AppIcon,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Bot {
    pub id: String,
    pub name: String,
    /// Which one of its pictures it has now, if any.
    pub icon: Option<u64>,
    #[serde(flatten)]
    pub appearance: Appearance,
    pub attention: Option<Attention>,
}

impl Bot {
    pub fn look(&self) -> Icon {
        self.icon.map_or(Icon::Face(self.appearance), Icon::Picture)
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Glance {
    bot: String,
}

/// Someone to talk to in place of the bot.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Contact {
    pub thread: ThreadRef,
    pub name: String,
    pub machine: String,
}

impl Default for Shown {
    fn default() -> Self {
        Self {
            status: String::new(),
            phase: Phase::Loading(String::new()),
            bots: vec![],
            current: String::new(),
            glance: None,
            contact: None,
            contacts: vec![],
            is_recording: false,
            is_hands_free: false,
            is_muted: false,
            is_locked: false,
            turn: None,
            has_microphone: false,
            shows_in_tray: false,
            theme: Theme::default(),
            app_icon: AppIcon::default(),
        }
    }
}

impl Shown {
    pub fn read(view: &Value) -> Self {
        // Without what it was, as that may be something the user said.
        Self::deserialize(view).unwrap_or_else(|_| {
            log::warn!("The menus can't make anything of this view");
            Self::default()
        })
    }

    /// Another home that can't be reached. Its bots stay in the menus, and nothing can be done with them.
    fn away(self, why: String) -> Self {
        Self { status: why.clone(), phase: Phase::Loading(why), ..self }
    }

    /// The bot whose chat the user is in. None before the first view of another home.
    pub fn bot(&self) -> Option<&Bot> {
        self.bots.iter().find(|bot| self.is_current(bot))
    }

    pub fn is_current(&self, bot: &Bot) -> bool {
        bot.id == self.current
    }

    /// The bot whose chat is on the screen, which can be another one during a call.
    pub fn seen(&self) -> Option<&Bot> {
        let glanced = self.glance.as_ref().and_then(|glance| self.bots.iter().find(|bot| bot.id == glance.bot));
        glanced.or_else(|| self.bot())
    }

    pub fn can_talk(&self) -> bool {
        self.phase.is_usable()
    }
}

pub fn of(app: &AppHandle) -> tauri::State<'_, Bots> {
    app.state()
}

/// Does this with the bots on the main thread, one after the other. While the app starts it waits for them.
pub fn with(app: &AppHandle, work: impl FnOnce(&Bots) + Send + 'static) {
    let to = app.clone();
    _ = app.run_on_main_thread(move || _ = to.try_state::<Bots>().map(|bots| work(&bots)));
}

/// Links that were opened before the bots were there.
static EARLY: Mutex<Vec<String>> = Mutex::new(vec![]);

/// Something outside GucciBot opened this link. A code to join with waits in the window for the user.
pub fn open(app: &AppHandle, link: &str) {
    match app.try_state::<Bots>() {
        Some(bots) => bots.offer(link),
        None => EARLY.lock().unwrap().push(link.into()),
    }
}

/// For those, and for the one that Windows started the app with.
pub fn open_early(app: &AppHandle) {
    let given = std::env::args().skip(1).filter(|_| cfg!(windows));
    let early = std::mem::take(&mut *EARLY.lock().unwrap());
    early.into_iter().chain(given).for_each(|link| of(app).offer(&link));
}

/// Has the pages' commands go to the bots, wherever those live. What's left is for the windows.
pub fn before(windows: impl Fn(Invoke) -> bool + Send + Sync + 'static) -> impl Fn(Invoke) -> bool + Send + Sync + 'static {
    move |invoke| {
        let webview = invoke.message.webview_ref();
        let with = if let InvokeBody::Json(with) = invoke.message.payload() { with.clone() } else { Value::Null };
        let bots = webview.try_state::<Bots>();
        match bots.and_then(|bots| bots.answer(invoke.message.command(), with, webview.label() == "main")) {
            Some(answer) => {
                invoke.resolver.respond_async(answer.map(|outcome| outcome.map_err(Into::into)));
                true
            }
            None => windows(invoke),
        }
    }
}

/// Only this computer gets there, so no firewall asks about it.
fn alone() -> Listen {
    Listen::At { address: ([127, 0, 0, 1], 0).into(), told: vec![] }
}

impl Bots {
    /// The app takes devices in once the user shares its bots, and only then listens for any.
    pub fn start(app: &AppHandle, home: Home, seat: Seat, sound: Arc<JoinedSound>) -> Self {
        let folder = place::support();
        let tell = app.clone();
        let (host, homes) = tauri::async_runtime::block_on(async {
            let Kept { file, secrets, save_file, save_secrets } = kept::host(&folder);
            let host = Host::start(HostSetup {
                engine: Arc::new(home.clone()),
                name: kept::name(),
                relay: kept::relay(),
                listen: if guccibot_home::stand_in::is_alone() { alone() } else { Listen::Network },
                file,
                secrets,
                save_file,
                save_secrets,
            });
            let host = host.await;
            let Kept { file, secrets, save_file, save_secrets } = kept::homes(&folder);
            let homes = Homes::start(HomesSetup {
                name: kept::name(),
                app: app.package_info().version.to_string(),
                relay: kept::relay(),
                host: Some(host.clone()),
                sound: Some(sound.clone()),
                file,
                secrets,
                save_file,
                save_secrets,
                tell: Box::new(move |told| self::with(&tell, |bots| bots.told(told))),
            });
            (host, homes)
        });
        #[cfg(not(debug_assertions))]
        drop(host);
        let (view, place) = (seat.view(), homes.current());
        let now = Now {
            place,
            own: Own::new(&view),
            there: None,
            away: None,
            shown: Arc::new(Shown::read(&json!(view))),
            is_looking: false,
        };
        let bots = Self {
            app: app.clone(),
            home: Some(home),
            seat,
            homes: Some(homes),
            sound: Some(sound),
            #[cfg(debug_assertions)]
            host: Some(host),
            now: Mutex::new(now),
        };
        if !bots.are_here() {
            bots.seat.go_elsewhere(true);
            let now = &mut *bots.now();
            now.away = bots.homes.as_ref().and_then(|homes| away(&homes.state()));
            now.shown = Arc::new(now.shown_there());
        }
        bots
    }

    /// Only shows this, for trying out the screens.
    #[cfg(debug_assertions)]
    pub fn showing(app: &AppHandle, view: View) -> Self {
        let now = Now {
            place: Current::This,
            own: Own::new(&view),
            there: None,
            away: None,
            shown: Arc::new(Shown::read(&json!(view))),
            is_looking: false,
        };
        Self {
            app: app.clone(),
            home: None,
            seat: Seat::showing(view),
            homes: None,
            sound: None,
            host: None,
            now: Mutex::new(now),
        }
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap()
    }

    /// This computer's own bots.
    #[cfg(feature = "direct")]
    pub fn home(&self) -> Option<&Home> {
        self.home.as_ref()
    }

    /// For what can only be done where the bots live.
    pub fn own(&self) -> &Seat {
        &self.seat
    }

    /// Whether the windows show this computer's own bots.
    pub fn are_here(&self) -> bool {
        self.now().place == Current::This
    }

    pub fn shown(&self) -> Arc<Shown> {
        self.now().shown.clone()
    }

    /// What the pages show. Nothing before another home sent any.
    pub fn view(&self) -> Value {
        match &*self.now() {
            Now { place: Current::This, .. } => seen(Current::This, json!(self.seat.view())),
            Now { place, own, there, .. } => there.as_ref().map_or(Value::Null, |view| seen(*place, own.over(view))),
        }
    }

    /// Whose bots the pages show, as they have to say with what the user does. See [`seen`].
    #[cfg(debug_assertions)]
    pub fn at(&self) -> Value {
        json!(self.now().place)
    }

    // MARK: What happens to the bots. All of it is on the main thread, in the order it happened.

    /// Something happened to this computer's own bots.
    pub fn hear(&self, change: Change) {
        let (app, are_here) = (&self.app, self.are_here());
        match change {
            Change::View(view) => {
                if let Some(sound) = &self.sound {
                    sound.keep_ready(view.keeps_ready);
                }
                let own = Own::new(&view);
                let is_new = std::mem::replace(&mut self.now().own, own.clone()) != own;
                if are_here {
                    self.show(seen(Current::This, json!(view)));
                } else if is_new {
                    self.show_there();
                }
            }
            Change::Level(level) => _ = app.emit("level", level),
            Change::Heard => crate::play_heard(),
            Change::Open(address) => crate::open_link(address),
            Change::Front => windows::show_main(app, None),
            Change::Alert if are_here => windows::flash(app),
            Change::Alert => {}
            #[cfg(feature = "direct")]
            Change::Quit => app.exit(0),
        }
    }

    /// The same for the sound of this computer while it uses another home. There's nothing else that it tells.
    pub fn hear_there(&self, change: Change) {
        match change {
            Change::Level(level) => _ = self.app.emit("level", level),
            Change::Heard => crate::play_heard(),
            _ => {}
        }
    }

    /// Something happened to the homes this computer knows, or to the bots of the one it shows.
    fn told(&self, told: Told) {
        let app = &self.app;
        match told {
            Told::Homes(homes) => {
                self.now().away = away(&homes);
                self.go(match homes["current"].as_str() {
                    Some("this") => Current::This,
                    Some(id) => id.parse().map_or(Current::Nowhere, Current::Home),
                    None => Current::Nowhere,
                });
                // The page asks for the view as soon as it hears of another home, so that comes after `go`.
                _ = app.emit("homes", homes);
                if !self.are_here() {
                    self.follow_there();
                }
            }
            Told::View(view) => {
                self.now().there = Some(view);
                self.show_there();
            }
            Told::Open(address) => crate::open_link(address),
            Told::Copy(text) => {
                if let Err(error) = crate::copy(text) {
                    log::warn!("Couldn't copy what the home gave: {error}");
                }
            }
            Told::Front => windows::show_main(app, None),
            Told::Alert => windows::flash(app),
        }
    }

    /// The user went to other bots, or came back to this computer's own.
    fn go(&self, place: Current) {
        let is_looking = {
            let now = &mut *self.now();
            if now.place == place {
                return;
            }
            (now.place, now.there) = (place, None);
            now.is_looking
        };
        let are_here = place == Current::This;
        if !are_here {
            self.hush();
        }
        self.seat.go_elsewhere(!are_here);
        self.seat.act(Act::Look { on: is_looking && are_here });
        if are_here {
            self.show(self.view());
        }
    }

    fn show_there(&self) {
        let view = self.view();
        if !view.is_null() {
            _ = self.app.emit("view", view);
        }
        self.follow_there();
    }

    fn follow_there(&self) {
        let shown = self.now().shown_there();
        self.follow(shown);
    }

    fn show(&self, view: Value) {
        let shown = Shown::read(&view);
        _ = self.app.emit("view", view);
        self.follow(shown);
    }

    /// Has the menus, the icons and the bar show this too.
    fn follow(&self, shown: Shown) {
        let (app, shown) = (&self.app, Arc::new(shown));
        self.now().shown = shown.clone();
        _ = menus::show(app, &shown, false);
        windows::show_icon(app, &shown);
        windows::follow_call(app, shown.is_hands_free);
        windows::follow_theme(app, shown.theme);
        windows::follow_locked(app, &shown);
        crate::follow_recording(app, shown.is_recording);
    }

    // MARK: What the user does

    /// Ends the call, the recording and the dictation, before the user can't see those bots any more.
    pub fn hush(&self) {
        let view = self.seat.view();
        if view.is_hands_free {
            self.seat.act(Act::HangUp);
        }
        if view.is_recording() {
            self.seat.act(Act::CancelRecording);
        }
        if view.phase == Phase::Dictating {
            self.seat.act(Act::FinishDictation);
        }
    }

    /// The same for the bots of another home. Going away from those ends all of it by itself.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn hush_there(&self) {
        let shown = self.shown();
        if self.are_here() {
            return;
        }
        if shown.is_hands_free {
            self.voice("hangUp");
        }
        if shown.is_recording {
            self.voice("cancelRecording");
        }
        if shown.phase == Phase::Dictating {
            self.voice("finishDictation");
        }
    }

    /// Whether the user looks at the window. Only the bots they see there count as seen.
    pub fn look(&self, on: bool) {
        if std::mem::replace(&mut self.now().is_looking, on) == on {
            return;
        }
        self.seat.act(Act::Look { on: on && self.are_here() });
        // It remembers this for whichever home the user goes to next.
        self.does(json!({"do": "look", "on": on}));
    }

    /// For what the user says, by the name of the act.
    pub fn voice(&self, act: &str) {
        self.does(json!({"do": act}));
    }

    /// Something from a menu, as the pages would send it.
    pub fn does(&self, act: Value) {
        let act = match (act["do"].as_str(), &self.homes) {
            (Some("look"), Some(homes)) => homes.command("act", json!({"act": act})),
            _ => self.act(None, act),
        };
        tauri::async_runtime::spawn(async move {
            if let Err(why) = act.await {
                log::warn!("Something from a menu didn't work: {why}");
            }
        });
    }

    /// `at` as in [`Homes::command`].
    fn act(&self, at: Option<Value>, act: Value) -> BoxFuture<'static, Outcome> {
        #[cfg(debug_assertions)]
        if self.home.is_none() {
            return ready(serde_json::from_value(act).map(|act| self.act_in_demo(act)).map_err(|it| it.to_string())).boxed();
        }
        let here = |act| guccibot_homes::Seat::act(&self.seat, act).map(|done| done.map(|()| Value::Null)).boxed();
        if self.are_here() {
            return here(act);
        }
        let name = act["do"].as_str().unwrap_or_default();
        match way(name, &act) {
            Some(Way::Device) => here(act),
            _ => self.there("act", at, json!({"act": act})),
        }
    }

    /// For the bots of another home. Those the user sees get it, or nobody.
    fn there(&self, name: &str, at: Option<Value>, mut with: Value) -> BoxFuture<'static, Outcome> {
        let Some(homes) = &self.homes else { return fail(ELSEWHERE) };
        with["at"] = at.unwrap_or_else(|| json!(self.now().place));
        homes.command(name, with)
    }

    /// What comes of a page's command, or nothing when it's for the windows. `at` in it says whose bots the user saw when
    /// they did this, from the view of the page. They can be with others by now, whose first bot has the same id.
    pub fn answer(&self, name: &str, mut with: Value, is_main: bool) -> Option<BoxFuture<'static, Outcome>> {
        let (at, place) = (with.as_object_mut().and_then(|with| with.remove("at")), self.now().place);
        let are_here = place == Current::This;
        // Some can only be done where the bots live. There nothing is left out.
        let way = if are_here { TABLE.iter().find(|(known, _)| *known == name)?.1 } else { way(name, &with)? };
        Some(match (name, way) {
            ("view", _) => ready(Ok(self.view())).boxed(),
            _ if is_for_bots(name, way) && at != Some(json!(place)) => fail(ELSEWHERE),
            ("act", _) => self.act(at, with["act"].clone()),
            (_, Way::Device | Way::File) => return None,
            (_, Way::AtHome(_)) if are_here => return None,
            // The call bar only shows the bots.
            _ if !is_main && name != "homes" => fail(IN_A_WINDOW),
            #[cfg(debug_assertions)]
            _ if self.home.is_none() => self.ask_in_demo(name),
            (_, Way::Homes | Way::Host) => self.homes.as_ref()?.command(name, with),
            (_, Way::AtHome(why)) => fail(why),
            _ if are_here => self.seat.ask(name, with),
            _ => self.there(name, at, with),
        })
    }

    /// Gives the bots a file, for a command that's [`Way::File`]. What's given first arrives first, whether or not anyone
    /// waits for it. `at` in it is as in [`answer`](Self::answer), from before the user chose the file.
    pub fn give(&self, name: &str, with: Value, file: File) -> BoxFuture<'static, Outcome> {
        let place = self.now().place;
        match &self.homes {
            _ if with["at"] != json!(place) => fail(ELSEWHERE),
            Some(homes) if place != Current::This => homes.give(name, with, file),
            _ => self.seat.take(name, with, file),
        }
    }

    /// An `image` in a message or a draft, or a bot's own `icon`.
    pub fn picture(&self, what: &'static str, id: String) -> BoxFuture<'static, Option<Picture>> {
        match &self.homes {
            Some(homes) if !self.are_here() => {
                let homes = homes.clone();
                async move { homes.bytes(what, &id).await.ok() }.boxed()
            }
            _ => ready(self.seat.bytes(what, &id)).boxed(),
        }
    }

    fn offer(&self, link: &str) {
        if self.homes.as_ref().is_some_and(|homes| homes.offer(link)) {
            windows::show_main(&self.app, None);
        }
    }

    /// The computer woke up, the network changed or the user came back to the app.
    pub fn wake(&self) {
        if let Some(homes) = &self.homes {
            homes.wake();
        }
    }

    /// A demo has no bots to do anything, but the app's own look can be tried out.
    #[cfg(debug_assertions)]
    fn act_in_demo(&self, act: Act) -> Value {
        let view = self.seat.restyled(|view| match act {
            Act::ChooseTheme { theme } => view.theme = theme,
            Act::ChooseAppIcon { icon } => view.app_icon = icon,
            _ => {}
        });
        with(&self.app, |bots| bots.hear(Change::View(Box::new(view))));
        Value::Null
    }

    #[cfg(debug_assertions)]
    fn ask_in_demo(&self, name: &str) -> BoxFuture<'static, Outcome> {
        // The bots in a demo are made up, but the first one has the same id as the user's own.
        let off = |bot: &Bot| guccibot_home::notion::Access::off(bot.id.clone());
        match name {
            "notion_connections" => ready(Ok(json!(self.shown().bots.iter().map(off).collect::<Vec<_>>()))).boxed(),
            _ => fail(IN_A_DEMO),
        }
    }
}

impl Now {
    /// Before the first view there are no bots to show, only this computer's own ways.
    fn shown_there(&self) -> Shown {
        let nothing = json!({});
        let shown = Shown::read(&self.own.over(self.there.as_deref().unwrap_or(&nothing)));
        match &self.away {
            Some(why) => shown.away(why.clone()),
            None => shown,
        }
    }
}

/// A view as the pages get it. It says whose bots it shows, and they say that back with whatever the user does.
fn seen(at: Current, mut view: Value) -> Value {
    view["at"] = json!(at);
    view
}

/// Whether this does something with the bots that a page shows, or asks them something.
fn is_for_bots(name: &str, way: Way) -> bool {
    name == "act" || !matches!(way, Way::Homes | Way::Host | Way::Device)
}

/// Why the home in use can't be reached, for the menus. Nothing while it can, and for this computer.
fn away(homes: &Value) -> Option<String> {
    let home = homes["list"].as_array()?.iter().find(|home| home["id"] == homes["current"])?;
    let name = home["name"].as_str().unwrap_or("your bots");
    match home["standing"]["is"].as_str()? {
        "connected" => None,
        "connecting" => Some(format!("Connecting to {name}…")),
        "refused" => Some(format!("Can’t use the bots on {name}")),
        _ => Some(format!("Can’t reach {name}")),
    }
}

fn fail(why: &str) -> BoxFuture<'static, Outcome> {
    ready(Err(why.into())).boxed()
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;

    fn view(shot: &str) -> View {
        crate::demo::shots().into_iter().find(|it| it.name == shot).unwrap().view
    }

    #[test]
    fn the_menus_read_what_the_pages_get() {
        for shot in crate::demo::shots() {
            let read: Result<Shown, _> = Shown::deserialize(&json!(shot.view));
            let shown = read.unwrap_or_else(|why| panic!("{}: {why}", shot.name));
            assert_eq!(shown.status, shot.view.status(), "{}", shot.name);
            assert_eq!(shown.bot().unwrap().id, shot.view.roster.current().id);
            assert_eq!(shown.seen().unwrap().id, shot.view.shown().id);
            assert_eq!((&shown.phase, shown.is_recording), (&shot.view.phase, shot.view.is_recording()));
        }
    }

    #[test]
    fn another_home_leaves_this_computer_its_own_ways() {
        let mut here = view("chat");
        (here.theme, here.app_icon, here.launch_at_login) = (Theme::Dark, AppIcon::Color(4), true);
        (here.has_microphone, here.has_hotkey, here.shortcut) = (true, true, vec!["F5".into()]);
        let mut there = here.clone();
        (there.theme, there.app_icon, there.has_microphone) = (Theme::Light, AppIcon::Bot, false);
        there.roster.get_mut(&here.roster.current().id).unwrap().name = "Ada".into();
        let page = Own::new(&here).over(&json!(there));
        for own in ["theme", "appIcon", "shortcut", "launchAtLogin", "canLaunchAtLogin", "hasHotkey", "hasMicrophone"] {
            assert_eq!(page[own], json!(here)[own], "{own}");
        }
        assert_eq!((&page["bots"], &page["lines"]), (&json!(there)["bots"], &json!(there)["lines"]));
        let shown = Shown::deserialize(&page).unwrap();
        assert_eq!((shown.bot().unwrap().name.as_str(), shown.can_talk()), ("Ada", true));
        assert!(Shown::read(&json!(here)).can_talk());
    }

    #[test]
    fn a_page_says_whose_bots_get_what_the_user_does() {
        assert_eq!(seen(Current::This, json!(view("chat")))["at"], "this");
        for name in ["act", "answer_secret", "answer_question", "bot_notes", "paste_image", "pick_bot_folder"] {
            assert!(is_for_bots(name, way(name, &Value::Null).unwrap()), "{name}");
        }
        // Going somewhere works from anywhere, and so does what's about the window.
        for name in ["use_home", "homes", "invite_device", "open_link", "copy"] {
            assert!(!is_for_bots(name, way(name, &Value::Null).unwrap()), "{name}");
        }
    }

    #[test]
    fn the_menus_say_when_a_home_is_out_of_reach() {
        let homes = |standing: Value| json!({"current": "a", "list": [{"id": "a", "name": "Studio", "standing": standing}]});
        assert_eq!(away(&homes(json!({"is": "connected", "route": "local"}))), None);
        assert_eq!(away(&homes(json!({"is": "connecting"}))).unwrap(), "Connecting to Studio…");
        assert_eq!(away(&homes(json!({"is": "offline", "since": "2026-12-22T12:00:00Z"}))).unwrap(), "Can’t reach Studio");
        assert_eq!(away(&json!({"current": "this", "list": []})), None);

        let own = Own::new(&view("chat"));
        let mut now = Now {
            place: Current::Nowhere,
            own,
            there: None,
            away: Some("Connecting to Studio…".into()),
            shown: Arc::default(),
            is_looking: false,
        };
        let nothing_yet = now.shown_there();
        assert_eq!((nothing_yet.bot(), nothing_yet.status.as_str()), (None, "Connecting to Studio…"));
        now.there = Some(Arc::new(json!(view("chat"))));
        let gone = now.shown_there();
        assert!(gone.bot().is_some() && !gone.phase.is_usable(), "its bots are still named, and nothing can be asked of them");
        now.away = None;
        assert!(now.shown_there().phase.is_usable());
    }
}
