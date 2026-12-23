//! Signing in to find homes, and asking one of them for a code.

use std::{
    sync::{Arc, Weak},
    time::Duration,
};

use guccibot_link::{Account, Answer, Asked as Question, Error, HomeId, Listed, Relay, can_sign_in, send_code};
use log::debug;
use tokio::{
    sync::{Notify, oneshot},
    time::sleep,
};

use super::{
    Inside,
    state::{Asked, SignIn, SignedIn, State},
};
use crate::{engine::Outcome, say};

const LOOK_EVERY: Duration = Duration::from_secs(5 * 60);
/// The same while the account can't be reached.
const TRY_EVERY: Duration = Duration::from_secs(30);

/// Finds out whether there's a way to sign in, and keeps the list of homes and devices fresh.
pub async fn follow(homes: Weak<Inside>, look_now: Arc<Notify>) {
    if let Some(homes) = homes.upgrade()
        && let Some(account) = homes.secrets.get().account
    {
        homes.lock().sign_in = SignIn::In(Box::new(SignedIn { account, listed: None, asked: None }));
    }
    loop {
        let Some(inside) = homes.upgrade() else { return };
        let was_reached = inside.look_at_account().await;
        drop(inside);
        tokio::select! {
            () = sleep(if was_reached { LOOK_EVERY } else { TRY_EVERY }) => {}
            () = look_now.notified() => {}
        }
    }
}

impl State {
    /// While a home was asked for a code, that's where its room is.
    pub fn relay_for_code(&self) -> Option<Relay> {
        let SignIn::In(signed_in) = &self.sign_in else { return None };
        let asked = signed_in.asked.as_ref()?;
        let homes = &signed_in.listed.as_ref()?.homes;
        homes.iter().find(|home| home.id == asked.home)?.relay.clone()
    }
}

impl Inside {
    /// Whether that worked.
    pub(super) async fn look_at_account(&self) -> bool {
        let Some(relay) = &self.relay else { return true };
        let account = match &self.lock().sign_in {
            SignIn::Unknown => None,
            SignIn::In(signed_in) => Some(signed_in.account.clone()),
            SignIn::Out | SignIn::Code(_) => return true,
        };
        let Some(account) = account else {
            let found = can_sign_in(relay).await;
            self.change(|state| {
                if matches!(state.sign_in, SignIn::Unknown) && found == Ok(true) {
                    state.sign_in = SignIn::Out;
                }
            });
            return found.is_ok();
        };
        let listed = account.look().await;
        match self.heed_for(&account, listed) {
            Ok(listed) => {
                self.take_list(&account, listed);
                true
            }
            Err(why) => {
                debug!("Couldn't look at the account: {why}");
                false
            }
        }
    }

    fn take_list(&self, account: &Account, listed: Listed) {
        self.change(|state| {
            if let Some(signed_in) = state.signed_in().filter(|signed_in| signed_in.account == *account) {
                signed_in.listed = Some(listed);
            }
        });
    }

    pub(super) fn account(&self) -> Outcome<Account> {
        match self.lock().signed_in() {
            Some(signed_in) => Ok(signed_in.account.clone()),
            None => Err(say::NOT_SIGNED_IN.into()),
        }
    }

    /// Being signed out elsewhere ends it here too.
    pub(super) fn heed<T>(&self, result: Result<T, Error>) -> Outcome<T> {
        match self.account() {
            Ok(account) => self.heed_for(&account, result),
            Err(_) => result.map_err(|error| say::why(&error)),
        }
    }

    fn heed_for<T>(&self, account: &Account, result: Result<T, Error>) -> Outcome<T> {
        if matches!(result, Err(Error::SignedOut)) {
            self.forget_account(account)?;
        }
        result.map_err(|error| say::why(&error))
    }

    fn forget_account(&self, account: &Account) -> Outcome<()> {
        let is_it = self.lock().signed_in().is_some_and(|signed_in| signed_in.account == *account);
        if is_it {
            self.secrets.change(|secrets| secrets.account = None)?;
            self.change(|state| state.sign_in = SignIn::Out);
        }
        Ok(())
    }

