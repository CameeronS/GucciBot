//! The sound of a computer that uses the bots of a home elsewhere. The user's acts happen here first and are told to the
//! home then, so the microphone opens and the bot goes quiet without waiting for it. Only words go there.

use std::{
    cell::{Cell, RefCell},
    panic::{AssertUnwindSafe, catch_unwind},
    rc::{Rc, Weak},
    sync::atomic::{AtomicU64, Ordering::Relaxed},
    thread,
    time::Duration,
};

use guccibot_homes::{Outcome, Say, Sound, Talk};
use serde_json::Value;
use tokio::{
    sync::mpsc,
    task::{LocalSet, spawn_local},
    time::sleep,
};

use super::{Above, FromDevice, Moment, Near, Order, Report, Speech, Spoken, Take, ToDevice, Use};
use crate::{
    bot::{Change, Senses, Setup},
    view::Act,
};

const NOT_KNOWN: &str = "This version of GucciBot can’t do that.";
const BROKE: &str = "Something went wrong with the sound on this device. Try again.";

/// What the app gives to `guccibot_homes::HomesSetup` as this device's sound. It lives for as long as the app, so the models
/// load once.
pub struct JoinedSound {
    jobs: mpsc::UnboundedSender<Job>,
    talks: AtomicU64,
}

/// Something to do on the sound's own thread.
type Job = Box<dyn FnOnce(&Rc<Joined>) + Send>;

/// In touch with a seat, for as long as this is kept.
struct Seated {
    jobs: mpsc::UnboundedSender<Job>,
    talk: u64,
}

impl JoinedSound {
    /// Nothing loads before a home wants it. The hotkey, the clipboard and launch at login in `senses` aren't used. `tell`
    /// hears of [`Change::Level`] and [`Change::Heard`] and nothing else, as the rest comes from the home.
    pub fn start(setup: &Setup, senses: Senses, tell: impl Fn(Change) + Send + 'static) -> Self {
        let (jobs, mut inbox) = mpsc::unbounded_channel::<Job>();
        let (models, second) = (setup.models(), setup.second);
        let work = move || {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            LocalSet::new().block_on(&runtime, async move {
                let joined = Rc::new_cyclic(|this: &Weak<Joined>| {
                    let near = Near::new(&senses, models, second, Rc::new(Listener(this.clone())));
                    Joined {
                        near,
                        tell: Box::new(tell),
                        seat: RefCell::default(),
                        state: Cell::default(),
                        follows: Cell::default(),
                    }
                });
                while let Some(job) = inbox.recv().await {
                    if catch_unwind(AssertUnwindSafe(|| job(&joined))).is_err() {
                        joined.hear(Report::Broke);
                    }
                }
            });
        };
        thread::Builder::new().name("joined sound".into()).spawn(work).expect("a thread for the sound");
        Self { jobs, talks: AtomicU64::default() }
    }

    /// Whether the microphone stays open between recordings while the bots are on another computer. That's up to this device.
    pub fn keep_ready(&self, is_wanted: bool) {
        _ = self.jobs.send(Box::new(move |joined| {
            joined.change(|state| state.keeps_ready = is_wanted);
            joined.stand_by();
        }));
    }
}

impl Sound for JoinedSound {
    fn begin(&self, say: Say) -> Box<dyn Talk> {
        let talk = self.talks.fetch_add(1, Relaxed);
        _ = self.jobs.send(Box::new(move |joined| joined.begin(talk, say)));
        Box::new(Seated { jobs: self.jobs.clone(), talk })
    }
}

impl Seated {
    fn run(&self, job: impl FnOnce(&Rc<Joined>) + Send + 'static) {
        let talk = self.talk;
        _ = self.jobs.send(Box::new(move |joined| {
            if joined.seat().is_some_and(|seat| seat.talk == talk) {
                job(joined);
            }
        }));
    }
}

impl Talk for Seated {
    fn hear(&self, word: Value) {
        self.run(move |joined| joined.obey(word));
    }

