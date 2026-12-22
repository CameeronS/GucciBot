use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

use jiff::Timestamp;
use log::{debug, info, warn};
use serde::{Deserialize, Serialize};
use tokio::{
    net::TcpListener,
    sync::{Mutex as AsyncMutex, Semaphore, mpsc, watch},
    task::JoinSet,
    time::{Instant, sleep, sleep_until},
};

use crate::{
    Code, Error, Link, Result, Ticket,
    about::{Card, Me, Platform, tidy},
    code::is_near,
    device::{Pause, WANTS_LINK, WANTS_TO_JOIN, within},
    keys::{Keys, PublicKey},
    link::{self, Cord, Cut, Kind, Line, REMOVED, Route},
    noise::{Handshake, Pake, Side},
    pipe::Pipe,
    relay::{self, Left, Relay},
};

const CODE_LASTS: Duration = Duration::from_secs(5 * 60);
const MOST_TRIES: u8 = 5;
/// From the first byte until both sides know each other.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// How many may be in the middle of one. The rest is turned away, so strangers can't fill the memory.
const MOST_HANDSHAKES: usize = 64;
const LOOK_AT_ADDRESSES: Duration = Duration::from_secs(15);
/// Another home with our key took our place at the relay, such as a copy of this computer. Taking turns helps nobody.
const REPLACED_PAUSE: Duration = Duration::from_secs(5 * 60);
/// So many removed devices are told that they were, rather than that nobody's there. Each one makes it take a little
/// longer to recognize a stranger.
const MOST_REMOVED: usize = 32;

/// A device that the home let in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Guest {
    pub id: PublicKey,
    pub name: String,
    pub platform: Platform,
    pub last_seen: Timestamp,
}

/// What a home has to remember. The holder saves it whenever it changes, and gives it back at the next start.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HomeRecord {
    pub devices: Vec<Guest>,
    /// So they can be told.
    pub removed: Vec<PublicKey>,
    /// Picked at random at the first start. Without a relay, it's how devices find the home after a restart.
    pub port: Option<u16>,
}

/// Where the home takes links besides the relay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Listen {
    /// On every network this computer is in.
    Network,
    /// At one address only. Devices are told `told` instead, for a container or a VM whose port is forwarded.
    At {
        address: SocketAddr,
        told: Vec<SocketAddr>,
    },
    Off,
}

/// Keeps the record somewhere lasting, or says why it couldn't.
pub type SaveHome = Box<dyn Fn(&HomeRecord) -> Result<(), String> + Send + Sync>;

pub struct HomeSetup {
    pub keys: Keys,
    pub name: String,
    pub record: HomeRecord,
    /// Usually [`Relay::standard`].
    pub relay: Option<Relay>,
    pub listen: Listen,
    /// Called while the home is locked, so it may not call the home.
    pub save: SaveHome,
}

/// This home as the page shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Here {
    pub name: String,
    pub problem: Option<String>,
    pub invite: Option<Invite>,
    pub devices: Vec<Seen>,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct Invite {
    pub code: String,
    /// An SVG of [`link`](Self::link).
    pub qr: String,
    #[serde(skip)]
    pub link: String,
    pub until: Timestamp,
}