    pub(super) async fn send_code(&self, email: &str) -> Outcome<()> {
        let relay = self.relay.as_ref().ok_or_else(|| say::why(&Error::NoSignIn))?;
        let sent = send_code(relay, email).await.map_err(|error| say::why(&error))?;
        self.change(|state| {
            if !matches!(state.sign_in, SignIn::In(_)) {
                state.sign_in = SignIn::Code(sent);
            }
        });
        Ok(())
    }

    pub(super) async fn enter_code(&self, code: &str) -> Outcome<()> {
        let sent =
            if let SignIn::Code(sent) = &self.lock().sign_in { sent.clone() } else { return Err(say::NOT_SIGNED_IN.into()) };
        let account = sent.enter(code, &self.me()).await.map_err(|error| say::why(&error))?;
        if let Err(why) = self.secrets.change(|secrets| secrets.account = Some(account.clone())) {
            let _ = account.sign_out().await;
            return Err(why);
        }
        // Before the page is told, or it would say for a moment that there are no homes.
        let listed = account.look().await.unwrap_or_else(|_| {
            self.look_now.notify_one();
            Listed { homes: vec![], devices: vec![] }
        });
        let signed_in = SignedIn { account, listed: Some(listed), asked: None };
        self.change(|state| state.sign_in = SignIn::In(Box::new(signed_in)));
        Ok(())
    }

    pub(super) fn cancel_sign_in(&self) {
        self.change(|state| {
            if matches!(state.sign_in, SignIn::Code(_)) {
                state.sign_in = SignIn::Out;
            }
        });
    }

    pub(super) async fn sign_out(&self) -> Outcome<()> {
        let account = self.account()?;
        account.sign_out().await.map_err(|error| say::why(&error))?;
        self.forget_account(&account)
    }

    pub(super) async fn delete_account(&self) -> Outcome<()> {
        let account = self.account()?;
        self.heed(account.delete().await)?;
        self.forget_account(&account)
    }

    pub(super) async fn end_sign_in(&self, id: &str) -> Outcome<()> {
        let account = self.account()?;
        if account.id == id {
            return self.sign_out().await;
        }
        self.heed(account.end(id).await)?;
        self.look_at_account().await;
        Ok(())
    }

    pub(super) async fn drop_home(&self, id: &str) -> Outcome<()> {
        let home = id.parse().map_err(|_| say::NOT_WHOLE)?;
        self.heed(self.account()?.take_off(&home).await)?;
        self.look_at_account().await;
        Ok(())
    }

    /// Asks the home for a code, in place of the question before.
    pub(super) async fn ask_home(&self, id: &str) -> Outcome<()> {
        let home: HomeId = id.parse().map_err(|_| say::NOT_WHOLE)?;
        let account = self.account()?;
        self.cancel_ask();
        let mut question = self.heed(account.ask(&home).await)?;
        let answer = question.next().await.unwrap_or(Answer::Over);
        let (withdraw, withdrawn) = oneshot::channel();
        let number = self.change(|state| {
            let number = state.next();
            if let Some(signed_in) = state.signed_in() {
                signed_in.asked = Some(Asked { home, answer, number, _withdraw: withdraw });
            }
            number
        });
        tokio::spawn(follow_question(self.this.clone(), question, number, withdrawn));
        Ok(())
    }

    pub(super) fn cancel_ask(&self) {
        self.change(|state| {
            if let Some(signed_in) = state.signed_in() {
                signed_in.asked = None;
            }
        });
    }

    fn hear_answer(&self, number: u64, answer: Answer) {
        self.change(|state| {
            let asked = state.signed_in().and_then(|signed_in| signed_in.asked.as_mut());
            if let Some(asked) = asked.filter(|asked| asked.number == number) {
                asked.answer = answer;
            }
        });
    }
}

/// Tells how the question stands, and takes it back once nobody waits for it any more.
async fn follow_question(homes: Weak<Inside>, mut question: Question, number: u64, mut withdrawn: oneshot::Receiver<()>) {
    loop {
        tokio::select! {
            answer = question.next() => match (answer, homes.upgrade()) {
                (Some(answer), Some(homes)) => homes.hear_answer(number, answer),
                _ => return,
            },
            _ = &mut withdrawn => {
                if let Err(why) = question.withdraw().await {
                    debug!("Couldn't take back the question: {why}");
                }
                return;
            }
        }
    }
}
