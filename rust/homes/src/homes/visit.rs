//! What a device has going with one home: the link whenever there's one, the last view, and what it asked for.

use std::{
    collections::BTreeMap,
    sync::{Arc, Weak},
    time::Duration,
};

use guccibot_link::{Device, Frame, HomeId, Link, Standing as Reach};
use log::debug;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::{
    sync::{mpsc, oneshot, watch},
    time::{Instant, sleep_until},
};

use super::{
    Inside,
    state::{Fix, News, Standing},
};
use crate::{
    carry::{Arrived, Line, WAITING, carry},
    engine::{File, Outcome, Picture},
    patch, say,
    table::Gap,
    words::{FromDevice, FromHome, Given, Hello, Shown, VERSION, Welcome},
};

/// How long something waits for a home that's out of reach. Longer, and it would surprise the user when it's done.
pub const PATIENCE: Duration = Duration::from_secs(10);

pub enum Order {
    /// The user goes to this home or leaves it. Each connection begins with these acts.
    Sit {
        sits: bool,
        latest: Vec<Value>,
    },
    Do {
        what: What,
        answer: oneshot::Sender<Outcome<Reply>>,
    },
}

#[derive(Debug, Clone)]
pub enum What {
    Act(Value, Gap),
    /// The last says whether asking twice does no harm.
    Ask(String, Value, bool),
    Give(String, Value, File),
}

impl What {
    /// Whether it may be done twice.
    fn is_safe(&self) -> bool {
        matches!(self, Self::Ask(_, _, true))
    }
}

pub enum Reply {
    Json(Value),
    Bytes(Picture),
}

pub struct Visit {
    homes: Weak<Inside>,
    home: HomeId,
    /// Which visit it is. A home that was joined again has a new one, and nobody listens to the last any more.
    number: u64,
    device: Device,
    reach: watch::Receiver<Reach>,
    hello: Hello,
    latest: Vec<Value>,
    line: Option<Line>,
    /// Whether the home said welcome on this line.
    is_welcome: bool,
    /// How the page is told that it's connected. It stays through a move from one line to another.
    connected: Option<Standing>,
    /// Another version is there, or the home doesn't want this device.
    refused: Option<Standing>,
    view: Option<(u64, Arc<Value>)>,
    open: BTreeMap<u64, Request>,
    last: u64,
}

struct Request {
    what: What,
    answer: oneshot::Sender<Outcome<Reply>>,
    /// The line it was sent on last.
    sent: Option<u64>,
    /// When to give up on it, while the home is out of reach.
    until: Option<Instant>,
}

impl Visit {
    pub fn new(homes: Weak<Inside>, home: HomeId, number: u64, device: Device, hello: Hello, latest: Vec<Value>) -> Self {
        let reach = device.standing();
        Self {
            homes,
            home,
            number,
            device,
            reach,
            hello,
            latest,
            line: None,
            is_welcome: false,
            connected: None,
            refused: None,
            view: None,
            open: BTreeMap::new(),
            last: 0,
        }
    }

    pub async fn run(mut self, mut orders: mpsc::UnboundedReceiver<Order>, mut wakes: watch::Receiver<u64>) {
        let (to_us, mut arrived) = mpsc::channel::<Arrived>(WAITING);
        let (mut count, mut is_removed) = (0, false);
        loop {
            self.tell_standing();
            let give_up = self.open.values().filter_map(|request| request.until).min();
            tokio::select! {
                link = self.device.next(), if !is_removed => match link {
                    Some(link) => {
                        count += 1;
                        self.greet(link, count, &to_us);
                    }
                    None => is_removed = true,
                },
                Some((number, frame)) = arrived.recv() => match frame {
                    Some(Frame::Json(word)) => self.hear(number, word),
                    Some(Frame::Bytes { id, what, data }) =>
                        self.finish(id, Ok(Reply::Bytes(Picture { kind: what, data: data.into() }))),
                    None => self.lose(number),
                },
                order = orders.recv() => match order {
                    Some(Order::Sit { sits, latest }) => self.sit(sits, latest),
                    Some(Order::Do { what, answer }) => self.begin(what, answer),
                    None => return,
                },
                Ok(()) = self.reach.changed() => self.look_at_reach(),
                Ok(()) = wakes.changed() => self.device.wake(),
                () = async { sleep_until(give_up.unwrap()).await }, if give_up.is_some() => self.give_up(),
            }
        }
    }

    // MARK: What the page is told

