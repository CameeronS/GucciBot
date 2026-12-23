//! What a device has going with one home: the link whenever there's one, the last view, and what it asked for.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Weak},
    time::Duration,
};

use guccibot_link::{Device, Frame, HomeId, Link, MOST_IN_A_FRAME, Packed, Standing as Reach};
use log::debug;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::{
    sync::{OwnedSemaphorePermit, Semaphore, mpsc, oneshot, watch},
    time::{Instant, sleep_until},
};

use super::{
    Inside,
    state::{Fix, News, Standing},
};
use crate::{
    carry::{Arrived, Hearing, Line, WAITING, carry},
    engine::{File, Outcome, Picture, Sound, Talk},
    fit, patch, say,
    table::Gap,
    voice::{Count, Voice, at_rest},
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
        answer: Asker<Reply>,
    },
    /// An act for this device's sound.
    Talk {
        act: Value,
        answer: Asker<Value>,
    },
}

/// Who waits for something, with the room it takes in [`MOST_OPEN`](crate::carry::MOST_OPEN). There's room again once this
/// is gone, however that comes about.
pub struct Asker<T> {
    waits: oneshot::Sender<Outcome<T>>,
    room: OwnedSemaphorePermit,
}

impl<T> Asker<T> {
    /// Takes room for so many bytes, unless there's too little.
    pub fn new(room: &Arc<Semaphore>, size: usize) -> Outcome<(Self, oneshot::Receiver<Outcome<T>>)> {
        let size = u32::try_from(size).map_err(|_| say::TOO_MUCH)?;
        let room = room.clone().try_acquire_many_owned(size).map_err(|_| say::TOO_MUCH)?;
        let (waits, answered) = oneshot::channel();
        Ok((Self { waits, room }, answered))
    }

    fn tell(self, outcome: Outcome<T>) {
        // Whoever has the answer can ask for as much again.
        drop(self.room);
        let _ = self.waits.send(outcome);
    }
}

#[derive(Debug, Clone)]
pub enum What {
    Act(Value, Gap),
    /// The last says whether asking twice does no harm.
    Ask(String, Value, bool),
    Give(String, Value, File),
}

impl What {
    /// How many bytes it takes, which is no less than what the home counts for it. It fails for what never fits in a frame.
    /// What only counts the last time takes none, as it never waits.
    pub fn size(&self) -> Outcome<usize> {
        let (size, why) = match self {
            Self::Act(with, _) | Self::Ask(_, with, _) => (fit::size(with), say::TOO_LONG),
            Self::Give(_, with, File { name, data }) => (fit::size(with) + name.len() + data.len(), say::TOO_BIG),
        };
        match self {
            _ if size > MOST_IN_A_FRAME => Err(why.into()),
            Self::Act(_, Gap::Latest) => Ok(0),
            _ => Ok(size),
        }
    }

    /// Whether it may be done twice.
    fn is_safe(&self) -> bool {
        matches!(self, Self::Ask(_, _, true))
    }

    /// The bot whose draft is this from now on, whatever was in it.
    fn drafts(&self) -> Option<&str> {
        let Self::Act(act, _) = self else { return None };
        let has_all = matches!(act["do"].as_str(), Some("type" | "submit")) && act["text"].is_string();
        act["bot"].as_str().filter(|_| has_all)
    }

    /// Whether the user only typed.
    fn is_edit(&self) -> bool {
        matches!(self, Self::Act(act, _) if act["do"] == "type")
    }

