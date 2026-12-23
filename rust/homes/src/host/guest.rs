//! One device that's here: its seat, the views it gets and what it asks.

use std::{panic::AssertUnwindSafe, sync::Arc, time::Duration};

use futures_util::{
    FutureExt,
    future::{BoxFuture, ready},
};
use guccibot_link::{Frame, Link, PublicKey};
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
    carry::{Arrived, Line, MOST_BYTES, WAITING, carry},
    engine::{Change, File, Outcome, Seat, Tell},
    patch, say,
    table::{Asking, Way, way},
    words::{Answer, AtHome, FromDevice, FromHome, Given, Hello, Shown, VERSION, Welcome},
};

/// The shortest time between two views. The last change always gets there.
const FRAME: Duration = Duration::from_millis(33);
/// So many views may be on their way. A slow device then gets the newest one rather than all of them.
const MOST_VIEWS: u64 = 4;
/// So many asks of one device may be going on.
const MOST_RUNNING: usize = 64;

/// Serves a device for as long as `links` brings its links.
pub fn serve(host: Arc<Inside>, who: PublicKey, links: mpsc::UnboundedReceiver<Link>) -> impl Future<Output = ()> {
    let (to_us, arrived) = mpsc::channel(WAITING);
    let (events, happened) = mpsc::unbounded_channel();
    let guest = Guest {
        about: host.about.subscribe(),
        host,
        who,
        lines: vec![],
        to_us,
        greeted: None,
        seat: None,
        has_changed: Arc::new(Notify::new()),
        events,
        is_new: false,
        shown: None,
        ledger: Ledger::new(0),
        running: JoinSet::new(),
    };
    guest.run(links, arrived, happened)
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
    has_changed: Arc<Notify>,
    events: mpsc::UnboundedSender<Change>,
    /// Whether the seat's view may be another one than what was sent last.
    is_new: bool,
    shown: Option<Sent>,
    about: watch::Receiver<AtHome>,
    ledger: Ledger,
    running: JoinSet<Finished>,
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
    run: u64,
    /// Whether it's in the ledger.
    is_kept: bool,
    answer: Answer,
}