/// Leaves out the code, which lets anyone in.
impl std::fmt::Debug for Invite {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("Invite").field("until", &self.until).finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Seen {
    #[serde(flatten)]
    pub device: Guest,
    pub is_on: bool,
}

/// This computer as a home: it takes links from the devices it let in. Cheap to clone. [`stop`](Self::stop) ends every
/// link, and so does dropping the last one.
#[derive(Clone)]
pub struct Home {
    inside: Arc<Inside>,
    links: Arc<AsyncMutex<mpsc::UnboundedReceiver<Link>>>,
    running: Arc<Running>,
}

struct Running {
    inside: Arc<Inside>,
    tasks: Mutex<JoinSet<()>>,
}

impl Running {
    fn stop(&self) {
        self.tasks.lock().unwrap().abort_all();
        self.inside.change(|state| {
            // With it, no more links come.
            state.links = None;
            state.invite = None;
            state.here.clear();
        });
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Inside {
    keys: Keys,
    relay: Option<Relay>,
    save: SaveHome,
    state: Mutex<State>,
    here: watch::Sender<Here>,
    handshakes: Arc<Semaphore>,
    woken: watch::Sender<u64>,
}

struct State {
    name: String,
    /// Nothing once the home stopped.
    links: Option<mpsc::UnboundedSender<Link>>,
    record: HomeRecord,
    addresses: Vec<SocketAddr>,
    /// The devices that are here now, with a number, as one can come back before we notice that it left.
    here: HashMap<PublicKey, (u64, Cord)>,
    /// For every device that was here since the start.
    cuts: HashMap<PublicKey, Cut>,
    last_number: u64,
    invite: Option<Open>,
    listener_problem: Option<String>,
    relay_problem: Option<String>,
}

/// The code that's shown now.
struct Open {
    code: Code,
    shown: Invite,
    /// The clock can be set, and this one stops while a computer sleeps, so whichever is first ends the code.
    ends: Instant,
    tries: u8,
    /// Goes with the code, and then its room at the relay does too.
    _stay: watch::Sender<()>,
}

impl Open {
    fn is_over(&self) -> bool {
        Instant::now() >= self.ends || Timestamp::now() >= self.shown.until
    }
}

impl Home {
    pub async fn start(setup: HomeSetup) -> Self {
        let HomeSetup { keys, name, record, relay, listen, save } = setup;
        let (links, to_take) = mpsc::unbounded_channel();
        let state = State {
            name: tidy(&name),
            links: Some(links),
            record,
            addresses: vec![],
            here: HashMap::new(),
            cuts: HashMap::new(),
            last_number: 0,
            invite: None,
            listener_problem: None,
            relay_problem: relay
                .is_none()
                .then(|| "There's no relay yet, so devices only find this computer on its own network.".into()),
        };
        let inside = Arc::new(Inside {
            here: watch::Sender::new(state.here()),
            keys,
            relay,
            save,
            state: Mutex::new(state),
            handshakes: Arc::new(Semaphore::new(MOST_HANDSHAKES)),
            woken: watch::Sender::new(0),
        });
        let mut tasks = JoinSet::new();
        if let Some(listener) = inside.listen(&listen).await {
            tasks.spawn(accept(inside.clone(), listener));
            if listen == Listen::Network {
                tasks.spawn(watch_addresses(inside.clone()));
            }
        }
        if let Some(relay) = inside.relay.clone() {
            tasks.spawn(stay_at_relay(inside.clone(), relay));
        }
        inside.change(|_| ());
        let running = Running { inside: inside.clone(), tasks: Mutex::new(tasks) };
        Self { inside, links: Arc::new(AsyncMutex::new(to_take)), running: Arc::new(running) }
    }

    /// Isn't a home anymore: hangs up on every device, after what was sent, and takes no more of them.
    pub fn stop(&self) {
        self.running.stop();
    }

    /// The next link from a device, or nothing after [`stop`](Self::stop). A device that comes back before we noticed
    /// that it left has two for a moment.
    pub async fn next(&self) -> Option<Link> {
        self.links.lock().await.recv().await
    }

    /// How things stand, now and whenever it changes.
    pub fn here(&self) -> watch::Receiver<Here> {
        self.inside.here.subscribe()
    }

    /// Shows a code for one more device, in place of the one before. It's good once, for 5 minutes and 5 tries.
    pub async fn invite(&self) -> Result<Invite> {
        self.cancel_invite();
        let (stay, stays) = watch::channel(());
        let (code, hub) = self.find_room().await?;
        let until = Timestamp::now() + CODE_LASTS;
        let ends = Instant::now() + CODE_LASTS;
        let invite = self.inside.change(|state| {
            // The home may have stopped meanwhile.
            state.links.as_ref().ok_or(Error::Ended)?;
            let ticket = Ticket::new(code.clone(), self.inside.relay.clone(), &state.addresses);
            let shown = Invite { code: code.to_string(), qr: ticket.qr(), link: ticket.link(), until };
            state.invite = Some(Open { code: code.clone(), shown: shown.clone(), ends, tries: 0, _stay: stay });
            Ok(shown)
        })?;
        tokio::spawn(keep_invite(self.inside.clone(), hub, code, ends, stays));
        Ok(invite)
    }

    /// A code whose room is free. Without the relay it can still be scanned, as long as devices can reach us directly.
    async fn find_room(&self) -> Result<(Code, Option<relay::Hub>)> {
        let can_scan = !self.inside.state().addresses.is_empty();
        let Some(relay) = &self.inside.relay else {
            return if can_scan { Ok((Code::new(), None)) } else { Err(Error::NoRelay) };
        };
        for _ in 0..4 {
            let code = Code::new();
            match relay::in_room(relay, code.room()).await {
                Ok(Some(hub)) => return Ok((code, Some(hub))),
                Ok(None) => {}
                Err(_) if can_scan => return Ok((code, None)),
                Err(error) => return Err(error),
            }
        }
        Err(Error::RelayUnreachable)
    }

    pub fn cancel_invite(&self) {
        self.inside.change(|state| state.invite = None);
    }

    /// The device can't come back, and nothing it sent is received anymore once this returns. That also holds when
    /// saving failed, but only until the next start.
    pub fn remove(&self, id: &PublicKey) -> Result<()> {
        self.inside.change(|state| {
            let count = state.record.devices.len();
            state.record.devices.retain(|device| device.id != *id);
            if state.record.devices.len() == count {
                return Ok(());
            }
            state.record.removed.push(*id);
            let too_many = state.record.removed.len().saturating_sub(MOST_REMOVED);
            state.record.removed.drain(..too_many);
            if let Some(cut) = state.cuts.remove(id) {
                cut.set();
            }
            if let Some((_, cord)) = state.here.remove(id) {
                cord.look();
            }
            (self.inside.save)(&state.record).map_err(Error::NotSaved)
        })
    }

    pub fn rename(&self, name: &str) {
        self.inside.change(|state| state.name = tidy(name));
        self.inside.tell_devices();
    }

    /// Call it when the computer woke up or the network changed.
    pub fn wake(&self) {
        self.inside.woken.send_modify(|times| *times += 1);
    }
}

impl State {
    fn here(&self) -> Here {
        let devices = self.record.devices.iter();
        let devices = devices.map(|device| Seen { is_on: self.here.contains_key(&device.id), device: device.clone() });
        Here {
            name: self.name.clone(),
            problem: self.listener_problem.clone().or(self.relay_problem.clone()),
            invite: self.invite.as_ref().map(|open| open.shown.clone()),
            devices: devices.collect(),
        }
    }
}

impl Inside {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// Changes something, and tells whoever watches when it shows.
    fn change<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let mut state = self.state();
        let result = change(&mut state);
        let here = state.here();
        self.here.send_if_modified(|before| {
            let is_new = *before != here;
            *before = here;
            is_new
        });
        result
    }

    fn save(&self, record: &HomeRecord) {
        if let Err(why) = (self.save)(record) {
            warn!("Couldn't save the home's devices: {why}");
        }
    }

    fn card(&self, state: &State) -> Vec<u8> {
        let (id, relay) = (self.keys.home_id(), self.relay.clone());
        let card = Card { id, name: state.name.clone(), platform: Platform::here(), relay, addresses: state.addresses.clone() };
        card.to_json()
    }

    fn tell_devices(&self) {
        let state = self.state();
        let card = self.card(&state);
        for (_, cord) in state.here.values() {
            cord.tell(card.clone());
        }
    }

    async fn listen(&self, listen: &Listen) -> Option<TcpListener> {
        let before = self.state().record.port;
        let (ip, ports) = match listen {
            Listen::Off => return None,
            Listen::Network => (IpAddr::from(Ipv4Addr::UNSPECIFIED), [before, Some(0)]),
            Listen::At { address, .. } if address.port() == 0 => (address.ip(), [before, Some(0)]),
            Listen::At { address, .. } => (address.ip(), [Some(address.port()), None]),
        };
        for port in ports.into_iter().flatten() {
            let Some(listener) = bind(SocketAddr::new(ip, port)).await else { continue };
            let Ok(address) = listener.local_addr() else { continue };
            self.change(|state| {
                state.addresses = match listen {
                    Listen::At { told, .. } if !told.is_empty() => told.clone(),
                    Listen::At { .. } => vec![address],
                    _ => near_addresses(address.port()),
                };
                if state.record.port != Some(address.port()) {
                    state.record.port = Some(address.port());
                    self.save(&state.record);
                }
            });
            return Some(listener);
        }
        let problem = "Devices on this network can't connect directly, because no port is free.";
        self.change(|state| state.listener_problem = Some(problem.into()));
        None
    }

    /// Whoever it is has a few seconds to say something only a device of ours, or someone with the code, can say. Anyone
    /// else is hung up on without a word.
    async fn meet(self: Arc<Self>, mut pipe: Pipe, route: Route) {
        let Ok(_handshake) = self.handshakes.clone().try_acquire_owned() else { return };
        let met = async {
            let message = pipe.next().await?;
            match message.split_first() {
                Some((&WANTS_LINK, message)) => self.greet(pipe, message, route).await,
                Some((&WANTS_TO_JOIN, message)) => self.welcome(pipe, message).await,
                _ => Err(Error::Ended),
            }
        };
        if let Err(error) = within(HANDSHAKE_TIMEOUT, met).await {
            debug!("Someone didn't get in: {error:?}");
        }
    }

    async fn greet(self: &Arc<Self>, pipe: Pipe, message: &[u8], route: Route) -> Result<()> {
        let mut handshake = self.recognize(message).ok_or(Error::Ended)?;
        pipe.send(handshake.write(&[])?)?;
        let (who, cipher) = handshake.finish()?;
        let mut line = Line { pipe, cipher, who, route };
        // A device tries several ways, and says this on the one it takes. Someone who repeats a recorded greeting can't.
        let (Kind::Begin, me) = line.hear().await? else { return Err(Error::Ended) };
        self.let_go_on(line, Me::from_json(&me)?)
    }

    /// The handshake with the one device whose key fits. The device doesn't say who it is, as others may listen.
    fn recognize(&self, message: &[u8]) -> Option<Handshake> {
        let known: Vec<PublicKey> = {
            let state = self.state();
            state.record.devices.iter().map(|device| device.id).chain(state.record.removed.iter().copied()).collect()
        };
        known.iter().find_map(|device| {
            let mut handshake = Handshake::link(&self.keys, device, Side::Home).ok()?;
            handshake.read(message).ok().map(|_| handshake)
        })
    }

    fn let_go_on(self: &Arc<Self>, mut line: Line, me: Me) -> Result<()> {
        let (who, route) = (line.who, line.route);
        let (cards, _) = mpsc::unbounded_channel();
        let (number, end) = self.change(|state| {
            let links = state.links.clone().ok_or(Error::Ended)?;
            // It may have been removed since the handshake began.
            let Some(device) = state.record.devices.iter_mut().find(|device| device.id == who) else {
                line.say(Kind::Bye, REMOVED)?;
                return Err(Error::Removed);
            };
            (device.name, device.platform, device.last_seen) = (me.name, me.platform, Timestamp::now());
            self.save(&state.record);
            line.say(Kind::Card, &self.card(state))?;
            let (link, cord, end) = link::open(line, cards, state.cuts.entry(who).or_default().clone());
            debug!("A device connected: {route:?}.");
            state.last_number += 1;
            // The cord of its link before goes, so that one ends too.
            state.here.insert(who, (state.last_number, cord));
            let _ = links.send(link);
            Ok((state.last_number, end))
        })?;
        let inside = self.clone();
        tokio::spawn(async move {
            let _ = end.await;
            inside.change(|state| {
                if state.here.get(&who).is_none_or(|(latest, _)| *latest != number) {
                    return;
                }
                state.here.remove(&who);
                if let Some(device) = state.record.devices.iter_mut().find(|device| device.id == who) {
                    device.last_seen = Timestamp::now();
                }
                inside.save(&state.record);
            });
        });
        Ok(())
    }

    // MARK: Joining

    async fn welcome(&self, mut pipe: Pipe, message: &[u8]) -> Result<()> {
        let code = self.state().invite.as_ref().map(|open| open.code.clone()).ok_or(Error::CodeOver)?;
        let (pake, ours) = Pake::start(&code, Side::Home);
        let shared = pake.finish(message)?;
        pipe.send(ours)?;
        let greeting = pipe.next().await?;
        let mut handshake = Handshake::join(&self.keys, &shared, Side::Home)?;
        self.count_try(&code)?;
        if handshake.read(&greeting).is_err() {
            // An empty message says so.
            pipe.send(vec![])?;
            self.end_when_tried_out(&code);
            return Err(Error::WrongCode);
        }
        pipe.send(handshake.write(&[])?)?;
        let me = Me::from_json(&handshake.read(&pipe.next().await?)?)?;
        let (who, cipher) = handshake.finish()?;
        let card = self.let_in(&code, who, me)?;
        let mut line = Line { pipe, cipher, who, route: Route::Local };
        line.say(Kind::Card, &card)?;
        // It hangs up once it has the card.
        let _ = line.pipe.next().await;
        Ok(())
    }

    /// Comes before the guess is looked at, so tries at the same time can't share one.
    fn count_try(&self, code: &Code) -> Result<()> {
        let mut state = self.state();
        let open = state.invite.as_mut().filter(|open| open.code == *code && !open.is_over() && open.tries < MOST_TRIES);
        open.ok_or(Error::CodeOver)?.tries += 1;
        Ok(())
    }

    fn end_when_tried_out(&self, code: &Code) {
        let is_out = self.state().invite.as_ref().is_some_and(|open| open.code == *code && open.tries >= MOST_TRIES);
        if is_out {
            info!("The code was tried too often.");
            self.end_invite(code);
        }
    }

    fn end_invite(&self, code: &Code) {
        self.change(|state| {
            if state.invite.as_ref().is_some_and(|open| open.code == *code) {
                state.invite = None;
            }
        });
    }

    /// Uses up the code, and gives back what the device should know of us.
    fn let_in(&self, code: &Code, id: PublicKey, me: Me) -> Result<Vec<u8>> {
        self.change(|state| {
            if !state.invite.as_ref().is_some_and(|open| open.code == *code && !open.is_over()) {
                return Err(Error::CodeOver);
            }
            let mut record = state.record.clone();
            record.devices.retain(|device| device.id != id);
            record.removed.retain(|removed| *removed != id);
            record.devices.push(Guest { id, name: me.name, platform: me.platform, last_seen: Timestamp::now() });
            (self.save)(&record).map_err(Error::NotSaved)?;
            (state.record, state.invite) = (record, None);
            Ok(self.card(state))
        })
    }
}

/// The home that ran a moment ago may still have the port, and devices look for us there.
async fn bind(address: SocketAddr) -> Option<TcpListener> {
    for _ in 0..10 {
        match TcpListener::bind(address).await {
            Ok(listener) => return Some(listener),
            Err(_) => sleep(Duration::from_millis(100)).await,
        }
    }
    None
}

async fn accept(inside: Arc<Inside>, listener: TcpListener) {
    loop {
        match listener.accept().await {
            Ok((stream, _)) => _ = tokio::spawn(inside.clone().meet(Pipe::over_tcp(stream), Route::Local)),
            // Such as too many open files, which passes.
            Err(_) => sleep(Duration::from_secs(1)).await,
        }
    }
}

/// Another network means other addresses. Devices that are connected through the relay learn of them right away.
async fn watch_addresses(inside: Arc<Inside>) {
    let mut woken = inside.woken.subscribe();
    loop {
        tokio::select! {
            () = sleep(LOOK_AT_ADDRESSES) => {}
            _ = woken.changed() => {}
        }
        let is_new = inside.change(|state| {
            let now = near_addresses(state.record.port.unwrap_or_default());
            let is_new = now != state.addresses;
            state.addresses = now;
            is_new
        });
        if is_new {
            inside.tell_devices();
        }
    }
}

async fn stay_at_relay(inside: Arc<Inside>, relay: Relay) {
    let mut pause = Pause::default();
    let mut woken = inside.woken.subscribe();
    let stay = watch::Sender::new(());
    loop {
        let arrived = tokio::select! {
            arrived = relay::as_home(&relay, &inside.keys) => arrived,
            // What it's waiting for may be from before the sleep, and never come.
            _ = woken.changed() => continue,
        };
        let left = match arrived {
            Ok(hub) => {
                debug!("At the relay.");
                inside.change(|state| state.relay_problem = None);
                pause = Pause::default();
                let arrive = |pipe| _ = tokio::spawn(inside.clone().meet(pipe, Route::Relay));
                hub.run(arrive, stay.subscribe(), inside.woken.subscribe()).await
            }
            Err(_) => Left::Lost,
        };
        let (problem, wait) = match left {
            Left::Replaced => ("Another computer with a copy of this home took its place.".into(), REPLACED_PAUSE),
            _ => (Error::RelayUnreachable.to_string(), pause.next()),
        };
        inside.change(|state| state.relay_problem = Some(problem));
        tokio::select! {
            () = sleep(wait) => {}
            _ = woken.changed() => pause = Pause::default(),
        }
    }
}

/// Ends the code when its time is over, or when its room is.
async fn keep_invite(inside: Arc<Inside>, hub: Option<relay::Hub>, code: Code, ends: Instant, mut stay: watch::Receiver<()>) {
    let room = async {
        match hub {
            Some(hub) => keep_room(&inside, hub, &code, stay).await,
            None => while stay.changed().await.is_ok() {},
        }
    };
    let time = async {
        sleep_until(ends).await;
        inside.end_invite(&code);
        // The room goes by itself now, once whoever is in it has left.
        std::future::pending().await
    };
    tokio::select! {
        () = room => inside.end_invite(&code),
        () = time => {}
    }
}

/// Stays in the code's room, and comes back to it when the connection breaks, until the code is over.
async fn keep_room(inside: &Arc<Inside>, mut hub: relay::Hub, code: &Code, stay: watch::Receiver<()>) {
    let Some(relay) = &inside.relay else { return };
    loop {
        let arrive = |pipe| _ = tokio::spawn(inside.clone().meet(pipe, Route::Relay));
        match hub.run(arrive, stay.clone(), inside.woken.subscribe()).await {
            Left::Done | Left::TriedTooOften => return,
            Left::Lost | Left::Replaced => {}
        }
        hub = loop {
            sleep(Duration::from_secs(1)).await;
            if stay.has_changed().is_err() {
                return;
            }
            match relay::in_room(relay, code.room()).await {
                Ok(Some(hub)) => break hub,
                // Someone else has the room now.
                Ok(None) => return,
                Err(_) => {}
            }
        };
    }
}

fn near_addresses(port: u16) -> Vec<SocketAddr> {
    let all = if_addrs::get_if_addrs().unwrap_or_default();
    let all = all.iter().filter(|network| !network.is_loopback() && network.ip().is_ipv4());
    let mut near: Vec<_> = all.map(|network| SocketAddr::new(network.ip(), port)).filter(is_near).collect();
    near.sort_unstable();
    near.dedup();
    near
}
