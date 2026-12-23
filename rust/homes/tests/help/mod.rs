//! What the tests share: made-up bots, a home that has them, and devices.
#![allow(dead_code, reason = "each test file uses a part of it")]

#[path = "../../../link/tests/help/mod.rs"]
pub mod network;

use std::{
    collections::{BTreeMap, HashMap},
    panic::AssertUnwindSafe,
    sync::{Arc, Mutex},
    time::Duration,
};

use futures_util::{
    FutureExt,
    future::{BoxFuture, ready},
};
use guccibot_homes::{
    link::{Listen, Relay},
    *,
};
#[allow(unused_imports, reason = "each test file uses a part of it")]
pub use network::{Mood, SOON, Wire, free_address, on_loopback, soon, within};
use serde_json::{Value, json};
use tokio::sync::watch;

pub const TOO_MUCH: &str = "That’s too much at once. Wait a moment and try again.";

// MARK: Bots

/// Bots that do as the tests need. They remember everything that was done.
#[derive(Clone, Default)]
pub struct Bots(Arc<Known>);

#[derive(Default)]
struct Known {
    all: Mutex<All>,
    /// What waits for the test goes on once this is true.
    gate: watch::Sender<bool>,
}

#[derive(Default)]
struct All {
    /// What every device sees.
    shown: BTreeMap<String, Value>,
    /// What only one device sees.
    seats: HashMap<String, BTreeMap<String, Value>>,
    tells: HashMap<String, Tell>,
    /// Who did what, in order.
    done: Vec<(String, Value)>,
    pictures: HashMap<(String, String), Picture>,
    /// Every view that a device could have got.
    views: Vec<Value>,
    /// The devices that joined, as the bots know them.
    joined: Vec<String>,
    /// The talk with each device.
    talks: HashMap<String, Spoken>,
    is_mute: bool,
}

impl Bots {
    pub fn new() -> Self {
        let bots = Self::default();
        bots.show("bots", json!(["max", "ada"]));
        bots
    }

    /// Changes what everyone sees.
    pub fn show(&self, name: &str, value: Value) {
        self.0.all.lock().unwrap().shown.insert(name.into(), value);
        self.tell(&Change::View);
    }

    pub fn hide(&self, name: &str) {
        self.0.all.lock().unwrap().shown.remove(name);
        self.tell(&Change::View);
    }

    /// Tells every device that ever sat here.
    pub fn tell(&self, change: &Change) {
        let tells: Vec<Tell> = self.0.all.lock().unwrap().tells.values().cloned().collect();
        tells.iter().for_each(|tell| tell(change.clone()));
    }

    pub fn give(&self, what: &str, id: &str, data: &[u8]) {
        let picture = Picture { kind: "image/png".into(), data: data.into() };
        self.0.all.lock().unwrap().pictures.insert((what.into(), id.into()), picture);
    }

    pub fn open_gate(&self) {
        self.0.gate.send_replace(true);
    }

    fn opened(&self) -> impl Future<Output = ()> + Send + use<> {
        let mut gate = self.0.gate.subscribe();
        async move { _ = gate.wait_for(|is_open| *is_open).await }
    }

    pub fn done(&self) -> Vec<Value> {
        self.0.all.lock().unwrap().done.iter().map(|(_, what)| what.clone()).collect()
    }

    /// How often it was asked for, or done.
    pub fn count(&self, what: &str) -> usize {
        self.done().iter().filter(|done| done["ask"] == what || done["do"] == what || done["bytes"] == what).count()
    }

    pub fn views(&self) -> Vec<Value> {
        self.0.all.lock().unwrap().views.clone()
    }

    pub fn joined(&self) -> Vec<String> {
        self.0.all.lock().unwrap().joined.clone()
    }

    /// Whether anyone sits there, by how many devices are told of changes.
    pub fn who(&self) -> Vec<String> {
        self.0.all.lock().unwrap().tells.keys().cloned().collect()
    }

    pub async fn until_done(&self, what: &str, times: usize) {
        eventually(|| self.count(what) >= times).await;
    }

    /// Nobody can talk with these bots.
    pub fn mute(&self) {
        self.0.all.lock().unwrap().is_mute = true;
    }

    pub fn has_talk(&self) -> bool {
        !self.0.all.lock().unwrap().talks.is_empty()
    }

    /// The talk with the only device there is.
    pub fn talk(&self) -> Spoken {
        let all = self.0.all.lock().unwrap();
        assert_eq!(all.talks.len(), 1);
        all.talks.values().next().unwrap().clone()
    }
}

