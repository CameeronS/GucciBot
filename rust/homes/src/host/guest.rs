//! One device that's here: its seat, the views it gets and what it asks.

use std::{panic::AssertUnwindSafe, sync::Arc, time::Duration};

use futures_util::{
    FutureExt,
    future::{BoxFuture, ready},
};
use guccibot_link::{Frame, Link, Packed, PublicKey};
use log::{debug, warn};
use serde_json::Value;
use tokio::{
    sync::{Notify, mpsc, watch},
    task::JoinSet,
    time::{Instant, sleep_until},
};

use super::{
    Inside,
    ledger::{Entry, Ledger},
};
use crate::{
    carry::{Arrived, Hearing, Line, MOST_OPEN, WAITING, carry},
    engine::{Change, File, Hears, Outcome, Seat, Tell},
    fit, patch, say,
    table::{Asking, Gap, Way, way},
    voice::{Count, Voice},
    words::{Answer, AtHome, FromDevice, FromHome, Given, Hello, Shown, VERSION, Welcome},
};

/// The shortest time between two views. The last change always gets there.
const FRAME: Duration = Duration::from_millis(33);
/// So many views may be on their way. A slow device then gets the newest one rather than all of them.
const MOST_VIEWS: u64 = 4;
/// So many things that one device asked for may be going on. There's a limit for their bytes too.
const MOST_RUNNING: usize = 64;
/// So many lines of one device may be open. One is usual, and a second while it moves to another.
const MOST_LINES: usize = 3;

/// Serves a device for as long as `links` brings its links.
pub fn serve(host: Arc<Inside>, who: PublicKey, links: mpsc::UnboundedReceiver<Link>) -> impl Future<Output = ()> {
    let (to_us, arrived) = mpsc::channel(WAITING);
    let (events, happened) = mpsc::unbounded_channel();
    let (say, said) = mpsc::unbounded_channel();
    let guest = Guest {
        about: host.about.subscribe(),
        host,
        who,
        lines: vec![],
        to_us,
        greeted: None,
        seat: None,
        talk: None,
        has_changed: Arc::new(Notify::new()),
        events,
        say,
        is_new: false,
        shown: None,
        ledger: Ledger::new(0),
        first: 0,
        running: JoinSet::new(),
        open: 0,
    };
    guest.run(links, arrived, happened, said)
}

struct Guest {
    host: Arc<Inside>,
    who: PublicKey,
    /// The newest is last. The ones before are about to end.
    lines: Vec<Line>,
    to_us: mpsc::Sender<Arrived>,
    /// The line on which the device said hello last. That one gets the answers and the views.
    greeted: Option<u64>,
    seat: Option<Box<dyn Seat>>,
    /// What goes on by voice, for as long as the seat has it.
    talk: Option<(Count, Hears)>,
    has_changed: Arc<Notify>,
    events: mpsc::UnboundedSender<Change>,
    /// What the seat says, with the number of the talk.
    say: mpsc::UnboundedSender<(u64, Value)>,
    /// Whether the seat's view may be another one than what was sent last.
    is_new: bool,
    shown: Option<Sent>,
    about: watch::Receiver<AtHome>,
    ledger: Ledger,
    /// The first line of this run of the device. What still comes on one before it is from the last run, which counted anew.
    first: u64,
    running: JoinSet<Finished>,
    /// How many bytes the running ones were asked with.
    open: usize,
}

/// The view that the device got last on this line.
struct Sent {
    view: Value,
    rev: u64,
    /// The last one that it said it has.
    saw: u64,
    at: Instant,
}

struct Finished {
    ledger: u64,
    ask: Asked,
    answer: Answer,
}

/// Something that the device wants done.
struct Asked {
    id: u64,
    /// How many bytes it takes until it's done.
    size: usize,
    kind: Kind,
}

#[derive(PartialEq, Eq)]
enum Kind {
    Reads,
    /// It's in the ledger, and done once.
    Changes,
    /// The same, for what's done at once and only counts the last time. There's always room for that.
    Latest,
}

