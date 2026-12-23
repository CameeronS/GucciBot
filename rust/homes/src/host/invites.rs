//! The code that lets a device in, and who gets it. There's one at a time, which the user asked for, or which is for the
//! devices of their account that ask to join, or both.

use std::{future::pending, sync::Arc, time::Duration};

use guccibot_link::{Ask, Doorbell, Guest, Home, Invite};
use log::warn;
use tokio::{sync::watch, time::sleep};

use super::{Inside, Open};
use crate::{engine::Outcome, here::Knock, say};

/// How long until the next try, when there's no code for whoever asks.
const TRY_AGAIN: Duration = Duration::from_secs(5);

impl Inside {
    pub(super) async fn invite(&self) -> Outcome<Invite> {
        let _turn = self.turn.lock().await;
        let home = self.lock().as_ref().map(|open| open.home.clone()).ok_or(say::NOT_SHARED)?;
        // A device that asked to join shows this one already, and a new one would end it.
        let hidden = self.lock().as_mut().and_then(|open| {
            let was_shown = std::mem::replace(&mut open.shows_invite, true);
            home.here().borrow().invite.clone().filter(|_| !was_shown)
        });
        let invite = match hidden {
            Some(invite) => Ok(invite),
            None => home.invite().await.map_err(|error| say::why(&error)),
        };
        if let Some(open) = &mut *self.lock() {
            open.show_to_all(invite.as_ref().ok());
        }
        self.publish();
        invite
    }

    pub(super) async fn cancel_invite(&self) {
        let _turn = self.turn.lock().await;
        if let Some(open) = &mut *self.lock() {
            open.shows_invite = false;
            if open.knocks.is_empty() {
                open.home.cancel_invite();
            }
        }
        self.publish();
    }

    /// Whoever asked goes from every screen at once.
    pub(super) fn answer_knock(&self, id: &str, answer: impl FnOnce(&Doorbell) -> Outcome<()>) -> Outcome<()> {
        let bell = self.lock().as_mut().and_then(|open| {
            let count = open.knocks.len();
            open.knocks.retain(|knock| knock.id != id);
            open.bell.borrow().clone().filter(|_| open.knocks.len() < count)
        });
        // Another device may have answered already.
        let Some(bell) = bell else { return Ok(()) };
        self.publish();
        answer(&bell)
    }

    /// Whether the account is over, and this bell is still the one that counts.
    fn forget_account(&self, over: &Arc<Doorbell>) {
        let Some(open) = &*self.lock() else { return };
        let was_ours = open.bell.send_if_modified(|bell| {
            let is_it = bell.as_ref().is_some_and(|bell| Arc::ptr_eq(bell, over));
            if is_it {
                *bell = None;
            }
            is_it
        });
        if was_ours && let Err(why) = self.secrets.change(|secrets| secrets.membership = None) {
            warn!("Couldn't forget the account: {why}");
        }
    }

    /// Gives everyone who asks a code, and takes away what's over. Whether it has to try again.
    async fn tend(&self, home: &Home, bell: Option<&Doorbell>, last: &mut Option<Guest>) -> bool {
        let _turn = self.turn.lock().await;
        let now = home.here().borrow().clone();
        let newest = now.devices.last().map(|seen| seen.device.clone());
        // Whoever joins comes last in the list.
        let joined = newest.clone().filter(|_| *last != newest);
        *last = newest;
        let is_missing = {
            let mut open = self.lock();
            let Some(open) = &mut *open else { return false };
            let over = open.end_knocks(now.invite.as_ref(), joined.as_ref());
            over.iter().for_each(|id| bell.into_iter().for_each(|bell| bell.done(id)));
            open.hear(bell.map(|bell| bell.heard().borrow().asks.clone()).unwrap_or_default());
            if open.knocks.is_empty() && !open.shows_invite && now.invite.is_some() {
                home.cancel_invite();
            }
            open.knocks.iter().any(|knock| knock.code.is_none())
        };
        self.publish();
        if !is_missing {
            return false;
        }
        let shown = home.here().borrow().invite.clone();
        let invite = match shown {
            Some(invite) => Ok(invite),
            None => {
                if let Some(open) = &mut *self.lock() {
                    open.shows_invite = false;
                }
                home.invite().await
            }
        };
        if let Err(why) = &invite {
            warn!("There's no code for a device that asks to join: {why}");
        }
        if let Some(open) = &mut *self.lock() {
            open.show_to_all(invite.as_ref().ok());
            if let (Ok(_), Some(bell)) = (&invite, bell) {
                open.knocks.iter().for_each(|knock| bell.showed(&knock.id));
            }
        }
        self.publish();
        invite.is_err()
    }
}

impl Open {
    fn show_to_all(&mut self, invite: Option<&Invite>) {
        self.knocks.iter_mut().for_each(|knock| knock.show(invite));
    }

    /// Takes over who asks now. Those that were there keep their code.
    fn hear(&mut self, asks: Vec<Ask>) {
        let mut before = std::mem::take(&mut self.knocks);
        self.knocks = asks
            .iter()
            .map(|ask| match before.iter().position(|knock| knock.id == ask.id) {
                Some(at) => before.swap_remove(at),
                None => Knock::new(ask),
            })
            .collect();
    }

    /// Takes away those whose code is gone, and gives back their ids. When a device used it, that's only the one who
    /// asked with that name, and the others need a new code.
    fn end_knocks(&mut self, invite: Option<&Invite>, joined: Option<&Guest>) -> Vec<String> {
        let is_good = |knock: &Knock| knock.code.is_none() || knock.code.as_ref() == invite.map(|invite| &invite.code);
        if self.knocks.iter().all(is_good) {
            return vec![];
        }
        let is_it = |knock: &Knock| joined.is_none_or(|guest| (&guest.name, guest.platform) == (&knock.name, knock.platform));
        // A device can have another name by now. If only one asked, and nobody else was invited, it's that one.
        let is_only_one = self.knocks.len() == 1 && !self.shows_invite;
        let (over, mut others): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.knocks).into_iter().partition(|knock| !is_good(knock) && (is_only_one || is_it(knock)));
        others.iter_mut().for_each(|knock| knock.show(None));
        self.knocks = others;
        over.into_iter().map(|knock| knock.id).collect()
    }
}

/// Follows what changes at the home and in the account for as long as devices can join.
pub(super) async fn look_after(inside: Arc<Inside>, home: Home, mut bells: watch::Receiver<Option<Arc<Doorbell>>>) {
    let mut here = home.here();
    let mut last = here.borrow().devices.last().map(|seen| seen.device.clone());
    loop {
        let bell = bells.borrow_and_update().clone();
        let mut heard = bell.as_ref().map(|bell| bell.heard());
        loop {
            here.mark_unchanged();
            inside.publish();
            if let (Some(bell), Some(heard)) = (&bell, &mut heard)
                && heard.borrow_and_update().is_over
            {
                inside.forget_account(bell);
            }
            let tries_again = inside.tend(&home, bell.as_deref(), &mut last).await;
            tokio::select! {
                _ = here.changed() => {}
                () = async { match &mut heard { Some(heard) => _ = heard.changed().await, None => pending().await } } => {}
                _ = bells.changed() => break,
                () = sleep(TRY_AGAIN), if tries_again => {}
            }
        }
    }
}
