use std::{net::SocketAddr, sync::Arc, time::Duration};

use futures_util::{
    FutureExt, StreamExt,
    future::{BoxFuture, pending},
    stream::FuturesUnordered,
};
use jiff::Timestamp;
use log::{debug, warn};
use serde::Serialize;
use tokio::{
    net::TcpStream,
    sync::{Mutex, mpsc, oneshot, watch},
    task::JoinHandle,
    time::{Instant, sleep, sleep_until, timeout},
};

use crate::{
    Error, Link, Result, Ticket,
    about::{Card, KnownHome, Me},
    keys::{Keys, random},
    link::{self, Cord, Cut, End, Kind, Line, REMOVED, Route},
    noise::{Handshake, Pake, Side},
    pipe::Pipe,
    relay::{self, Relay},
};

/// The first byte of the first message says what the device wants, and in which version.
pub(crate) const WANTS_LINK: u8 = 1;
pub(crate) const WANTS_TO_JOIN: u8 = 2;

const LOCAL_TIMEOUT: Duration = Duration::from_secs(5);
const RELAY_TIMEOUT: Duration = Duration::from_secs(15);
/// While the relay carries the link, the local way is tried this often.
const LOOK_FOR_LOCAL: Duration = Duration::from_secs(30);
/// A link that lasted this long was a good one, so the next try comes at once.
const STEADY: Duration = Duration::from_secs(10);

/// Where a device stands with its home. The page gets it as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "is", rename_all = "lowercase")]
pub enum Standing {
    Connecting,
    Connected {
        route: Route,
    },
    /// It keeps trying.
    Offline {
        since: Timestamp,
    },
    /// It stopped trying.
    Refused {
        why: String,
    },
}

/// Joins this device to the home that shows the code. The holder saves the result and starts a [`Device`] with it.
/// `relay` is where a typed code is looked for: usually [`Relay::standard`]. A QR code brings its own.
pub async fn join(keys: &Keys, me: &Me, ticket: &Ticket, relay: Option<&Relay>) -> Result<KnownHome> {
    let relay = ticket.relay.as_ref().or(relay);
    let mut ways: Vec<BoxFuture<Result<(Pipe, _)>>> = vec![];
    for address in &ticket.addresses {
        ways.push(async { within(LOCAL_TIMEOUT, meet(ticket, by_address(address))).await }.boxed());
    }
    if let Some(relay) = relay {
        ways.push(async { within(RELAY_TIMEOUT, meet(ticket, relay::to_room(relay, ticket.code.room()))).await }.boxed());
    }
    if ways.is_empty() {
        return Err(Error::NoRelay);
    }
    let (pipe, shared) = first(ways).await?;
    within(RELAY_TIMEOUT, introduce(keys, me, pipe, &shared)).await
}

/// Both sides mix the code into a key. Nothing is tried yet, so doing it by several ways costs nothing.
async fn meet(ticket: &Ticket, pipe: impl Future<Output = Result<Pipe>>) -> Result<(Pipe, zeroize::Zeroizing<[u8; 32]>)> {
    let mut pipe = pipe.await?;
    let (pake, ours) = Pake::start(&ticket.code, Side::Device);
    pipe.send([&[WANTS_TO_JOIN], ours.as_slice()].concat())?;
    let theirs = pipe.next().await.map_err(|_| Error::CodeOver)?;
    Ok((pipe, pake.finish(&theirs)?))
}

async fn introduce(keys: &Keys, me: &Me, mut pipe: Pipe, shared: &[u8; 32]) -> Result<KnownHome> {
    let mut handshake = Handshake::join(keys, shared, Side::Device)?;
    pipe.send(handshake.write(&[])?)?;
    let answer = pipe.next().await.map_err(|_| Error::CodeOver)?;
    if answer.is_empty() {
        return Err(Error::WrongCode);
    }
    // Whoever answers with something else tried to pass for the home, and guessed wrong.
    handshake.read(&answer).map_err(|_| Error::WrongCode)?;
    pipe.send(handshake.write(&me.to_json())?)?;
    let (key, cipher) = handshake.finish()?;
    let mut line = Line { pipe, cipher, who: key, route: Route::Local };
    match line.hear().await.map_err(|_| Error::CodeOver)? {
        (Kind::Card, card) => Ok(KnownHome { key, card: Card::from_json(&card)? }),
        _ => Err(Error::Ended),
    }
}

