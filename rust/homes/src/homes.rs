//! The homes that a device knows, the one it shows, and what the page can do with them.

mod account;
mod moving;
mod state;
mod visit;

use std::sync::{Arc, Mutex, MutexGuard, Weak};

use futures_util::{
    FutureExt,
    future::{BoxFuture, ready},
};
use guccibot_link::{Device, HomeId, KnownHome, Me, Platform, Relay, Ticket, join};
use log::warn;
use serde_json::{Value, json};
use tokio::sync::{Notify, Semaphore, mpsc, oneshot, watch};

pub use state::Current;
use state::{Entry, Joining, Mention, News, SignIn, Standing, State, Task, Try};
use visit::{Order, Reply, Visit, What};

use crate::{
    carry::MOST_BYTES,
    engine::{File, Outcome, Picture, Sound},
    host::Host,
    kept::{HomesFile, HomesSecrets, Kept, Save},
    say,
    table::{Asking, Gap, Way, way},
    words::{Hello, VERSION},
};

/// So many pictures are on their way at once. The views wait behind them.
const MOST_PICTURES: usize = 2;

pub struct HomesSetup {
    /// This device's name, as long as it isn't a home with one of its own.
    pub name: String,
    /// The version of the app.
    pub app: String,
    /// Where a typed code and the account are looked for. Usually [`Relay::standard`].
    pub relay: Option<Relay>,
    /// This computer as a home. The desktop app always has one.
    pub host: Option<Host>,
    /// What this device hears and says with, for the bots of a home elsewhere. Without it nobody can talk with them here.
    pub sound: Option<Arc<dyn Sound>>,
    pub file: HomesFile,
    pub secrets: HomesSecrets,
    /// Neither may call the homes.
    pub save_file: Save<HomesFile>,
    pub save_secrets: Save<HomesSecrets>,
    /// Hears what happened, one after the other, from a task of its own.
    pub tell: Box<dyn Fn(Told) + Send>,
}

/// Something for the app to react to.
#[derive(Debug, Clone, PartialEq)]
pub enum Told {
    /// The event `homes` for the page.
    Homes(Value),
    /// The event `view`, from the home in use.
    View(Arc<Value>),
    /// A web page to open in the browser.
    Open(String),
    /// Text for the clipboard.
    Copy(String),
    Front,
    Alert,
}

/// The homes this device knows. Cheap to clone. Dropping the last one ends every link. It has to be started inside tokio.
#[derive(Clone)]
pub struct Homes {
    inside: Arc<Inside>,
    _tasks: Arc<Vec<Task>>,
}

struct Inside {
    /// Itself, for the tasks. They don't keep it.
    this: Weak<Inside>,
    name: String,
    app: String,
    relay: Option<Relay>,
    host: Option<Host>,
    sound: Option<Arc<dyn Sound>>,
    file: Arc<Kept<HomesFile>>,
    secrets: Kept<HomesSecrets>,
    state: Mutex<State>,
    told: mpsc::UnboundedSender<Told>,
    woken: watch::Sender<u64>,
    look_now: Arc<Notify>,
    fetching: Semaphore,
}

impl Homes {
    pub fn start(setup: HomesSetup) -> Self {
        let HomesSetup { name, app, relay, host, sound, file, secrets, save_file, save_secrets, tell } = setup;
        let (told, mut to_tell) = mpsc::unbounded_channel();
        let is_known = |id: &HomeId| file.homes.iter().any(|home| home.card.id == *id);
        let current = match file.current.filter(is_known) {
            Some(id) => Current::Home(id),
            None if host.is_some() => Current::This,
            None => Current::Nowhere,
        };
        let state = State {
            current,
            homes: vec![],
            joining: None,
            offered: None,
            moving: None,
            sign_in: SignIn::Unknown,
            latest: vec![],
            count: 0,
            told: Value::Null,
        };
        let (known, a_move) = (file.homes.clone(), file.moving.clone());
        let inside = Arc::new_cyclic(|this| Inside {
            this: this.clone(),
            name,
            app,
            relay,
            host,
            sound,
            file: Arc::new(Kept::new(file, save_file)),
            secrets: Kept::new(secrets, save_secrets),
            state: Mutex::new(state),
            told,
            woken: watch::Sender::new(0),
            look_now: Arc::default(),
            fetching: Semaphore::new(MOST_PICTURES),
        });
        {
            let mut state = inside.lock();
            for home in known {
                inside.visit(&mut state, home);
            }
            if let Some(a_move) = a_move {
                inside.go_on_moving(&mut state, a_move);
            }
            inside.publish(&mut state);
        }
        let telling = tokio::spawn(async move {
            while let Some(told) = to_tell.recv().await {
                tell(told);
            }
        });
        let tasks = [
            Some(telling.abort_handle()),
            inside.host.as_ref().map(|host| tokio::spawn(follow_host(inside.this.clone(), host.clone())).abort_handle()),
            inside
                .relay
                .as_ref()
                .map(|_| tokio::spawn(account::follow(inside.this.clone(), inside.look_now.clone())).abort_handle()),
        ];
        Self { inside, _tasks: Arc::new(tasks.into_iter().flatten().map(Task).collect()) }
    }

