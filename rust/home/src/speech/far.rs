//! The sound of a device that joined the home, as its seat has it. All of it happens there, see [`JoinedSound`].
//!
//! [`JoinedSound`]: super::JoinedSound

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use futures_util::{FutureExt, future::LocalBoxFuture};
use serde_json::Value;
use tokio::sync::Notify;

use super::{FromDevice, Manner, Moment, Order, Speech, Spoken, ToDevice, mouth::Said};

/// Dropping it ends the talk, so nobody waits any longer for the rest to be said.
pub struct Far {
    say: Box<dyn Fn(Value)>,
    /// How many messages came.
    heard: Cell<u64>,
    known: Cell<Option<Moment>>,
    speaking: Rc<Speaking>,
}

#[derive(Default)]
struct Speaking {
    said: RefCell<Said>,
    /// The sentences before this one may no longer make a sound.
    stopped: Cell<usize>,
    spoken: Cell<Spoken>,
    changed: Notify,
}

impl Speaking {
    fn is_talking(&self) -> bool {
        let spoken = self.spoken.get();
        // It hears of a stop only after the sentences before that, so those don't count any more.
        spoken.is_talking && spoken.got > self.stopped.get()
    }

    fn is_done(&self) -> bool {
        self.spoken.get().made.max(self.stopped.get()) >= self.said.borrow().count() && !self.is_talking()
    }

    fn stop(&self) {
        self.stopped.set(self.said.borrow().count());
        self.changed.notify_waiters();
    }
}

impl Drop for Far {
    fn drop(&mut self) {
        self.speaking.stop();
    }
}

impl Far {
    pub fn new(say: impl Fn(Value) + 'static) -> Self {
        Self { say: Box::new(say), heard: Cell::default(), known: Cell::default(), speaking: Rc::default() }
    }

    /// Returns what's for the seat.
    pub fn hear(&self, word: Value) -> Option<FromDevice> {
        self.heard.set(self.heard.get() + 1);
        match serde_json::from_value(word) {
            Ok(FromDevice::Spoken(spoken)) => {
                self.speaking.spoken.set(spoken);
                self.speaking.changed.notify_waiters();
                None
            }
            Ok(other) => Some(other),
            Err(error) => {
                log::debug!("A device said something that this version doesn't know: {error}");
                None
            }
        }
    }

    fn tell(&self, word: &ToDevice) {
        (self.say)(serde_json::to_value(word).expect("it's plain JSON"));
    }
}

impl Speech for Far {
    fn order(&self, order: Order) {
        match order {
            Order::GetReady => self.tell(&ToDevice::GetReady),
            Order::StopListening(take) => self.tell(&ToDevice::StopListening(take)),
            Order::Say(sentence) => {
                let is_private = sentence.manner == Manner::Private;
                self.speaking.said.borrow_mut().add(if is_private { "" } else { &sentence.words });
                self.tell(&ToDevice::Say { sentence, after: self.heard.get() });
            }
            Order::StopTalking => {
                let is_quiet = self.speaking.is_done();
                self.speaking.stop();
                if !is_quiet {
                    self.tell(&ToDevice::StopTalking);
                }
            }
            // The user does these on the device, and the microphone never opens from here.
            Order::StandBy(_) | Order::Listen { .. } | Order::LetGo(_) | Order::GoOn(_) => {}
        }
    }

    fn is_talking(&self) -> bool {
        self.speaking.is_talking()
    }

    fn start_reply(&self) {
        self.speaking.said.borrow_mut().start_reply();
    }

    fn heard_of_reply(&self) -> String {
        self.speaking.said.borrow().heard(self.speaking.spoken.get().heard)
    }

    fn finish(&self) -> LocalBoxFuture<'static, ()> {
        let speaking = self.speaking.clone();
        async move {
            loop {
                let changed = speaking.changed.notified();
                if speaking.is_done() {
                    return;
                }
                changed.await;
            }
        }
        .boxed_local()
    }

    /// The device looks, and says something else when it has none.
    fn has_sample(&self) -> bool {
        true
    }

    fn know(&self, now: Moment) {
        let now = Moment { is_hearing: false, ..now };
        if self.known.replace(Some(now)) != Some(now) {
            self.tell(&ToDevice::Now(now));
        }
    }

    fn is_far(&self) -> bool {
        true
    }
}