pub async fn eventually(is_it: impl Fn() -> bool) {
    within(SOON, async {
        while !is_it() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
}

impl Engine for Bots {
    fn sit(&self, device: &str, tell: Tell) -> Box<dyn Seat> {
        self.0.all.lock().unwrap().tells.insert(device.into(), tell);
        Box::new(Sitting { bots: self.clone(), device: device.into() })
    }

    fn keep_only(&self, devices: &[String]) {
        self.0.all.lock().unwrap().joined = devices.to_vec();
    }
}

struct Sitting {
    bots: Bots,
    device: String,
}

impl Sitting {
    fn note(&self, what: Value) {
        self.bots.0.all.lock().unwrap().done.push((self.device.clone(), what));
    }

    fn mine(&self, name: &str, value: Value) {
        let mut all = self.bots.0.all.lock().unwrap();
        all.seats.entry(self.device.clone()).or_default().insert(name.into(), value);
        let tell = all.tells.get(&self.device).cloned();
        drop(all);
        if let Some(tell) = tell {
            tell(Change::View);
        }
    }
}

impl Drop for Sitting {
    fn drop(&mut self) {
        self.bots.0.all.lock().unwrap().tells.remove(&self.device);
    }
}

impl Seat for Sitting {
    fn view(&self) -> Value {
        let mut all = self.bots.0.all.lock().unwrap();
        let mut view = all.shown.clone();
        view.extend(all.seats.get(&self.device).cloned().unwrap_or_default());
        let view = json!(view);
        all.views.push(view.clone());
        view
    }

    fn act(&self, act: Value) -> BoxFuture<'static, Outcome<()>> {
        self.note(act.clone());
        match act["do"].as_str().unwrap() {
            "type" => self.mine("draft", act["text"].clone()),
            "submit" => self.bots.show("said", act["text"].clone()),
            "delete" => return ready(Err("Max can’t be deleted now.".into())).boxed(),
            // It takes until the test lets it.
            "resumeQueue" => return self.bots.opened().map(Ok).boxed(),
            "look" if act["isSlow"] == true => return self.bots.opened().map(Ok).boxed(),
            _ => {}
        }
        ready(Ok(())).boxed()
    }

    fn ask(&self, what: &str, with: Value) -> BoxFuture<'static, Outcome> {
        self.note(json!({"ask": what, "with": with}));
        match what {
            "bot_notes" => ready(Ok(json!({"of": with["bot"], "notes": ["Likes tea"]}))).boxed(),
            "vault_names" => ready(Err("The secrets can’t be read.".into())).boxed(),
            // These two wait for the test: one only reads, and the other changes something.
            "usage" | "save_secret" => self.bots.opened().map(|()| Ok(json!("done"))).boxed(),
            "round_skills" => async { panic!("this one is broken") }.boxed(),
            _ => ready(Ok(Value::Null)).boxed(),
        }
    }

    fn bytes(&self, what: &str, id: &str) -> Option<Picture> {
        self.note(json!({"bytes": what, "id": id}));
        self.bots.0.all.lock().unwrap().pictures.get(&(what.into(), id.into())).cloned()
    }

    fn take(&self, what: &str, with: Value, file: File) -> BoxFuture<'static, Outcome> {
        self.note(json!({"ask": what, "with": with, "name": file.name, "size": file.data.len()}));
        let picture = Picture { kind: "image/png".into(), data: file.data };
        self.bots.0.all.lock().unwrap().pictures.insert(("image".into(), file.name.clone()), picture);
        self.mine("images", json!([{"id": file.name}]));
        ready(Ok(json!(file.name))).boxed()
    }

    fn speech(&self, say: Say) -> Option<Hears> {
        let mut all = self.bots.0.all.lock().unwrap();
        if all.is_mute {
            return None;
        }
        let spoken = all.talks.entry(self.device.clone()).or_default().clone();
        let ear = spoken.begin(say);
        Some(Box::new(move |word| {
            let fits = word != TOO_MANY_WORDS;
            ear.hear(word);
            fits
        }))
    }
}

// MARK: Talking

/// A seat has no room for this.
pub const TOO_MANY_WORDS: &str = "too many words";

/// One side of the talks that a device and its seat have. It remembers all that it heard, with "begins" and "ends" around
/// each talk.
#[derive(Clone, Default)]
pub struct Spoken(Arc<Mutex<(Vec<Value>, Option<Say>)>>);

impl Spoken {
    fn begin(&self, say: Say) -> Ear {
        let mut inside = self.0.lock().unwrap();
        inside.0.push(json!("begins"));
        inside.1 = Some(say);
        Ear(self.clone())
    }

    fn note(&self, word: Value) {
        self.0.lock().unwrap().0.push(word);
    }