    fn act(&self, act: Value) -> Outcome<()> {
        let act = match serde_json::from_value(act) {
            Ok(Act::Talk) => Joined::talk,
            Ok(Act::SendRecording) => Joined::send_recording,
            Ok(Act::CancelRecording) => Joined::cancel_recording,
            Ok(Act::StartDictation) => Joined::start_dictation,
            Ok(Act::FinishDictation) => Joined::finish_dictation,
            Ok(Act::CancelDictation) => Joined::cancel_dictation,
            Ok(Act::StartCall) => Joined::start_call,
            Ok(Act::HangUp) => Joined::hang_up,
            Ok(Act::ToggleMute) => Joined::toggle_mute,
            _ => return Err(NOT_KNOWN.into()),
        };
        self.run(act);
        Ok(())
    }
}

impl Drop for Seated {
    fn drop(&mut self) {
        self.run(|joined| joined.end());
    }
}

struct Joined {
    near: Near,
    tell: Box<dyn Fn(Change)>,
    /// None while no home is in use, or it's out of reach.
    seat: RefCell<Option<Rc<Seat>>>,
    state: Cell<State>,
    /// Whether the home is being told how far the speakers are.
    follows: Cell<bool>,
}

/// The seat at the home.
struct Seat {
    talk: u64,
    say: Say,
    /// How many messages went there.
    said: Cell<u64>,
    /// How many there were when the bot last had to go quiet here. What the home said before it knew of that is stale.
    quiet_since: Cell<u64>,
    /// The first sentence that's from there.
    start: usize,
    spoken: Cell<Spoken>,
    now: Cell<Moment>,
}

/// What the user does here.
#[derive(Clone, Copy, Default)]
struct State {
    last_take: Take,
    recording: Option<Recording>,
    call: Option<Call>,
    is_hearing: bool,
    keeps_ready: bool,
    has_ears: bool,
}

#[derive(Clone, Copy)]
struct Recording {
    take: Take,
    to: Use,
    is_locked: bool,
    /// Its words are being made out.
    is_let_go: bool,
}

#[derive(Clone, Copy)]
struct Call {
    take: Take,
    is_muted: bool,
}

struct Listener(Weak<Joined>);

impl Above for Listener {
    fn moment(&self) -> Moment {
        self.0.upgrade().map(|joined| joined.moment()).unwrap_or_default()
    }

    fn hear(&self, report: Report) {
        if let Some(joined) = self.0.upgrade() {
            joined.hear(report);
        }
    }
}

impl Joined {
    fn change(&self, change: impl FnOnce(&mut State)) {
        let mut state = self.state.get();
        change(&mut state);
        self.state.set(state);
    }

    fn seat(&self) -> Option<Rc<Seat>> {
        self.seat.borrow().clone()
    }

    fn say(&self, word: &FromDevice) {
        if let Some(seat) = self.seat() {
            seat.said.set(seat.said.get() + 1);
            (seat.say)(serde_json::to_value(word).expect("it's plain JSON"));
        }
    }

    // MARK: The home

    fn begin(&self, talk: u64, say: Say) {
        self.end();
        let seat = Seat {
            talk,
            say,
            said: Cell::default(),
            quiet_since: Cell::default(),
            start: self.near.count(),
            spoken: Cell::default(),
            now: Cell::default(),
        };
        self.seat.replace(Some(Rc::new(seat)));
    }

    /// Whatever is going on ends here at once.
    fn end(&self) {
        // First, so that nothing more is said.
        self.seat.take();
        let State { recording, call, .. } = self.state.get();
        self.change(|state| (state.recording, state.call, state.is_hearing) = (None, None, false));
        self.stand_by();
        let takes = [recording.map(|it| it.take), call.map(|it| it.take)];
        takes.into_iter().flatten().for_each(|take| self.near.order(Order::StopListening(take)));
        self.near.order(Order::StopTalking);
    }

    fn obey(self: &Rc<Self>, word: Value) {
        let Some(seat) = self.seat() else { return };
        match serde_json::from_value(word) {
            Ok(ToDevice::GetReady) => self.near.order(Order::GetReady),
            Ok(ToDevice::StopListening(take)) => self.stop(take),
            Ok(ToDevice::Say { sentence, after }) => {
                if after < seat.quiet_since.get() {
                    self.near.skip();
                } else {
                    self.near.order(Order::Say(sentence));
                }
                self.follow();
            }
            Ok(ToDevice::StopTalking) => {
                self.near.order(Order::StopTalking);
                self.tell_spoken();
            }
            Ok(ToDevice::Now(now)) => seat.now.set(now),
            Err(error) => log::debug!("The home said something that this version doesn't know: {error}"),
        }
    }