/// This computer or phone as a device of one home. It keeps a link to it for as long as it exists, by whatever way
/// works, and lets go when it's dropped. It has to be started inside tokio.
#[derive(Debug)]
pub struct Device {
    links: Mutex<mpsc::UnboundedReceiver<Link>>,
    standing: watch::Receiver<Standing>,
    woken: watch::Sender<u64>,
    task: JoinHandle<()>,
}

impl Drop for Device {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Device {
    /// `save` is called when the home has another name, address or relay.
    pub fn start(keys: Keys, me: Me, home: KnownHome, save: impl Fn(&KnownHome) -> Result<(), String> + Send + 'static) -> Self {
        let (links, to_take) = mpsc::unbounded_channel();
        let (standing, stands) = watch::channel(Standing::Connecting);
        let (woken, wakes) = watch::channel(0);
        let (cards, new_cards) = mpsc::unbounded_channel();
        let keys = Arc::new((keys, me));
        let runner = Runner { keys, home, save, links, standing, woken: wakes, cards, new_cards };
        Self { links: Mutex::new(to_take), standing: stands, woken, task: tokio::spawn(runner.run()) }
    }

    /// The next link, whenever there is one. The one before is over then, or about to be: when a better way to the home
    /// is found, it still brings what was sent before. Nothing comes anymore once the home removed this device.
    pub async fn next(&self) -> Option<Link> {
        self.links.lock().await.recv().await
    }

    pub fn standing(&self) -> watch::Receiver<Standing> {
        self.standing.clone()
    }

    /// Call it when the computer woke up, the app came to the front, or the network changed. It tries at once, and
    /// finds out whether the link it has still works.
    pub fn wake(&self) {
        self.woken.send_modify(|times| *times += 1);
    }
}

/// The task behind a [`Device`].
struct Runner<S> {
    keys: Arc<(Keys, Me)>,
    home: KnownHome,
    save: S,
    links: mpsc::UnboundedSender<Link>,
    standing: watch::Sender<Standing>,
    woken: watch::Receiver<u64>,
    cards: mpsc::UnboundedSender<Vec<u8>>,
    new_cards: mpsc::UnboundedReceiver<Vec<u8>>,
}

/// A line that the home accepted, and the card it sent.
type Reached = (Line, Vec<u8>);

/// The link the device has now.
struct Held {
    cord: Cord,
    end: oneshot::Receiver<End>,
    route: Route,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ways {
    All,
    Local,
}

impl<S: Fn(&KnownHome) -> Result<(), String>> Runner<S> {
    async fn run(mut self) {
        let mut pause = Pause::default();
        let mut lost = None;
        loop {
            let reached = tokio::select! {
                reached = self.reach(Ways::All) => reached,
                // What it's waiting for may be from before the sleep, and never come.
                Ok(()) = self.woken.changed() => continue,
            };
            match reached {
                Ok((line, card)) => {
                    lost = None;
                    let since = Instant::now();
                    let held = self.hold(line, &card);
                    if self.keep(held).await == End::Removed {
                        return self.refuse();
                    }
                    lost.get_or_insert_with(Timestamp::now);
                    self.standing.send_replace(Standing::Connecting);
                    if since.elapsed() >= STEADY {
                        pause = Pause::default();
                        continue;
                    }
                }
                Err(Error::Removed) => return self.refuse(),
                Err(error) => {
                    debug!("Couldn't reach the home: {error:?}");
                    self.standing.send_replace(Standing::Offline { since: *lost.get_or_insert_with(Timestamp::now) });
                }
            }
            tokio::select! {
                () = sleep(pause.next()) => {}
                Ok(()) = self.woken.changed() => pause = Pause::default(),
            }
        }
    }

    fn refuse(&self) {
        self.standing.send_replace(Standing::Refused { why: Error::Removed.to_string() });
    }

    fn reach(&self, ways: Ways) -> BoxFuture<'static, Result<Reached>> {
        reach(self.keys.clone(), self.home.clone(), ways).boxed()
    }

    fn hold(&mut self, line: Line, card: &[u8]) -> Held {
        self.learn(card);
        let route = line.route;
        debug!("Connected: {route:?}.");
        let (link, cord, end) = link::open(line, self.cards.clone(), Cut::default());
        let _ = self.links.send(link);
        self.standing.send_replace(Standing::Connected { route });
        Held { cord, end, route }
    }