    /// As it goes over the link with this `id`. It fails for what never can.
    fn pack(self, id: u64) -> Outcome<Packed> {
        let (frame, why) = match self {
            Self::Act(with, _) => (Packed::json(&FromDevice::Act { id, with }), say::TOO_LONG),
            Self::Ask(what, with, _) => (Packed::json(&FromDevice::Ask { id, what, with }), say::TOO_LONG),
            Self::Give(what, with, File { name, data }) => {
                (Packed::bytes(id, &json!(Given { what, name, with }).to_string(), &data), say::TOO_BIG)
            }
        };
        frame.map_err(|_| why.into())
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
    sound: Option<Arc<dyn Sound>>,
    /// What goes on by voice while this home is in use.
    talk: Option<(Count, Box<dyn Talk>)>,
    /// How many talks there were.
    talks: u64,
    line: Option<Line>,
    /// The numbers of the lines before, which can still bring something.
    older: BTreeSet<u64>,
    /// Whether the home said welcome on this line.
    is_welcome: bool,
    /// Where the home writes down what it gets from here, as its last welcome said.
    ledger: Option<u64>,
    /// How the page is told that it's connected. It stays through a move from one line to another.
    connected: Option<Standing>,
    /// Another version is there, or the home doesn't want this device.
    refused: Option<Standing>,
    view: Option<(u64, Arc<Value>)>,
    open: BTreeMap<u64, Request>,
    last: u64,
}

struct Request {
    frame: Packed,
    /// For something the user typed, the bot whose draft it is.
    edits: Option<String>,
    /// Whether it may be done twice.
    is_safe: bool,
    answer: Asker<Reply>,
    /// The home's ledger when the user wanted it. It's never sent to a home with another one.
    ledger: Option<u64>,
    /// The line it was sent on last.
    sent: Option<u64>,
    /// When to give up on it, while the home is out of reach.
    until: Option<Instant>,
}

impl Request {
    /// Whether nobody here can tell if it was done.
    fn is_unsure(&self) -> bool {
        self.sent.is_some() && !self.is_safe
    }
}

/// The app quits, or connects to this home anew.
impl Drop for Visit {
    fn drop(&mut self) {
        self.give_up_on(|_| true);
    }
}

/// What the device's sound says, with the number of the talk.
type Said = mpsc::UnboundedSender<(u64, Value)>;

impl Visit {
    pub fn new(
        homes: Weak<Inside>, home: HomeId, number: u64, device: Device, hello: Hello, latest: Vec<Value>,
        sound: Option<Arc<dyn Sound>>,
    ) -> Self {
        let reach = device.standing();
        Self {
            homes,
            home,
            number,
            device,
            reach,
            hello,
            latest,
            sound,
            talk: None,
            talks: 0,
            line: None,
            older: BTreeSet::new(),
            is_welcome: false,
            ledger: None,
            connected: None,
            refused: None,
            view: None,
            open: BTreeMap::new(),
            last: 0,
        }
    }

    pub async fn run(mut self, mut orders: mpsc::UnboundedReceiver<Order>, mut wakes: watch::Receiver<u64>) {
        let (to_us, mut arrived) = mpsc::channel::<Arrived>(WAITING);
        let (say, mut said) = mpsc::unbounded_channel();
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
                    Some(Frame::Json(word)) => self.hear(number, word, &say),
                    Some(Frame::Bytes { id, what, data }) =>
                        self.finish(id, Ok(Reply::Bytes(Picture { kind: what, data: data.into() }))),
                    None => self.lose(number, &say),
                },
                order = orders.recv() => match order {
                    Some(Order::Sit { sits, latest }) => self.sit(sits, latest),
                    Some(Order::Do { what, answer }) => self.begin(what, answer),
                    Some(Order::Talk { act, answer }) => {
                        // What they say can go after what they typed.
                        self.send_waiting(true);
                        answer.tell(self.act_aloud(act));
                    }
                    None => return,
                },
                Some((talk, word)) = said.recv() => self.say_aloud(talk, word),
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
        let before = self.line.replace(carry(link, number, Hearing::Always, to_us.clone()));
        self.older.extend(before.map(|line| line.number));
        self.say_hello();
        // So the home notices on this line when something was lost on the one before.
        if let Some(talk) = self.talk.as_ref().map(|(count, _)| count.talk) {
            self.say_aloud(talk, Value::Null);
        }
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

    fn lose(&mut self, number: u64, say: &Said) {
        if !self.is_on(number) {
            self.older.remove(&number);
            return self.check_talk(say);
        }
        self.talk = None;
        // The page would show a call that nobody is in until the link is back.
        let view = self.view.as_ref().filter(|_| self.hello.sits).and_then(|(_, view)| at_rest(view));
        if let Some(view) = view {
            self.tell(News::View(Arc::new(view)));
        }
        (self.line, self.is_welcome, self.connected) = (None, false, None);
        for request in self.open.values_mut() {
            request.until.get_or_insert_with(|| Instant::now() + PATIENCE);
        }
    }