impl Guest {
    async fn run(
        mut self, mut links: mpsc::UnboundedReceiver<Link>, mut arrived: mpsc::Receiver<Arrived>,
        mut happened: mpsc::UnboundedReceiver<Change>, mut said: mpsc::UnboundedReceiver<(u64, Value)>,
    ) {
        let mut count = 0;
        let has_changed = self.has_changed.clone();
        loop {
            // The views and answers wait while the device takes too little. Its line isn't heard until then either.
            let until_free = self.line().and_then(Line::until_free);
            let is_free = until_free.is_none();
            let view_at = self.next_view_at().filter(|_| is_free);
            tokio::select! {
                link = links.recv() => match link {
                    Some(link) => {
                        count += 1;
                        self.lines.push(carry(link, count, Hearing::WhenFree, self.to_us.clone()));
                        let older = self.lines.len().saturating_sub(MOST_LINES);
                        self.lines[..older].iter().for_each(Line::hang_up);
                    }
                    None => return,
                },
                () = async { until_free.unwrap().await }, if !is_free => {}
                Some((number, frame)) = arrived.recv() => match frame {
                    None => self.lose(number),
                    Some(_) if number < self.first => {}
                    Some(Frame::Json(word)) => self.hear(number, word),
                    Some(Frame::Bytes { id, what, data }) => self.take(id, &what, data),
                },
                () = has_changed.notified() => self.is_new = true,
                Some(change) = happened.recv() => self.pass_on(change),
                Some((talk, word)) = said.recv() => self.say_aloud(talk, word),
                Ok(()) = self.about.changed() => self.tell_about(),
                Some(finished) = self.running.join_next(), if is_free => if let Ok(finished) = finished { self.finish(finished) },
                () = async { sleep_until(view_at.unwrap()).await }, if view_at.is_some() => self.show(),
            }
        }
    }

    fn line(&self) -> Option<&Line> {
        self.lines.iter().find(|line| Some(line.number) == self.greeted)
    }

    fn say(&self, word: &FromHome) {
        if let Some(line) = self.line() {
            line.say(word);
        }
    }

    fn answer(&self, answer: Packed) {
        if let Some(line) = self.line() {
            line.send(answer);
        }
    }

    fn lose(&mut self, number: u64) {
        self.lines.retain(|line| line.number != number);
        if self.greeted == Some(number) {
            self.greeted = None;
        }
        if self.lines.is_empty() {
            self.stand_up();
        }
        self.check_talk();
    }

    /// The device isn't here any more, or its user went to another home.
    fn stand_up(&mut self) {
        (self.talk, self.seat) = (None, None);
    }

    fn hear(&mut self, number: u64, word: Value) {
        // Read by itself, as a later version may say hello in another way.
        if let Some(version) = word["hello"]["version"].as_u64().filter(|version| *version != u64::from(VERSION)) {
            debug!("A device has version {version}");
            if let Some(line) = self.lines.iter().find(|line| line.number == number) {
                line.say(&self.welcome());
            }
            return;
        }
        let id = [&word["act"]["id"], &word["ask"]["id"]].into_iter().find_map(Value::as_u64);
        match serde_json::from_value(word) {
            Ok(FromDevice::Hello(hello)) => self.greet(number, hello),
            Ok(FromDevice::Act { id, with }) => self.act(id, with),
            Ok(FromDevice::Ask { id, what, with }) => self.ask(id, &what, with),
            Ok(FromDevice::Saw(rev)) if self.greeted == Some(number) => {
                if let Some(sent) = &mut self.shown {
                    sent.saw = rev.min(sent.rev);
                }
            }
            Ok(FromDevice::Again) => (self.shown, self.is_new) = (None, true),
            Ok(FromDevice::Saw(_)) => {}
            Ok(FromDevice::Voice(voice)) => self.hear_voice(voice),
            Ok(FromDevice::Over(talk)) => _ = self.talk.take_if(|(count, _)| count.talk == talk),
            Err(_) => {
                debug!("A device said something that nobody knows");
                if let Some(id) = id {
                    self.refuse(id, say::NOT_KNOWN);
                }
            }
        }
    }

    fn welcome(&self) -> FromHome {
        FromHome::Welcome(Welcome { version: VERSION, home: self.host.name(), ledger: self.ledger.id })
    }

    fn greet(&mut self, number: u64, hello: Hello) {
        // One that's about to end has nothing to say about how things are now.
        if self.greeted.is_some_and(|greeted| greeted > number) {
            return;
        }
        if self.ledger.run != hello.run {
            (self.ledger, self.first) = (Ledger::new(hello.run), number);
            // Its talks are counted anew too.
            self.talk = None;
        }
        (self.greeted, self.shown, self.is_new) = (Some(number), None, true);
        self.say(&self.welcome());
        self.tell_about();
        if !hello.sits {
            self.stand_up();
        } else if self.seat.is_none() {
            self.seat = Some(self.host.engine.sit(&self.who.to_string(), self.teller()));
        }
        // So the device notices on its new line when something was lost on the one before.
        if let Some(talk) = self.talk.as_ref().map(|(count, _)| count.talk) {
            self.say_aloud(talk, Value::Null);
        }
    }