    fn tell(&self, news: News) {
        if let Some(homes) = self.homes.upgrade() {
            homes.hear(self.home, self.number, news);
        }
    }

    fn name(&self) -> String {
        self.homes.upgrade().and_then(|homes| homes.name_of(self.home)).unwrap_or_else(|| "your home".into())
    }

    fn tell_standing(&self) {
        let standing = match &*self.reach.borrow() {
            Reach::Offline { since } => Standing::Offline { since: *since },
            Reach::Refused { why } => Standing::Refused { why: why.clone(), fix: Some(Fix::Join) },
            Reach::Connecting | Reach::Connected { .. } => match (&self.refused, &self.connected) {
                (Some(refused), _) => refused.clone(),
                (None, Some(connected)) => connected.clone(),
                (None, None) => Standing::Connecting,
            },
        };
        self.tell(News::Standing(standing));
    }

    /// A lost link shows here even when the next one comes right after it.
    fn look_at_reach(&mut self) {
        let reach = self.reach.borrow_and_update().clone();
        if !matches!(reach, Reach::Connected { .. }) {
            self.connected = None;
        }
        if let Reach::Refused { why } = reach {
            self.fail_all(&why);
        }
    }

    // MARK: The link

    fn greet(&mut self, link: Link, number: u64, to_us: &mpsc::Sender<Arrived>) {
        self.line = Some(carry(link, number, to_us.clone()));
        self.say_hello();
    }

    fn say_hello(&mut self) {
        self.is_welcome = false;
        let hello = self.hello.clone();
        self.say(&FromDevice::Hello(hello));
    }

    fn say(&self, word: &impl Serialize) {
        if let Some(line) = &self.line {
            line.say(word);
        }
    }

    fn is_on(&self, number: u64) -> bool {
        self.line.as_ref().is_some_and(|line| line.number == number)
    }

    fn lose(&mut self, number: u64) {
        if !self.is_on(number) {
            return;
        }
        (self.line, self.is_welcome, self.connected) = (None, false, None);
        for request in self.open.values_mut() {
            request.until.get_or_insert_with(|| Instant::now() + PATIENCE);
        }
    }

    fn hear(&mut self, number: u64, word: Value) {
        // Read by itself, as a later version may say welcome in another way.
        if let Some(version) = word["welcome"]["version"].as_u64().filter(|version| *version != u64::from(VERSION)) {
            return self.refuse_version(version);
        }
        match serde_json::from_value(word) {
            Ok(FromHome::Answer(answer)) => self.finish(answer.id, answer.outcome().map(Reply::Json)),
            // The rest is about how things are, which the newest line knows best.
            Ok(_) if !self.is_on(number) => {}
            Ok(FromHome::Welcome(welcome)) => self.enter(&welcome),
            Ok(FromHome::View(shown)) => self.see(shown),
            Ok(FromHome::Home(about)) => self.tell(News::About(about)),
            Ok(FromHome::Open(address)) => self.tell(News::Open(address)),
            Ok(FromHome::Copy(text)) => self.tell(News::Copy(text)),
            Ok(FromHome::Front) => self.tell(News::Front),
            Ok(FromHome::Alert) => self.tell(News::Alert),
            Err(error) => debug!("The home said something that this version doesn't know: {error}"),
        }
    }

    fn refuse_version(&mut self, version: u64) {
        let (why, fix) = if version > u64::from(VERSION) {
            (say::update_here(&self.name()), Fix::UpdateHere)
        } else {
            (say::update_home(&self.name()), Fix::UpdateHome)
        };
        self.fail_all(&why);
        self.refused = Some(Standing::Refused { why, fix: Some(fix) });
    }

    fn enter(&mut self, welcome: &Welcome) {
        let Some(line) = &self.line else { return };
        let number = line.number;
        (self.is_welcome, self.refused) = (true, None);
        if !welcome.knows {
            self.doubt_what_was_sent();
        }
        let waiting: Vec<u64> = self.open.iter().filter(|(_, request)| request.sent != Some(number)).map(|(id, _)| *id).collect();
        waiting.into_iter().for_each(|id| self.send(id));
        // These come last, as the home takes the numbers in their order.
        self.latest.clone().into_iter().for_each(|act| self.send_latest(act));
        if !self.hello.sits {
            self.connect();
        }
    }