    /// Looks after the link until it ends, and moves to the local way when that works.
    async fn keep(&mut self, mut held: Held) -> End {
        let mut look_at = Instant::now();
        let mut looking: Option<BoxFuture<Result<Reached>>> = None;
        loop {
            tokio::select! {
                end = &mut held.end => {
                    debug!("The link ended: {end:?}.");
                    return end.unwrap_or(End::Lost);
                }
                Ok(()) = self.woken.changed() => {
                    held.cord.probe();
                    // One that began before knows nothing of the change, and would put off the next when it fails.
                    (looking, look_at) = (None, Instant::now());
                }
                Some(card) = self.new_cards.recv() => {
                    self.learn(&card);
                    (looking, look_at) = (None, Instant::now());
                }
                () = sleep_until(look_at), if held.route == Route::Relay && looking.is_none() => {
                    looking = Some(self.reach(Ways::Local));
                }
                found = async { match &mut looking { Some(looking) => looking.await, None => pending().await } } => {
                    looking = None;
                    look_at = Instant::now() + LOOK_FOR_LOCAL;
                    // The old link gets to say what it has left, as its cord goes.
                    if let Ok((line, card)) = found {
                        held = self.hold(line, &card);
                    }
                }
            }
        }
    }

    fn learn(&mut self, card: &[u8]) {
        let Ok(card) = Card::from_json(card) else { return };
        // The id is the hash of a key of the home's that stays the same.
        if card.id != self.home.card.id || card == self.home.card {
            return;
        }
        self.home.card = card;
        if let Err(why) = (self.save)(&self.home) {
            warn!("Couldn't save where the home is: {why}");
        }
    }
}

/// Tries every way at once. The first on which the home proves itself becomes the link, and only that one is told so.
async fn reach(keys: Arc<(Keys, Me)>, home: KnownHome, ways: Ways) -> Result<Reached> {
    let (keys, me) = &*keys;
    let mut tries: Vec<BoxFuture<Result<Line>>> = vec![];
    for address in &home.card.addresses {
        tries.push(async { within(LOCAL_TIMEOUT, greet(keys, &home, by_address(address), Route::Local)).await }.boxed());
    }
    if let (Some(relay), Ways::All) = (&home.card.relay, ways) {
        let pipe = relay::to_home(relay, &home.card.id);
        tries.push(async { within(RELAY_TIMEOUT, greet(keys, &home, pipe, Route::Relay)).await }.boxed());
    }
    let mut line = first(tries).await?;
    line.say(Kind::Begin, &me.to_json())?;
    match within(RELAY_TIMEOUT, line.hear()).await? {
        (Kind::Card, card) => Ok((line, card)),
        (Kind::Bye, why) if why == REMOVED => Err(Error::Removed),
        _ => Err(Error::Ended),
    }
}

async fn greet(keys: &Keys, home: &KnownHome, pipe: impl Future<Output = Result<Pipe>>, route: Route) -> Result<Line> {
    let mut pipe = pipe.await?;
    let mut handshake = Handshake::link(keys, &home.key, Side::Device)?;
    pipe.send([&[WANTS_LINK], handshake.write(&[])?.as_slice()].concat())?;
    handshake.read(&pipe.next().await?)?;
    let (who, cipher) = handshake.finish()?;
    Ok(Line { pipe, cipher, who, route })
}

async fn by_address(address: &SocketAddr) -> Result<Pipe> {
    TcpStream::connect(address).await.map(Pipe::over_tcp).map_err(|_| Error::Unreachable)
}

/// The first that works. When none does, the error that says the most: a relay knows more than a silent address.
async fn first<T>(ways: Vec<BoxFuture<'_, Result<T>>>) -> Result<T> {
    let mut ways: FuturesUnordered<_> = ways.into_iter().collect();
    let mut error = Error::Unreachable;
    while let Some(done) = ways.next().await {
        match done {
            Ok(first) => return Ok(first),
            Err(Error::Unreachable) => {}
            Err(other) => error = other,
        }
    }
    Err(error)
}

pub(crate) async fn within<T>(limit: Duration, work: impl Future<Output = Result<T>>) -> Result<T> {
    timeout(limit, work).await.unwrap_or(Err(Error::Unreachable))
}

/// How long to wait before the next try: 1 second, then twice as long each time, up to 30.
#[derive(Default)]
pub(crate) struct Pause(u32);

impl Pause {
    pub fn next(&mut self) -> Duration {
        let seconds = (1 << self.0).min(30);
        self.0 = (self.0 + 1).min(5);
        // Not all at the same moment, after a relay or a home was away.
        let [chance] = *random::<1>();
        Duration::from_millis(seconds * (750 + u64::from(chance) * 2))
    }
}