    fn stop(&self, take: Take) {
        self.near.order(Order::StopListening(take));
        self.change(|state| {
            state.recording.take_if(|recording| recording.take == take);
        });
        self.leave_call(take);
    }

    fn leave_call(&self, take: Take) {
        if self.state.get().call.is_some_and(|call| call.take == take) {
            self.change(|state| (state.call, state.is_hearing) = (None, false));
            self.stand_by();
        }
    }

    /// Mute really lets go of the microphone, and so does going to another home.
    fn stand_by(&self) {
        let State { keeps_ready, has_ears, call, .. } = self.state.get();
        let is_wanted = keeps_ready && has_ears && self.seat().is_some() && !call.is_some_and(|call| call.is_muted);
        self.near.order(Order::StandBy(is_wanted));
    }

    // MARK: What it hears

    fn moment(&self) -> Moment {
        let now = self.seat().map(|seat| seat.now.get()).unwrap_or_default();
        Moment { is_hearing: self.state.get().is_hearing, is_late: true, ..now }
    }

    fn hear(&self, report: Report) {
        let state = self.state.get();
        let is_recording = |take: &Take| state.recording.is_some_and(|recording| recording.take == *take);
        match &report {
            Report::Level(level) => return (self.tell)(Change::Level(*level)),
            Report::Broke => return self.break_off(),
            Report::Ears(result) => self.change(|state| state.has_ears = result.is_ok()),
            Report::Ready(_) => self.stand_by(),
            Report::Locked(take) if is_recording(take) => self.change_recording(|recording| recording.is_locked = true),
            Report::MakingOut(take) if is_recording(take) => {
                self.change_recording(|recording| (recording.is_locked, recording.is_let_go) = (false, true));
            }
            Report::GoesOn(take) if is_recording(take) => self.change_recording(|recording| recording.is_let_go = false),
            Report::Dropped(take) | Report::Words(take, _) | Report::Failed(take, _) if is_recording(take) => {
                self.change(|state| state.recording = None);
            }
            Report::Words(..) | Report::Nobody(_) => self.change(|state| state.is_hearing = false),
            Report::Failed(take, _) | Report::Quiet(take) => self.leave_call(*take),
            // Whether it counts depends on whether they had heard everything.
            Report::Aside(..) => _ = self.tell_spoken(),
            Report::SpokeUp(_) => {
                self.change(|state| state.is_hearing = true);
                return self.talk_over(&FromDevice::Report(report));
            }
            _ => {}
        }
        let is_dictation = state.recording.is_some_and(|recording| recording.to == Use::Dictation);
        if matches!(&report, Report::Words(_, words) if !words.is_empty()) && !is_dictation {
            (self.tell)(Change::Heard);
        }
        self.say(&FromDevice::Report(report));
    }

    fn change_recording(&self, change: impl FnOnce(&mut Recording)) {
        self.change(|state| {
            state.recording.as_mut().map(change);
        });
    }

    /// Only this device's sound broke down, and not the bots.
    fn break_off(&self) {
        let State { recording, call, .. } = self.state.get();
        let takes: Vec<_> = [recording.map(|it| it.take), call.map(|it| it.take)].into_iter().flatten().collect();
        if takes.is_empty() {
            return self.say(&FromDevice::Report(Report::Ready(vec![BROKE.into()])));
        }
        for take in takes {
            self.stop(take);
            self.say(&FromDevice::Report(Report::Failed(take, BROKE.into())));
        }
    }

    // MARK: What it says

    /// Tells the home what silences the bot, along with how far it got. It goes quiet without waiting for an answer.
    fn talk_over(&self, word: &FromDevice) {
        self.tell_spoken();
        self.say(word);
        self.near.order(Order::StopTalking);
        if let Some(seat) = self.seat() {
            seat.quiet_since.set(seat.said.get());
        }
        self.tell_spoken();
    }

    /// Returns whether there's still something to say.
    fn tell_spoken(&self) -> bool {
        let Some(seat) = self.seat() else { return false };
        let spoken = self.near.since(seat.start);
        if seat.spoken.replace(spoken) != spoken {
            self.say(&FromDevice::Spoken(spoken));
        }
        spoken.made < spoken.got || spoken.is_talking
    }