    /// Where the bots are that the page shows. While that's [`Current::This`], the app asks its own engine.
    pub fn current(&self) -> Current {
        self.inside.lock().current
    }

    /// What the command `homes` answers.
    pub fn state(&self) -> Value {
        self.inside.lock().told.clone()
    }

    /// What the command `view` answers for a home elsewhere: its last view, also while it's out of reach.
    pub fn view(&self) -> Option<Arc<Value>> {
        self.inside.lock().entry()?.view.clone()
    }

    /// Does a command of the page, by its name and arguments: those about homes and devices, `view`, `act`, and what the
    /// home in use answers. See [`TABLE`](crate::TABLE). It fails with a sentence for the user.
    ///
    /// What's sent to the home is in order when this is called in order, whether or not the futures are awaited.
    ///
    /// `at` says which home it's for, as in `current` of [`state`](Self::state). The home in use gets nothing that was meant
    /// for another one. Without it, it's for the home in use.
    pub fn command(&self, name: &str, mut with: Value) -> BoxFuture<'static, Outcome> {
        let (inside, at) = (self.inside.clone(), take_at(&mut with));
        match way(name, &with) {
            Some(Way::Homes) => match name {
                "homes" => {
                    inside.look_now.notify_one();
                    ready(Ok(self.state())).boxed()
                }
                "view" => ready(Ok(self.view().map_or(Value::Null, |view| Value::clone(&view)))).boxed(),
                "act" => inside.act(at, with["act"].clone()),
                _ => {
                    let name = name.to_string();
                    async move { inside.command(&name, with).await }.boxed()
                }
            },
            Some(Way::Host) => {
                let name = name.to_string();
                async move { inside.command_host(&name, with).await }.boxed()
            }
            Some(Way::Ask(asking)) => inside.ask(at, What::Ask(name.into(), with, asking == Asking::Reads)),
            Some(Way::AtHome(why)) => ready(Err(why.into())).boxed(),
            Some(_) => ready(Err(say::NOT_FROM_HERE.into())).boxed(),
            None => ready(Err(say::NOT_KNOWN.into())).boxed(),
        }
    }

    /// Gives the home in use a file that the user chose, dropped or pasted, for a command that's [`Way::File`]. Order
    /// and `at` matter as in [`command`](Self::command).
    pub fn give(&self, name: &str, mut with: Value, file: File) -> BoxFuture<'static, Outcome> {
        if way(name, &with) != Some(Way::File) {
            return ready(Err(say::NOT_KNOWN.into())).boxed();
        }
        if file.data.len() > MOST_BYTES {
            return ready(Err(say::TOO_BIG.into())).boxed();
        }
        self.inside.ask(take_at(&mut with), What::Give(name.into(), with, file))
    }

    /// An `image` or `icon` of the home in use, by its id. It's kept for as long as the view mentions it.
    pub async fn bytes(&self, what: &str, id: &str) -> Outcome<Picture> {
        self.inside.bytes(what, id).await
    }

    /// Takes a `guccibot://join/…` link that something outside GucciBot opened. It only gets into the field: joining is up
    /// to the user, as any website can open one. Whether it was such a link.
    pub fn offer(&self, link: &str) -> bool {
        let ticket = link.trim().parse::<Ticket>().ok().filter(|_| link.trim().starts_with("guccibot:"));
        let Some(ticket) = ticket else { return false };
        // The page only sees a change, and the same link may be opened again.
        self.inside.change(|state| state.offered = None);
        self.inside.change(|state| state.offered = Some(ticket.link()));
        true
    }

    /// Call it when the computer woke up, the app came to the front or the network changed.
    pub fn wake(&self) {
        self.inside.look_now.notify_one();
        self.inside.woken.send_modify(|times| *times += 1);
        if let Some(host) = &self.inside.host {
            host.wake();
        }
    }
}