    // MARK: Talking

    fn say_aloud(&mut self, talk: u64, word: Value) {
        if let Some((count, _)) = self.talk.as_mut().filter(|(count, _)| count.talk == talk) {
            let voice = count.say(word);
            self.say(&FromHome::Voice(voice));
        }
    }

    fn hear_voice(&mut self, Voice { talk, n, with }: Voice) {
        let Some(seat) = &self.seat else { return };
        let now = self.talk.as_ref().map(|(count, _)| count.talk);
        if now.is_some_and(|now| now > talk) {
            return;
        }
        if now != Some(talk) {
            if n > 0 {
                // This one is over here, or never began. The device then begins another one.
                return self.say(&FromHome::Over(talk));
            }
            self.talk = None;
            let say = self.say.clone();
            let Some(hears) = seat.speech(Arc::new(move |word| _ = say.send((talk, word)))) else { return };
            self.talk = Some((Count::new(talk), hears));
            // The first one says that the bots listen.
            self.say_aloud(talk, Value::Null);
        }
        if self.talk.take_if(|(count, hears)| !count.hear(n, with).into_iter().all(hears)).is_some() {
            return self.say(&FromHome::Over(talk));
        }
        self.check_talk();
    }

    /// Something is missing for good once no older line is left that could still bring it.
    fn check_talk(&mut self) {
        let is_lost = |(count, _): &mut (Count, Hears)| count.has_gap() && self.lines.len() <= 1;
        if let Some((count, _)) = self.talk.take_if(is_lost) {
            self.say(&FromHome::Over(count.talk));
        }
    }

    fn teller(&self) -> Tell {
        let (has_changed, events) = (self.has_changed.clone(), self.events.clone());
        Arc::new(move |change| match change {
            Change::View => has_changed.notify_one(),
            other => _ = events.send(other),
        })
    }

    fn pass_on(&self, change: Change) {
        // It may be from just before the device left its seat.
        if self.seat.is_none() {
            return;
        }
        self.say(&match change {
            Change::View => return,
            Change::Open(address) => FromHome::Open(address),
            Change::Copy(text) => FromHome::Copy(text),
            Change::Front => FromHome::Front,
            Change::Alert => FromHome::Alert,
        });
    }

    fn tell_about(&mut self) {
        let about = self.about.borrow_and_update().clone();
        self.say(&FromHome::Home(about));
    }

    // MARK: Views

    fn next_view_at(&self) -> Option<Instant> {
        if !self.is_new || self.seat.is_none() || self.greeted.is_none() {
            return None;
        }
        match &self.shown {
            None => Some(Instant::now()),
            Some(sent) => (sent.rev - sent.saw < MOST_VIEWS).then(|| sent.at + FRAME),
        }
    }

    fn show(&mut self) {
        let Some(seat) = &self.seat else { return };
        self.is_new = false;
        let view = fit::fit(seat.view());
        let (rev, saw, shown) = match &self.shown {
            None => (1, 0, Shown::All { rev: 1, all: view.clone() }),
            Some(sent) if sent.view == view => return,
            Some(sent) => {
                let rev = sent.rev + 1;
                let shown = match patch::between(&sent.view, &view) {
                    Some(patch) => Shown::Patch { rev, from: sent.rev, patch },
                    None => Shown::All { rev, all: view.clone() },
                };
                (rev, sent.saw, shown)
            }
        };
        self.say(&FromHome::View(shown));
        self.shown = Some(Sent { view, rev, saw, at: Instant::now() });
    }

    // MARK: What the device wants

    fn act(&mut self, id: u64, act: Value) {
        let name = act["do"].as_str().unwrap_or_default().to_string();
        match way(&name, &act) {
            Some(Way::Act(gap)) => {
                let (size, kind) = if gap == Gap::Latest { (0, Kind::Latest) } else { (fit::size(&act), Kind::Changes) };
                self.change(Asked { id, size, kind }, |guest| {
                    let Some(seat) = &guest.seat else { return ready(Err(say::NOT_SITTING.into())).boxed() };
                    seat.act(act).map(|done| done.map(|()| Value::Null)).boxed()
                })
            }
            other => self.refuse_way(id, &name, other),
        }
    }