    pub fn say(&self, word: Value) {
        let say = self.0.lock().unwrap().1.clone().expect("a talk began");
        say(word);
    }

    pub fn heard(&self) -> Vec<Value> {
        self.0.lock().unwrap().0.clone()
    }

    /// Waits until it heard exactly these.
    pub async fn until(&self, all: &Value) {
        let is_it = async { eventually(|| json!(self.heard()) == *all).await };
        assert!(AssertUnwindSafe(is_it).catch_unwind().await.is_ok(), "still {:?}", self.heard());
    }
}

struct Ear(Spoken);

impl Ear {
    fn hear(&self, word: Value) {
        self.0.note(word);
    }
}

impl Drop for Ear {
    fn drop(&mut self) {
        self.0.note(json!("ends"));
    }
}

impl Sound for Spoken {
    fn begin(&self, say: Say) -> Box<dyn Talk> {
        Box::new(Spoken::begin(self, say))
    }
}

impl Talk for Ear {
    fn hear(&self, word: Value) {
        Ear::hear(self, word);
    }

    /// Does it here, and tells the home then.
    fn act(&self, act: Value) -> Outcome<()> {
        self.0.note(act.clone());
        self.0.say(json!({"did": act["do"]}));
        Ok(())
    }
}

// MARK: A home

type Saved<T> = Arc<Mutex<T>>;

fn save<T: Clone + Send + 'static>(to: &Saved<T>) -> Save<T> {
    let to = to.clone();
    Box::new(move |now| {
        *to.lock().unwrap() = now.clone();
        Ok(())
    })
}

pub struct TestHost {
    pub host: Host,
    pub bots: Bots,
    pub file: Saved<HostFile>,
    pub secrets: Saved<HostSecrets>,
}

impl TestHost {
    pub async fn start(listen: Listen, relay: Option<Relay>) -> Self {
        let file = HostFile { is_shared: true, ..Default::default() };
        Self::again(Bots::new(), file, HostSecrets::default(), listen, relay).await
    }

    pub async fn again(bots: Bots, file: HostFile, secrets: HostSecrets, listen: Listen, relay: Option<Relay>) -> Self {
        network::log();
        let (file, secrets) = (Saved::new(Mutex::new(file)), Saved::new(Mutex::new(secrets)));
        let setup = HostSetup {
            engine: Arc::new(bots.clone()),
            name: "Mac mini".into(),
            relay,
            listen,
            file: file.lock().unwrap().clone(),
            secrets: secrets.lock().unwrap().clone(),
            save_file: save(&file),
            save_secrets: save(&secrets),
        };
        Self { host: Host::start(setup).await, bots, file, secrets }
    }

    /// The home as it is after it started anew, with nothing but what it saved. The bots are the same ones.
    pub async fn restart(self, listen: Listen) -> Self {
        let (file, secrets) = (self.file.lock().unwrap().clone(), self.secrets.lock().unwrap().clone());
        let bots = self.bots.clone();
        drop(self);
        Self::again(bots, file, secrets, listen, None).await
    }

    pub fn id(&self) -> String {
        self.host.here().borrow().id.to_string()
    }

    pub async fn link(&self) -> String {
        self.host.invite().await.unwrap().link
    }
}

// MARK: A device

pub struct TestHomes {
    pub homes: Homes,
    pub file: Saved<HomesFile>,
    pub secrets: Saved<HomesSecrets>,
    /// All that the app was told, in order.
    pub told: Saved<Vec<Told>>,
    count: watch::Receiver<usize>,
}

impl TestHomes {
    pub fn start(name: &str) -> Self {
        Self::with(name, None, None, HomesFile::default(), HomesSecrets::default())
    }

    pub fn with(name: &str, host: Option<Host>, relay: Option<Relay>, file: HomesFile, secrets: HomesSecrets) -> Self {
        Self::all_with(name, host, relay, None, file, secrets)
    }

    /// A device that can hear and speak.
    pub fn with_sound(name: &str, sound: impl Sound) -> Self {
        Self::all_with(name, None, None, Some(Arc::new(sound)), HomesFile::default(), HomesSecrets::default())
    }

    fn all_with(
        name: &str, host: Option<Host>, relay: Option<Relay>, sound: Option<Arc<dyn Sound>>, file: HomesFile,
        secrets: HomesSecrets,
    ) -> Self {
        let (file, secrets) = (Saved::new(Mutex::new(file)), Saved::new(Mutex::new(secrets)));
        let told = Saved::<Vec<Told>>::default();
        let (counted, count) = watch::channel(0);
        let all = told.clone();
        let setup = HomesSetup {
            name: name.into(),
            app: "0.9.9".into(),
            relay,
            host,
            sound,
            file: file.lock().unwrap().clone(),
            secrets: secrets.lock().unwrap().clone(),
            save_file: save(&file),
            save_secrets: save(&secrets),
            tell: Box::new(move |told| {
                all.lock().unwrap().push(told);
                counted.send_modify(|count| *count += 1);
            }),
        };
        Self { homes: Homes::start(setup), file, secrets, told, count }
    }