impl Guest {
    async fn run(
        mut self, mut links: mpsc::UnboundedReceiver<Link>, mut arrived: mpsc::Receiver<Arrived>,
        mut happened: mpsc::UnboundedReceiver<Change>,
    ) {
        let mut count = 0;
        let has_changed = self.has_changed.clone();
        loop {
            let view_at = self.next_view_at();
            tokio::select! {
                link = links.recv() => match link {
                    Some(link) => {
                        count += 1;
                        self.lines.push(carry(link, count, self.to_us.clone()));
                    }
                    None => return,
                },
                Some((number, frame)) = arrived.recv() => match frame {
                    Some(Frame::Json(word)) => self.hear(number, word),
                    Some(Frame::Bytes { id, what, data }) => self.take(id, &what, data),
                    None => self.lose(number),
                },
                () = has_changed.notified() => self.is_new = true,
                Some(change) = happened.recv() => self.pass_on(change),
                Ok(()) = self.about.changed() => self.tell_about(),
                Some(finished) = self.running.join_next() => if let Ok(finished) = finished { self.finish(finished) },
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

    fn lose(&mut self, number: u64) {
        self.lines.retain(|line| line.number != number);
        if self.greeted == Some(number) {
            self.greeted = None;
        }
        if self.lines.is_empty() {
            self.seat = None;
        }
    }

    fn hear(&mut self, number: u64, word: Value) {
        // Read by itself, as a later version may say hello in another way.
        if let Some(version) = word["hello"]["version"].as_u64().filter(|version| *version != u64::from(VERSION)) {
            debug!("A device has version {version}");
            if let Some(line) = self.lines.iter().find(|line| line.number == number) {
                line.say(&self.welcome(false));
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
            Err(_) => {
                debug!("A device said something that nobody knows");
                if let Some(id) = id {
                    self.refuse(id, say::NOT_KNOWN);
                }
            }
        }
    }

    fn welcome(&self, knows: bool) -> FromHome {
        FromHome::Welcome(Welcome { version: VERSION, home: self.host.name(), knows })
    }

    fn greet(&mut self, number: u64, hello: Hello) {
        // One that's about to end has nothing to say about how things are now.
        if self.greeted.is_some_and(|greeted| greeted > number) {
            return;
        }
        let knows = self.ledger.run == hello.run;
        if !knows {
            self.ledger = Ledger::new(hello.run);
        }
        (self.greeted, self.shown, self.is_new) = (Some(number), None, true);
        self.say(&self.welcome(knows));
        self.tell_about();
        if !hello.sits {
            self.seat = None;
        } else if self.seat.is_none() {
            self.seat = Some(self.host.engine.sit(&self.who.to_string(), self.teller()));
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
        let view = seat.view();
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
            Some(Way::Act(_)) => self.change(id, |guest| {
                let Some(seat) = &guest.seat else { return ready(Err(say::NOT_SITTING.into())).boxed() };
                ready(seat.act(act).map(|()| Value::Null)).boxed()
            }),
            other => self.refuse_way(id, &name, other),
        }
    }

    fn ask(&mut self, id: u64, what: &str, with: Value) {
        match way(what, &with) {
            Some(Way::Ask(asking)) => {
                let begin = |guest: &Self| match &guest.seat {
                    Some(seat) => seat.ask(what, with),
                    None => ready(Err(say::NOT_SITTING.into())).boxed(),
                };
                match asking {
                    Asking::Changes => self.change(id, begin),
                    Asking::Reads => self.start(id, false, begin),
                }
            }
            Some(Way::Host) => {
                let (host, what) = (self.host.clone(), what.to_string());
                self.change(id, move |_| async move { host.command(&what, with).await }.boxed());
            }
            Some(Way::Bytes) => self.give(id, what, &with),
            other => self.refuse_way(id, what, other),
        }
    }

    fn give(&self, id: u64, what: &str, with: &Value) {
        let picture = self.seat.as_ref().and_then(|seat| seat.bytes(what, with["id"].as_str()?));
        match (picture, self.line()) {
            (Some(picture), Some(line)) if picture.data.len() <= MOST_BYTES => line.give(id, picture.kind, picture.data),
            (Some(_), _) => self.refuse(id, say::TOO_BIG),
            (None, _) => self.refuse(id, say::PICTURE_GONE),
        }
    }

    fn take(&mut self, id: u64, given: &str, data: Vec<u8>) {
        let Ok(Given { what, name, with }) = serde_json::from_str(given) else { return self.refuse(id, say::NOT_KNOWN) };
        match way(&what, &with) {
            Some(Way::File) => self.change(id, |guest| match &guest.seat {
                Some(seat) => seat.take(&what, with, File::new(&name, data)),
                None => ready(Err(say::NOT_SITTING.into())).boxed(),
            }),
            other => self.refuse_way(id, &what, other),
        }
    }

    /// Does what may only be done once.
    fn change(&mut self, id: u64, begin: impl FnOnce(&Self) -> BoxFuture<'static, Outcome>) {
        match self.ledger.begin(id) {
            Entry::New => self.start(id, true, begin),
            Entry::Running => {}
            Entry::Done(answer) => self.say(&FromHome::Answer(answer)),
        }
    }

    fn start(&mut self, id: u64, is_kept: bool, begin: impl FnOnce(&Self) -> BoxFuture<'static, Outcome>) {
        let run = self.ledger.run;
        // It begins here, so that one thing begins after the other.
        let work = if self.running.len() < MOST_RUNNING { begin(self) } else { ready(Err(say::TOO_MUCH.into())).boxed() };
        let finished = move |outcome: Result<Outcome, _>| {
            let outcome = outcome.unwrap_or_else(|_| {
                warn!("The engine failed at something that a device asked for");
                Err(say::FAILED.into())
            });
            Finished { run, is_kept, answer: Answer::new(id, outcome) }
        };
        let mut work = AssertUnwindSafe(work).catch_unwind().map(finished).boxed();
        match work.as_mut().now_or_never() {
            Some(finished) => self.finish(finished),
            None => _ = self.running.spawn(work),
        }
    }

    fn finish(&mut self, Finished { run, is_kept, answer }: Finished) {
        // The device started anew meanwhile, and its numbers mean something else now.
        if run != self.ledger.run {
            return;
        }
        if is_kept {
            self.ledger.finish(&answer);
        }
        self.say(&FromHome::Answer(answer));
    }

    fn refuse(&self, id: u64, why: &str) {
        self.say(&FromHome::Answer(Answer::new(id, Err(why.into()))));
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