    fn ask(&mut self, id: u64, what: &str, with: Value) {
        let size = fit::size(&with);
        match way(what, &with) {
            Some(Way::Ask(asking)) => {
                let begin = |guest: &Self| match &guest.seat {
                    Some(seat) => seat.ask(what, with),
                    None => ready(Err(say::NOT_SITTING.into())).boxed(),
                };
                match asking {
                    Asking::Changes => self.change(Asked { id, size, kind: Kind::Changes }, begin),
                    Asking::Reads => self.start(Asked { id, size, kind: Kind::Reads }, begin),
                }
            }
            Some(Way::Host) => {
                let (host, what) = (self.host.clone(), what.to_string());
                let ask = Asked { id, size, kind: Kind::Changes };
                self.change(ask, move |_| async move { host.command(&what, with).await }.boxed());
            }
            Some(Way::Bytes) => self.give(id, what, &with),
            other => self.refuse_way(id, what, other),
        }
    }

    fn give(&self, id: u64, what: &str, with: &Value) {
        let picture = self.seat.as_ref().and_then(|seat| seat.bytes(what, with["id"].as_str()?));
        match picture.map(|picture| Packed::bytes(id, &picture.kind, &picture.data)) {
            Some(Ok(picture)) => self.answer(picture),
            Some(Err(_)) => self.refuse(id, say::TOO_BIG),
            None => self.refuse(id, say::PICTURE_GONE),
        }
    }

    fn take(&mut self, id: u64, given: &str, data: Vec<u8>) {
        let Ok(Given { what, name, with }) = serde_json::from_str(given) else { return self.refuse(id, say::NOT_KNOWN) };
        match way(&what, &with) {
            Some(Way::File) => self.change(Asked { id, size: data.len(), kind: Kind::Changes }, |guest| match &guest.seat {
                Some(seat) => seat.take(&what, with, File::new(&name, data)),
                None => ready(Err(say::NOT_SITTING.into())).boxed(),
            }),
            other => self.refuse_way(id, &what, other),
        }
    }

    /// Does what may only be done once.
    fn change(&mut self, ask: Asked, begin: impl FnOnce(&Self) -> BoxFuture<'static, Outcome>) {
        match self.ledger.begin(ask.id) {
            Entry::New => self.start(ask, begin),
            Entry::Running => {}
            Entry::Done(answer) => self.answer(answer),
        }
    }

    fn start(&mut self, ask: Asked, begin: impl FnOnce(&Self) -> BoxFuture<'static, Outcome>) {
        let (id, ledger) = (ask.id, self.ledger.id);
        if ask.kind == Kind::Latest {
            // It's begun when this returns. Nobody waits until it's done, so it takes no room and never fails.
            drop(begin(self));
            return self.finish(Finished { ledger, ask, answer: Answer::new(id, Ok(Value::Null)) });
        }
        let fits = self.running.len() < MOST_RUNNING && self.open + ask.size <= MOST_OPEN;
        self.open += ask.size;
        // It begins here, so that one thing begins after the other.
        let work = if fits { begin(self) } else { ready(Err(say::TOO_MUCH.into())).boxed() };
        let mut work = async move {
            let outcome = AssertUnwindSafe(work).catch_unwind().await.unwrap_or_else(|_| {
                warn!("The engine failed at something that a device asked for");
                Err(say::FAILED.into())
            });
            Finished { ledger, ask, answer: Answer::new(id, outcome) }
        }
        .boxed();
        match work.as_mut().now_or_never() {
            Some(finished) => self.finish(finished),
            None => _ = self.running.spawn(work),
        }
    }

    fn finish(&mut self, Finished { ledger, ask, answer }: Finished) {
        self.open -= ask.size;
        // The device started anew meanwhile, and its numbers mean something else now.
        if ledger != self.ledger.id {
            return;
        }
        let answer = answer.pack();
        if ask.kind != Kind::Reads {
            self.ledger.finish(ask.id, answer.clone());
        }
        self.answer(answer);
    }

    fn refuse(&self, id: u64, why: &str) {
        self.answer(Answer::new(id, Err(why.into())).pack());
    }

    fn refuse_way(&self, id: u64, what: &str, way: Option<Way>) {
        let what: String = what.chars().take(40).collect();
        warn!("A device asked for {what:?}, which isn't for devices");
        self.refuse(
            id,
            match way {
                Some(Way::AtHome(why)) => why,
                Some(_) => say::NOT_FROM_HERE,
                None => say::NOT_KNOWN,
            },
        );
    }
}