    /// The home started anew. It may have done these before that, or not.
    fn doubt_what_was_sent(&mut self) {
        let sent = |(_, request): &(&u64, &Request)| request.sent.is_some() && !request.what.is_safe();
        let ids: Vec<u64> = self.open.iter().filter(sent).map(|(id, _)| *id).collect();
        let why = say::unsure(&self.name());
        ids.into_iter().for_each(|id| self.finish(id, Err(why.clone())));
    }

    fn send_latest(&mut self, act: Value) {
        self.last += 1;
        self.say(&FromDevice::Act { id: self.last, with: act });
    }

    fn connect(&mut self) {
        if let Some(line) = &self.line {
            self.connected = Some(Standing::Connected { route: line.route });
        }
    }

    fn see(&mut self, shown: Shown) {
        let new = match (shown, &self.view) {
            (Shown::All { rev, all }, _) => Some((rev, all)),
            (Shown::Patch { rev, from, patch }, Some((last, view))) if from == *last => {
                patch::apply(view, &patch).map(|view| (rev, view))
            }
            (Shown::Patch { .. }, _) => None,
        };
        let Some((rev, view)) = new else {
            // Asking once is enough.
            if self.view.take().is_some() {
                debug!("A view didn't fit the one before");
                self.say(&FromDevice::Again);
            }
            return;
        };
        self.say(&FromDevice::Saw(rev));
        let view = Arc::new(view);
        self.view = Some((rev, view.clone()));
        if self.hello.sits {
            self.tell(News::View(view));
            self.connect();
        }
    }

    fn sit(&mut self, sits: bool, latest: Vec<Value>) {
        self.latest = latest;
        if self.hello.sits == sits {
            return;
        }
        self.hello.sits = sits;
        self.view = None;
        // Going there takes until its view is here. Leaving takes nothing, as the link stays.
        if sits {
            self.connected = None;
        }
        if self.line.is_some() {
            self.say_hello();
        }
    }

    // MARK: What the user wants from the home

    fn begin(&mut self, what: What, answer: oneshot::Sender<Outcome<Reply>>) {
        if let Some(why) = self.why_not(&what) {
            let _ = answer.send(Err(why));
            return;
        }
        if let What::Act(act, Gap::Latest) = &what {
            self.latest.retain(|before| before["do"] != act["do"]);
            self.latest.push(act.clone());
            if self.is_welcome {
                self.send_latest(act.clone());
            }
            let _ = answer.send(Ok(Reply::Json(Value::Null)));
            return;
        }
        self.last += 1;
        let until = (!self.is_welcome).then(|| Instant::now() + PATIENCE);
        self.open.insert(self.last, Request { what, answer, sent: None, until });
        if self.is_welcome {
            self.send(self.last);
        }
    }

    fn why_not(&self, what: &What) -> Option<String> {
        match &*self.reach.borrow() {
            Reach::Refused { why } => return Some(why.clone()),
            _ => {
                if let Some(Standing::Refused { why, .. }) = &self.refused {
                    return Some(why.clone());
                }
            }
        }
        let is_now = matches!(what, What::Act(_, Gap::Now));
        (is_now && !self.is_welcome).then(|| say::out_of_reach(&self.name()))
    }

    fn send(&mut self, id: u64) {
        let (Some(line), Some(request)) = (&self.line, self.open.get_mut(&id)) else { return };
        (request.sent, request.until) = (Some(line.number), None);
        match request.what.clone() {
            What::Act(with, _) => line.say(&FromDevice::Act { id, with }),
            What::Ask(what, with, _) => line.say(&FromDevice::Ask { id, what, with }),
            What::Give(what, with, File { name, data }) => {
                line.give(id, json!(Given { what, name, with }).to_string(), data);
            }
        }
    }

    fn finish(&mut self, id: u64, outcome: Outcome<Reply>) {
        if let Some(request) = self.open.remove(&id) {
            let _ = request.answer.send(outcome);
        }
    }

    fn give_up(&mut self) {
        let now = Instant::now();
        let over = |(_, request): &(&u64, &Request)| request.until.is_some_and(|until| until <= now);
        let over: Vec<(u64, bool)> =
            self.open.iter().filter(over).map(|(id, request)| (*id, request.sent.is_some() && !request.what.is_safe())).collect();
        let name = self.name();
        for (id, is_unsure) in over {
            self.finish(id, Err(if is_unsure { say::unsure(&name) } else { say::out_of_reach(&name) }));
        }
    }

    fn fail_all(&mut self, why: &str) {
        for (_, request) in std::mem::take(&mut self.open) {
            let _ = request.answer.send(Err(why.into()));
        }
    }
}