    /// Tells the home how far the speakers are until they're done.
    fn follow(self: &Rc<Self>) {
        if self.follows.replace(true) {
            return;
        }
        let this = self.clone();
        spawn_local(async move {
            while this.tell_spoken() {
                sleep(Duration::from_millis(50)).await;
            }
            this.follows.set(false);
        });
    }

    // MARK: What the user does

    fn next_take(&self) -> Take {
        self.change(|state| state.last_take += 1);
        self.state.get().last_take
    }

    /// Tells the home what opened the microphone, and what the user has been asked by then.
    fn began(&self, take: Take, to: Use) -> FromDevice {
        FromDevice::Began { take, to, asked: self.moment().asked }
    }

    /// The home hears of it before anything that comes of it.
    fn listen(&self, take: Take, to: Use, word: &FromDevice) {
        if to == Use::Talk {
            self.talk_over(word)
        } else {
            self.say(word)
        }
        self.near.order(Order::Listen { take, to });
    }

    fn record(&self, to: Use) {
        let take = self.next_take();
        self.change(|state| state.recording = Some(Recording { take, to, is_locked: false, is_let_go: false }));
        self.listen(take, to, &self.began(take, to));
    }

    /// The recording for this, while it goes on. With `is_let_go` also while its words are being made out.
    fn recording(&self, to: Use, is_let_go: bool) -> Option<Take> {
        let recording = self.state.get().recording;
        recording.filter(|recording| recording.to == to && (is_let_go || !recording.is_let_go)).map(|recording| recording.take)
    }

    /// Nobody wants its words any more.
    fn drop_recording(&self, take: Take) {
        self.stop(take);
        self.say(&FromDevice::Report(Report::Dropped(take)));
    }

    fn talk(self: &Rc<Self>) {
        let State { recording, call, .. } = self.state.get();
        if call.is_some() {
            return self.talk_over(&FromDevice::CutIn);
        }
        if let Some(Recording { take, to, is_locked, is_let_go }) = recording {
            if is_locked {
                return self.near.order(Order::LetGo(take));
            }
            if to == Use::Dictation || !is_let_go {
                return;
            }
            self.near.order(Order::GoOn(take));
            if self.recording(Use::Talk, false).is_some() {
                // They go on before the last recording was over.
                return;
            }
            self.stop(take);
        }
        self.record(Use::Talk);
    }

    fn send_recording(self: &Rc<Self>) {
        if let Some(take) = self.recording(Use::Talk, false) {
            self.near.order(Order::LetGo(take));
        }
    }

    fn cancel_recording(self: &Rc<Self>) {
        if let Some(take) = self.recording(Use::Talk, false) {
            self.drop_recording(take);
        }
    }

    fn start_dictation(self: &Rc<Self>) {
        let state = self.state.get();
        if state.recording.is_none() && state.call.is_none() {
            self.record(Use::Dictation);
        }
    }

    fn finish_dictation(self: &Rc<Self>) {
        if let Some(take) = self.recording(Use::Dictation, false) {
            self.near.order(Order::LetGo(take));
        }
    }

    fn cancel_dictation(self: &Rc<Self>) {
        if let Some(take) = self.recording(Use::Dictation, true) {
            self.drop_recording(take);
        }
    }

    fn start_call(self: &Rc<Self>) {
        if self.state.get().call.is_some() || self.recording(Use::Dictation, true).is_some() {
            return;
        }
        // A recording under way makes way for the call.
        if let Some(take) = self.recording(Use::Talk, false) {
            self.drop_recording(take);
        }
        let take = self.next_take();
        self.change(|state| state.call = Some(Call { take, is_muted: false }));
        self.listen(take, Use::Call, &self.began(take, Use::Call));
    }

    fn hang_up(self: &Rc<Self>) {
        if let Some(call) = self.state.get().call {
            self.stop(call.take);
            self.talk_over(&FromDevice::HungUp);
        }
    }

    fn toggle_mute(self: &Rc<Self>) {
        let Some(before) = self.state.get().call else { return };
        let (take, is_muted) = (self.next_take(), !before.is_muted);
        self.change(|state| (state.call, state.is_hearing) = (Some(Call { take, is_muted }), false));
        if is_muted {
            self.stand_by();
            self.near.order(Order::StopListening(before.take));
            self.say(&FromDevice::Muted(take));
        } else {
            self.listen(take, Use::Call, &FromDevice::Unmuted(take));
        }
    }
}