    /// The device after its app started anew.
    pub fn restart(self) -> Self {
        let (file, secrets) = (self.file.lock().unwrap().clone(), self.secrets.lock().unwrap().clone());
        drop(self);
        Self::with("Test PC", None, None, file, secrets)
    }

    pub async fn joined(name: &str, host: &TestHost) -> Self {
        let device = Self::start(name);
        device.join(host).await;
        device
    }

    /// Joins with the link, goes there and waits until it's connected.
    pub async fn join(&self, host: &TestHost) {
        self.done("join_home", json!({"code": host.link().await})).await;
        self.until(|homes| homes["joining"]["is"] == "joined").await;
        self.done("use_home", json!({"id": host.id()})).await;
        self.until_connected().await;
    }

    pub async fn command(&self, name: &str, with: Value) -> Outcome {
        within(SOON * 2, self.homes.command(name, with)).await
    }

    pub async fn done(&self, name: &str, with: Value) -> Value {
        self.command(name, with).await.unwrap_or_else(|why| panic!("{name}: {why}"))
    }

    pub async fn act(&self, act: Value) -> Outcome {
        self.command("act", json!({"act": act})).await
    }

    pub fn state(&self) -> Value {
        self.homes.state()
    }

    /// The first home in the list.
    pub fn standing(&self) -> Value {
        self.state()["list"][0]["standing"].clone()
    }

    /// Waits until the page is told of homes like this.
    pub async fn until(&self, is_it: impl Fn(&Value) -> bool) -> Value {
        self.within(SOON * 2, is_it).await
    }

    pub async fn within(&self, limit: Duration, is_it: impl Fn(&Value) -> bool) -> Value {
        let mut count = self.count.clone();
        let mut last = Value::Null;
        let found = count.wait_for(|_| {
            last = self.last_told();
            // Otherwise there's more to hear.
            last == self.state() && is_it(&last)
        });
        let is_found = tokio::time::timeout(limit, found).await.is_ok();
        assert!(is_found, "still {last:#}");
        last
    }

    fn last_told(&self) -> Value {
        let told = self.told.lock().unwrap();
        let homes = told.iter().rev().find_map(|told| if let Told::Homes(homes) = told { Some(homes.clone()) } else { None });
        homes.unwrap_or_else(|| json!({"list": []}))
    }

    pub async fn until_connected(&self) {
        self.until(|homes| {
            let current = homes["list"].as_array().unwrap().iter().find(|home| home["id"] == homes["current"]);
            current.is_some_and(|home| home["standing"]["is"] == "connected")
        })
        .await;
    }

    pub async fn until_standing(&self, is: &str) -> Value {
        self.until(|homes| homes["list"][0]["standing"]["is"] == is).await
    }

    /// Waits until what the user wants doesn't go to the home any more. The page can hear a moment before that that it's gone.
    pub async fn until_out_of_reach(&self) {
        let why = Err("Can’t reach Mac mini now, so nothing was changed. Try again when it’s back.".into());
        let stop = || self.homes.command("act", json!({"act": {"do": "stop"}}));
        within(SOON, async { while tokio::time::timeout(Duration::from_millis(100), stop()).await != Ok(why.clone()) {} }).await;
    }

    pub async fn until_view(&self, is_it: impl Fn(&Value) -> bool) -> Arc<Value> {
        let mut count = self.count.clone();
        let is_it = |_: &usize| self.homes.view().is_some_and(|view| is_it(&view));
        let found = tokio::time::timeout(SOON * 2, count.wait_for(is_it)).await;
        assert!(found.is_ok(), "still {:?}", self.homes.view());
        self.homes.view().unwrap()
    }

    pub async fn until_told(&self, what: &Told) {
        let mut count = self.count.clone();
        let is_it = |_: &usize| self.told.lock().unwrap().contains(what);
        assert!(tokio::time::timeout(SOON, count.wait_for(is_it)).await.is_ok(), "never told {what:?}");
    }

    pub fn views(&self) -> Vec<Arc<Value>> {
        let told = self.told.lock().unwrap();
        told.iter().filter_map(|told| if let Told::View(view) = told { Some(view.clone()) } else { None }).collect()
    }
}