impl Inside {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// Changes something, and tells the page.
    fn change<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let mut state = self.lock();
        let result = change(&mut state);
        self.publish(&mut state);
        result
    }

    fn publish(&self, state: &mut State) {
        let here = self.host.as_ref().map(|host| host.here().borrow().clone());
        let now = state.to_json(here.as_ref());
        if now != state.told {
            state.told = now.clone();
            let _ = self.told.send(Told::Homes(now));
        }
    }

    fn me(&self) -> Me {
        let name = self.host.as_ref().map(|host| host.here().borrow().name.clone());
        Me { name: name.unwrap_or_else(|| self.name.clone()), platform: Platform::here() }
    }

    fn name_of(&self, home: HomeId) -> Option<String> {
        self.lock().find(&home).map(|entry| entry.known.card.name.clone())
    }

    // MARK: The homes it knows

    /// Goes to the home and stays in touch with it, in place of an earlier visit.
    fn visit(&self, state: &mut State, home: KnownHome) {
        let (id, me, number) = (home.card.id, self.me(), state.next());
        let sits = state.current == Current::Home(id);
        let hello =
            Hello { version: VERSION, app: self.app.clone(), name: me.name.clone(), platform: me.platform, run: run(), sits };
        let homes = self.this.clone();
        let save = move |home: &KnownHome| homes.upgrade().map_or(Ok(()), |homes| homes.learn(home));
        let device = Device::start(self.secrets.get().keys, me, home.clone(), save);
        let latest = if sits { state.latest.clone() } else { vec![] };
        let visit = Visit::new(self.this.clone(), id, number, device, hello, latest, self.sound.clone());
        let (orders, to_do) = mpsc::unbounded_channel();
        let task = tokio::spawn(visit.run(to_do, self.woken.subscribe())).abort_handle();
        let before = state.homes.iter().position(|entry| entry.known.card.id == id);
        let view = before.and_then(|at| state.homes[at].view.clone());
        let entry = Entry {
            known: home,
            number,
            standing: Standing::Connecting,
            about: None,
            view,
            pictures: Default::default(),
            orders,
            _task: Task(task),
        };
        match before {
            Some(at) => state.homes[at] = entry,
            None => state.homes.push(entry),
        }
    }

    /// The home has another name or address.
    fn learn(&self, home: &KnownHome) -> Outcome<()> {
        self.change(|state| {
            if let Some(entry) = state.find_mut(&home.card.id) {
                entry.known = home.clone();
            }
        });
        self.file.change(|file| {
            if let Some(known) = file.homes.iter_mut().find(|known| known.card.id == home.card.id) {
                *known = home.clone();
            }
        })
    }

    /// Hears from a visit.
    fn hear(&self, home: HomeId, number: u64, news: News) {
        let mut state = self.lock();
        let is_current = state.current == Current::Home(home);
        let Some(entry) = state.find_mut(&home).filter(|entry| entry.number == number) else { return };
        let told = match news {
            News::Standing(standing) => {
                // The page may have gone there since, and then the view comes first.
                let is_early = is_current && entry.view.is_none() && matches!(standing, Standing::Connected { .. });
                let standing = if is_early { Standing::Connecting } else { standing };
                if entry.standing != standing {
                    entry.standing = standing;
                    self.publish(&mut state);
                }
                return;
            }
            News::About(mut about) => {
                let me = self.secrets.get().keys.public().to_string();
                about.devices.iter_mut().for_each(|device| device.is_this = device.id == me);
                entry.about = Some(about);
                return self.publish(&mut state);
            }
            _ if !is_current => return,
            News::View(view) => {
                if !entry.pictures.is_empty() {
                    let mentioned = Mention::all(&view);
                    entry.pictures.retain(|mention, _| mentioned.contains(mention));
                }
                entry.view = Some(view.clone());
                Told::View(view)
            }
            News::Open(address) if address.starts_with("https://") || address.starts_with("http://") => Told::Open(address),
            News::Open(_) => return warn!("The home wanted to open something that isn't a web page"),
            News::Copy(text) => Told::Copy(text),
            News::Front => Told::Front,
            News::Alert => Told::Alert,
        };
        let _ = self.told.send(told);
    }

    fn use_home(&self, id: &str) -> Outcome<()> {
        let to = if id == "this" {
            self.host.as_ref().map(|_| Current::This).ok_or(say::NOT_A_HOME)?
        } else {
            let id = id.parse().map_err(|_| say::FORGOTTEN)?;
            self.lock().find(&id).map(|_| Current::Home(id)).ok_or(say::FORGOTTEN)?
        };
        self.go(to)
    }

    fn go(&self, to: Current) -> Outcome<()> {
        let id = if let Current::Home(id) = to { Some(id) } else { None };
        self.file.change(|file| file.current = id)?;
        self.change(|state| {
            if state.current == to {
                return;
            }
            if let Current::Home(before) = std::mem::replace(&mut state.current, to)
                && let Some(entry) = state.find_mut(&before)
            {
                (entry.view, entry.pictures) = (None, Default::default());
                let _ = entry.orders.send(Order::Sit { sits: false, latest: vec![] });
            }
            let latest = state.latest.clone();
            if let Some(entry) = id.and_then(|id| state.find_mut(&id)) {
                if matches!(entry.standing, Standing::Connected { .. }) {
                    entry.standing = Standing::Connecting;
                }
                let _ = entry.orders.send(Order::Sit { sits: true, latest });
            }
            if let Some(signed_in) = state.signed_in() {
                signed_in.asked.take_if(|asked| Some(asked.home) == id);
            }
        });
        Ok(())
    }

    async fn forget_home(&self, id: &str) -> Outcome<()> {
        let Ok(id) = id.parse::<HomeId>() else { return Ok(()) };
        self.give_up_move(id).await?;
        if self.lock().current == Current::Home(id) {
            self.go(if self.host.is_some() { Current::This } else { Current::Nowhere })?;
        }
        self.file.change(|file| file.homes.retain(|home| home.card.id != id))?;
        self.change(|state| state.homes.retain(|entry| entry.known.card.id != id));
        Ok(())
    }

    /// Tries to join, in place of the try before. How it goes is told in `joining`.
    fn join_home(&self, code: &str) {
        let ticket = code.parse::<Ticket>();
        let this = self.this.clone();
        self.change(|state| {
            state.offered = None;
            let number = state.next();
            let relay = state.relay_for_code().or_else(|| self.relay.clone());
            let (keys, me) = (self.secrets.get().keys, self.me());
            let is_typed = !code.trim().starts_with("guccibot:");
            let task = tokio::spawn(async move {
                let joined = match ticket {
                    Ok(ticket) => join(&keys, &me, &ticket, relay.as_ref()).await,
                    Err(error) => Err(error),
                };
                if let Some(homes) = this.upgrade() {
                    homes.end_joining(number, joined.map_err(|error| say::why_not_joined(&error, is_typed)));
                }
            });
            state.joining = Some(Try { number, joining: Joining::Asking, _task: Some(Task(task.abort_handle())) });
        });
    }

    fn end_joining(&self, number: u64, joined: Outcome<KnownHome>) {
        let ended = joined.and_then(|home| self.add(home));
        self.change(|state| {
            let joining = match ended {
                Ok(id) => Joining::Joined { id },
                Err(why) => Joining::Failed { why },
            };
            // The user may have begun another one.
            if let Some(last) = state.joining.as_mut().filter(|last| last.number == number) {
                last.joining = joining;
            }
        });
    }

    fn add(&self, home: KnownHome) -> Outcome<HomeId> {
        let id = home.card.id;
        if let Some(host) = self.host.as_ref().filter(|host| host.here().borrow().id == id) {
            // It let itself in.
            host.remove(&self.secrets.get().keys.public().to_string())?;
            return Err(say::THIS_COMPUTER.into());
        }
        self.file.change(|file| match file.homes.iter_mut().find(|known| known.card.id == id) {
            Some(known) => *known = home.clone(),
            None => file.homes.push(home.clone()),
        })?;
        self.change(|state| self.visit(state, home));
        Ok(id)
    }

    fn rename_here(&self, name: &str) -> Outcome<()> {
        self.host.as_ref().ok_or(say::NOT_A_HOME)?.rename(name)?;
        // They hear the new name when they're greeted again.
        self.change(|state| {
            let known: Vec<KnownHome> = state.homes.iter().map(|entry| entry.known.clone()).collect();
            known.into_iter().for_each(|home| self.visit(state, home));
        });
        Ok(())
    }

    // MARK: Commands

    async fn command(&self, name: &str, with: Value) -> Outcome {
        let text = |name: &str| with[name].as_str().ok_or(say::NOT_WHOLE);
        match name {
            "use_home" => self.use_home(text("id")?)?,
            "forget_home" => self.forget_home(text("id")?).await?,
            "look_at_move" => return self.look_at_move(&with).await,
            "move_bots" => self.move_bots(&with)?,
            "end_move" => self.end_move()?,
            "join_home" => self.join_home(text("code")?),
            "rename_here" => self.rename_here(text("name")?)?,
            "share_here" => {
                let on = with["on"].as_bool().ok_or(say::NOT_WHOLE)?;
                self.host.as_ref().ok_or(say::NOT_A_HOME)?.share(on).await?;
            }
            "send_code" => self.send_code(text("email")?).await?,
            "enter_code" => self.enter_code(text("code")?).await?,
            "cancel_sign_in" => self.cancel_sign_in(),
            "sign_out" => self.sign_out().await?,
            "delete_account" => self.delete_account().await?,
            "end_sign_in" => self.end_sign_in(text("id")?).await?,
            "drop_home" => self.drop_home(text("id")?).await?,
            "ask_home" => self.ask_home(text("id")?).await?,
            "cancel_ask" => self.cancel_ask(),
            _ => return Err(say::NOT_KNOWN.into()),
        }
        // So the page has what came of it when the command is done.
        self.change(|_| ());
        Ok(Value::Null)
    }

    /// What this computer or another home does as a home. `home` says which, and without it it's this computer, or the home
    /// in use where this device is none itself.
    async fn command_host(&self, name: &str, mut with: Value) -> Outcome {
        let which = match name {
            "add_home" => with["id"].as_str().map(String::from),
            "turn_down" | "block_ask" => Some(self.home_asked(with["id"].as_str().ok_or(say::NOT_WHOLE)?)?),
            _ => with["home"].as_str().map(String::from),
        };
        let here = self
            .host
            .as_ref()
            .filter(|host| which.as_deref().is_none_or(|which| which == "this" || which == host.here().borrow().id.to_string()));
        if name == "add_home" {
            let ticket = self.account()?.ticket().await;
            with = json!({"ticket": self.heed(ticket)?});
        }
        match here {
            Some(host) => host.command(name, with).await?,
            None => {
                let id = which.map(|which| which.parse::<HomeId>().map_err(|_| say::FORGOTTEN)).transpose()?;
                let id = id.or_else(|| self.lock().entry().map(|entry| entry.known.card.id)).ok_or(say::NO_HOME)?;
                match self.order(id, What::Ask(name.into(), with, false)).await? {
                    Reply::Json(answer) => answer,
                    Reply::Bytes(_) => return Err(say::FAILED.into()),
                }
            }
        };
        if name == "add_home" {
            self.look_at_account().await;
        }
        self.change(|_| ());
        Ok(Value::Null)
    }

    /// The home that someone asks to join.
    fn home_asked(&self, ask: &str) -> Outcome<String> {
        let state = self.lock();
        let asks = state.told["asks"].as_array().into_iter().flatten();
        let mut homes = asks.filter(|known| known["id"] == ask).filter_map(|known| known["home"].as_str());
        homes.next().map(String::from).ok_or_else(|| say::OLD_ASK.into())
    }

    // MARK: The home in use

    fn act(&self, at: Option<Value>, act: Value) -> BoxFuture<'static, Outcome> {
        let name = act["do"].as_str().unwrap_or_default();
        let gap = match way(name, &act) {
            Some(Way::Act(gap)) => gap,
            Some(Way::Voice) => return self.act_aloud(at, act),
            Some(Way::AtHome(why)) => return ready(Err(why.into())).boxed(),
            Some(_) => return ready(Err(say::NOT_FROM_HERE.into())).boxed(),
            None => return ready(Err(say::NOT_KNOWN.into())).boxed(),
        };
        if gap == Gap::Latest {
            let mut state = self.lock();
            state.latest.retain(|before| before["do"] != act["do"]);
            state.latest.push(act.clone());
            if state.entry().is_none() {
                return ready(Ok(Value::Null)).boxed();
            }
        }
        self.ask(at, What::Act(act, gap))
    }

    fn ask(&self, at: Option<Value>, what: What) -> BoxFuture<'static, Outcome> {
        let id = match self.home_in_use(at) {
            Ok(id) => id,
            Err(why) => return ready(Err(why)).boxed(),
        };
        let answer = self.order(id, what);
        async move {
            match answer.await? {
                Reply::Json(answer) => Ok(answer),
                Reply::Bytes(_) => Err(say::FAILED.into()),
            }
        }
        .boxed()
    }

    fn act_aloud(&self, at: Option<Value>, act: Value) -> BoxFuture<'static, Outcome> {
        match self.home_in_use(at) {
            Ok(id) => self.send(id, |answer| Order::Talk { act, answer }).boxed(),
            Err(why) => ready(Err(why)).boxed(),
        }
    }

    /// Whoever asks sends it to this one then, wherever the user goes meanwhile.
    fn home_in_use(&self, at: Option<Value>) -> Outcome<HomeId> {
        let current = self.lock().current;
        if at.is_some_and(|at| at != json!(current)) {
            return Err(say::ELSEWHERE.into());
        }
        match current {
            Current::Home(id) => Ok(id),
            Current::This => Err(say::LIVE_HERE.into()),
            Current::Nowhere => Err(say::NO_HOME.into()),
        }
    }

    fn order(&self, home: HomeId, what: What) -> impl Future<Output = Outcome<Reply>> + Send + use<> {
        self.send(home, |answer| Order::Do { what, answer })
    }

    /// Gives it to the visit right away, so that things stay in their order.
    fn send<T: Send, F: FnOnce(oneshot::Sender<Outcome<T>>) -> Order>(
        &self, home: HomeId, order: F,
    ) -> impl Future<Output = Outcome<T>> + Send + use<T, F> {
        let (answer, answered) = oneshot::channel();
        let is_known = self.lock().find(&home).is_some_and(|entry| entry.orders.send(order(answer)).is_ok());
        async move {
            if !is_known {
                return Err(say::FORGOTTEN.into());
            }
            // The visit ends when the home is forgotten or joined again.
            answered.await.unwrap_or_else(|_| Err(say::FAILED.into()))
        }
    }

    async fn bytes(&self, what: &str, id: &str) -> Outcome<Picture> {
        if way(what, &Value::Null) != Some(Way::Bytes) {
            return Err(say::NOT_KNOWN.into());
        }
        let find = |view: &Value| Mention::all(view).into_iter().find(|mention| (&*mention.what, &*mention.id) == (what, id));
        let (home, before) = {
            let state = self.lock();
            let entry = state.entry().ok_or(say::NO_HOME)?;
            let mention = entry.view.as_ref().and_then(|view| find(view));
            if let Some(picture) = mention.as_ref().and_then(|mention| entry.pictures.get(mention)) {
                return Ok(picture.clone());
            }
            (entry.known.card.id, mention)
        };
        let _one = self.fetching.acquire().await.map_err(|_| say::FAILED)?;
        let picture = match self.order(home, What::Ask(what.into(), json!({"id": id}), true)).await? {
            Reply::Bytes(picture) if picture.kind.starts_with("image/") => picture,
            _ => return Err(say::PICTURE_GONE.into()),
        };
        let mut state = self.lock();
        if let Some(entry) = state.find_mut(&home)
            && let Some(mention) = entry.view.as_ref().and_then(|view| find(view))
            && before.as_ref() == Some(&mention)
        {
            entry.pictures.insert(mention, picture.clone());
        }
        Ok(picture)
    }
}

/// Which home this is for. The home itself has no use for that.
fn take_at(with: &mut Value) -> Option<Value> {
    with.as_object_mut()?.remove("at")
}

/// A number for this visit, so the home can tell it from the one before.
fn run() -> u64 {
    getrandom::u64().expect("the system has random numbers")
}

async fn follow_host(homes: Weak<Inside>, host: Host) {
    let mut here = host.here();
    while here.changed().await.is_ok() {
        let Some(homes) = homes.upgrade() else { return };
        homes.change(|_| ());
    }
}