    fn hear(&mut self, number: u64, word: Value, say: &Said) {
        // Read by itself, as a later version may say welcome in another way.
        if let Some(version) = word["welcome"]["version"].as_u64().filter(|version| *version != u64::from(VERSION)) {
            return self.refuse_version(version);
        }
        match serde_json::from_value(word) {
            Ok(FromHome::Answer(answer)) => {
                self.finish(answer.id, answer.outcome().map(Reply::Json));
                self.send_waiting(false);
            }
            Ok(FromHome::Voice(voice)) => self.hear_voice(voice, say),
            Ok(FromHome::Over(talk)) => {
                if self.talk.take_if(|(count, _)| count.talk == talk).is_some() {
                    self.begin_talk(say);
                }
            }
            // The rest is about how things are, which the newest line knows best.
            Ok(_) if !self.is_on(number) => {}
            Ok(FromHome::Welcome(welcome)) => self.enter(&welcome, say),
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
        self.give_up_on(Request::is_unsure);
        self.fail_all(&why);
        self.refused = Some(Standing::Refused { why, fix: Some(fix) });
    }

    fn enter(&mut self, welcome: &Welcome, say: &Said) {
        (self.is_welcome, self.refused, self.ledger) = (true, None, Some(welcome.ledger));
        // The home started anew. It may have done what was sent before that, and would do it again. What wasn't sent is about
        // what the user saw then, such as a draft or a turn that isn't there any more.
        let is_known = |request: &Request| request.is_safe || request.ledger.is_none_or(|ledger| ledger == welcome.ledger);
        self.give_up_on(|request| !is_known(request));
        self.send_waiting(true);
        // These come last, as the home takes the numbers in their order.
        self.latest.clone().into_iter().for_each(|act| self.send_latest(act));
        if self.hello.sits {
            self.begin_talk(say);
        } else {
            self.connect();
        }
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
        self.send_waiting(true);
        self.hello.sits = sits;
        (self.view, self.talk) = (None, None);
        // Going there takes until its view is here. Leaving takes nothing, as the link stays.
        if sits {
            self.connected = None;
        }
        if self.line.is_some() {
            self.say_hello();
        }
    }

    // MARK: Talking

    /// Has the device's sound ready for this home, unless it is already.
    fn begin_talk(&mut self, say: &Said) {
        if self.talk.is_some() || !self.is_welcome {
            return;
        }
        let Some(sound) = self.sound.clone() else { return };
        self.talks += 1;
        let (talk, say) = (self.talks, say.clone());
        let device = sound.begin(Arc::new(move |word| _ = say.send((talk, word))));
        self.talk = Some((Count::new(talk), device));
        self.say_aloud(talk, Value::Null);
    }

    fn say_aloud(&mut self, talk: u64, word: Value) {
        if let Some((count, _)) = self.talk.as_mut().filter(|(count, _)| count.talk == talk) {
            let voice = count.say(word);
            self.say(&FromDevice::Voice(voice));
        }
    }

    fn hear_voice(&mut self, Voice { talk, n, with }: Voice, say: &Said) {
        if let Some((count, device)) = self.talk.as_mut().filter(|(count, _)| count.talk == talk) {
            count.hear(n, with).into_iter().for_each(|word| device.hear(word));
            self.check_talk(say);
        }
    }

    /// Something is missing for good once no older line is left that could still bring it.
    fn check_talk(&mut self, say: &Said) {
        let is_lost = |(count, _): &mut (Count, _)| count.has_gap() && self.older.is_empty();
        // The device's end of it is gone before another begins.
        let lost = self.talk.take_if(is_lost).map(|(count, _)| count.talk);
        if let Some(talk) = lost {
            self.say(&FromDevice::Over(talk));
            self.begin_talk(say);
        }
    }

    fn act_aloud(&self, act: Value) -> Outcome {
        if self.sound.is_none() {
            return Err(say::NO_SOUND.into());
        }
        if let Some(why) = self.why_not_now() {
            return Err(why);
        }
        let talk = self.talk.as_ref().filter(|(count, _)| count.is_answered());
        talk.ok_or(say::NO_TALK)?.1.act(act).map(|()| Value::Null)
    }

    // MARK: What the user wants from the home

    fn begin(&mut self, what: What, answer: Asker<Reply>) {
        if let What::Act(act, Gap::Latest) = &what {
            self.latest.retain(|before| before["do"] != act["do"]);
            self.latest.push(act.clone());
            if self.is_welcome {
                self.send_waiting(true);
                self.send_latest(act.clone());
            }
            return answer.tell(Ok(Reply::Json(Value::Null)));
        }
        if let Some(why) = self.why_not(&what) {
            return answer.tell(Err(why));
        }
        let (id, is_safe) = (self.last + 1, what.is_safe());
        let drafts = what.drafts().map(String::from);
        let edits = drafts.clone().filter(|_| what.is_edit());
        let frame = match what.pack(id) {
            Ok(frame) => frame,
            Err(why) => return answer.tell(Err(why)),
        };
        if let Some(older) = drafts.and_then(|bot| self.unsent_edit(&bot)) {
            self.finish(older, Ok(Reply::Json(Value::Null)));
        }
        self.last = id;
        let until = (!self.is_welcome).then(|| Instant::now() + PATIENCE);
        let ledger = self.ledger;
        self.open.insert(id, Request { frame, edits, is_safe, answer, ledger, sent: None, until });
        self.send_waiting(false);
    }

    /// What the user typed for this bot last, if it's still here and nothing came after it. A newer draft takes its place.
    fn unsent_edit(&self, bot: &str) -> Option<u64> {
        let (id, last) = self.open.last_key_value()?;
        (last.sent.is_none() && last.edits.as_deref() == Some(bot)).then_some(*id)
    }

    /// Sends what isn't on this line yet, in its order. While the home has yet to answer an edit, the last one stays here
    /// for a newer one to take its place, or on a slow link they'd pile up. Not when something else is about to follow it.
    fn send_waiting(&mut self, is_followed: bool) {
        let Some(line) = self.line.as_ref().filter(|_| self.is_welcome) else { return };
        let number = line.number;
        let is_typing = !is_followed && self.open.values().filter(|request| request.edits.is_some()).count() > 1;
        let last = self.open.last_key_value().filter(|(_, last)| is_typing && last.edits.is_some()).map(|(id, _)| *id);
        let waits = |(id, request): &(&u64, &Request)| request.sent != Some(number) && Some(**id) != last;
        let waiting: Vec<u64> = self.open.iter().filter(waits).map(|(id, _)| *id).collect();
        waiting.into_iter().for_each(|id| self.send(id));
    }

    fn why_not(&self, what: &What) -> Option<String> {
        let is_now = matches!(what, What::Act(_, Gap::Now));
        if is_now { self.why_not_now() } else { self.why_refused() }
    }

    fn why_refused(&self) -> Option<String> {
        match (&*self.reach.borrow(), &self.refused) {
            (Reach::Refused { why }, _) | (_, Some(Standing::Refused { why, .. })) => Some(why.clone()),
            _ => None,
        }
    }

    /// For what can't wait until the home is back.
    fn why_not_now(&self) -> Option<String> {
        self.why_refused().or_else(|| (!self.is_welcome).then(|| say::out_of_reach(&self.name())))
    }

    fn send(&mut self, id: u64) {
        let (Some(line), Some(request)) = (&self.line, self.open.get_mut(&id)) else { return };
        (request.ledger, request.sent, request.until) = (self.ledger, Some(line.number), None);
        line.send(request.frame.clone());
    }

    fn finish(&mut self, id: u64, outcome: Outcome<Reply>) {
        if let Some(request) = self.open.remove(&id) {
            request.answer.tell(outcome);
        }
    }

    fn give_up(&mut self) {
        let now = Instant::now();
        self.give_up_on(|request| request.until.is_some_and(|until| until <= now));
    }

    /// Says for each of these whether it may have been done.
    fn give_up_on(&mut self, is_over: impl Fn(&Request) -> bool) {
        let over: Vec<u64> = self.open.iter().filter(|(_, request)| is_over(request)).map(|(id, _)| *id).collect();
        if over.is_empty() {
            return;
        }
        let name = self.name();
        for request in over.into_iter().filter_map(|id| self.open.remove(&id)) {
            let why = if request.is_unsure() { say::unsure(&name) } else { say::out_of_reach(&name) };
            request.answer.tell(Err(why));
        }
    }

    fn fail_all(&mut self, why: &str) {
        for (_, request) in std::mem::take(&mut self.open) {
            request.answer.tell(Err(why.into()));
        }
    }
}
