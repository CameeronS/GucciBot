//! The Vault for bots: the user's secrets, which a bot asks for by name and uses without seeing them. See
//! `guccibot_core::vault` and `crate::vault`.

use std::rc::Rc;
#[cfg(feature = "direct")]
use std::{
    path::Path,
    sync::{Arc, Mutex},
};

#[cfg(feature = "direct")]
use guccibot_core::{
    Error,
    direct::{SecretRequestOutcome, Secrets},
    vault::Grant,
};
use guccibot_core::{
    brain::{Heard, Kind},
    vault::{Secret, SecretName},
};
use tokio::sync::oneshot;

#[cfg(feature = "direct")]
use super::permissions::Policy;
use super::{Answer, Bots, State, seats::Here};
#[cfg(feature = "direct")]
use crate::vault::BotVault;
use crate::view::{AskId, SecretAsked};

pub const TEAM: &str = "Team bots can use only approved Vault destinations.";

#[cfg(feature = "direct")]
pub type AskSecret = Arc<dyn Fn(String, SecretName, String, oneshot::Sender<SecretRequestOutcome>) + Send + Sync>;

/// A secret that a bot asked for, until the user gives it or cancels.
pub(super) struct Request {
    pub card: SecretAsked,
    /// What the user typed is on its way to the Vault.
    is_saving: bool,
    /// The bot's tools that wait for it. One that's dropped hears no.
    #[cfg(feature = "direct")]
    waiters: Vec<oneshot::Sender<SecretRequestOutcome>>,
}

impl State {
    /// The card that this bot has open for a secret. With more of them they come one after the other.
    pub(super) fn secret_of(&self, bot: &str) -> Option<&SecretAsked> {
        self.secrets.iter().map(|request| &request.card).find(|card| card.bot == bot)
    }

    /// Has the bot ask for this. A card that's open for it already stays.
    fn request_secret(&mut self, bot: &str, name: SecretName, why: String) -> &mut Request {
        let open = self.secrets.iter().position(|Request { card, .. }| card.bot == bot && card.name == name);
        let at = open.unwrap_or(self.secrets.len());
        if open.is_none() {
            self.secrets.push(Request {
                card: SecretAsked { id: AskId::fresh(), bot: bot.into(), name, why },
                is_saving: false,
                #[cfg(feature = "direct")]
                waiters: vec![],
            });
        }
        &mut self.secrets[at]
    }

    fn secret_request(&mut self, id: AskId) -> Option<&mut Request> {
        self.secrets.iter_mut().find(|request| request.card.id == id)
    }
}

impl Bots {
    /// Shows the bot's card where the user types the secret, click and type only.
    pub(super) fn ask_for_secret(&self, bot: &str, name: SecretName, why: String) {
        log::info!("A bot asks for the secret {name}");
        self.change().request_secret(bot, name, why);
    }

    /// Shows the bot's secret card and notifies `reply` when the user saves or cancels.
    #[cfg(feature = "direct")]
    pub(super) fn ask_for_secret_and_wait(
        &self, bot: &str, name: SecretName, why: String, reply: oneshot::Sender<SecretRequestOutcome>,
    ) {
        log::info!("A bot asks for the secret {name}");
        self.change().request_secret(bot, name, why).waiters.push(reply);
    }

    /// Handle for `Lender` to open the secret card on `Bots`'s thread and await the outcome.
    #[cfg(feature = "direct")]
    pub(super) fn secret_asker(&self) -> AskSecret {
        let later = self.later.clone();
        Arc::new(move |bot, name, why, reply| {
            if let Some(jobs) = later.upgrade() {
                _ = jobs.send(Box::new(move |bots| {
                    bots.ask_for_secret_and_wait(&bot, name, why, reply);
                }));
            } else {
                _ = reply.send(SecretRequestOutcome::Declined);
            }
        })
    }

    /// Save securely, with the value, or Cancel on the card. The value goes straight to the system's store, and the
    /// bot only hears whether it's there.
    fn answer_secret(self: &Rc<Self>, id: AskId, value: Option<Secret>, done: oneshot::Sender<Result<(), String>>) {
        // Another device may have answered just now.
        let Some(SecretAsked { bot, name, .. }) = self.take_up_secret(id, value.is_some()) else {
            _ = done.send(Err("This request is no longer open.".into()));
            return;
        };
        let Some(value) = value else {
            log::info!("The user didn't give the secret {name}");
            self.close_secret(id, false);
            _ = done.send(Ok(()));
            return;
        };
        let is_private = !self.now().view.roster.group_of(&bot).is_some_and(|group| group.is_team);
        let (this, vault) = (self.clone(), self.setup.vault.clone());
        self.spawn(async move {
            let saving = name.clone();
            let saved = tokio::task::spawn_blocking(move || {
                if is_private { vault.save_and_link(&bot, &saving, &value) } else { vault.save(&saving, &value) }
            })
            .await;
            let saved = saved.unwrap_or_else(|_| Err("GucciBot couldn't save it.".into()));
            if saved.is_ok() {
                log::info!("Saved the secret {name} in the Vault");
                this.close_secret(id, true);
            } else if let Some(request) = this.change().secret_request(id) {
                request.is_saving = false;
            }
            _ = done.send(saved);
        });
    }

    /// The card with this id, unless it was answered already. From now on nobody else can answer it if this saves it.
    fn take_up_secret(&self, id: AskId, saves: bool) -> Option<SecretAsked> {
        let state = &mut *self.change();
        let request = state.secret_request(id).filter(|request| !request.is_saving)?;
        request.is_saving = saves;
        Some(request.card.clone())
    }

    /// Puts the card away. The chat keeps what became of it, and the bot hears that and nothing more.
    fn close_secret(self: &Rc<Self>, id: AskId, is_saved: bool) {
        let tells_bot = {
            let state = &mut *self.change();
            let Some(at) = state.secrets.iter().position(|request| request.card.id == id) else { return };
            let mut request = state.secrets.remove(at);
            let SecretAsked { bot, name, .. } = request.card.clone();
            let outcome =
                if is_saved { format!("Saved {name} securely.") } else { format!("The user cancelled, so {name} wasn't saved.") };
            if self.is_open(&bot) {
                state.add_line(&bot, Kind::Note, &outcome, vec![]);
            }
            let tells_bot = !request.tell_waiters(is_saved);
            if tells_bot {
                state.answers.add(Answer::new(&bot, "GucciBot", outcome, Heard::Vault));
            }
            tells_bot
        };
        if tells_bot {
            self.speak_up_when_quiet();
        }
    }
}

impl Here {
    pub(super) fn answer_secret(&self, id: AskId, value: Option<Secret>, done: oneshot::Sender<Result<(), String>>) {
        let bot = self.change().secret_request(id).map(|request| request.card.bot.clone());
        if let Some(bot) = bot {
            self.asks(&bot);
        }
        self.bots.answer_secret(id, value, done);
    }
}

impl Request {
    /// Returns whether any tool waited for it.
    #[cfg(feature = "direct")]
    fn tell_waiters(&mut self, is_saved: bool) -> bool {
        let outcome = if is_saved { SecretRequestOutcome::Saved } else { SecretRequestOutcome::Declined };
        let had_waiters = !self.waiters.is_empty();
        self.waiters.drain(..).for_each(|waiter| _ = waiter.send(outcome));
        had_waiters
    }

    #[cfg(not(feature = "direct"))]
    fn tell_waiters(&mut self, _: bool) -> bool {
        false
    }
}

/// Lends the bots GucciBot runs the Vault, by the folder their conversation is in. Whether a bot is on a team counts as
/// it is when the bot asks, since its conversation keeps the tools it began with.
#[cfg(feature = "direct")]
pub struct Lender {
    pub policy: Arc<Mutex<Policy>>,
    pub vault: BotVault,
    pub ask: Option<AskSecret>,
}

#[cfg(feature = "direct")]
impl Lender {
    fn private_bot(&self, folder: &Path) -> Result<String, String> {
        let policy = self.policy.lock().unwrap();
        match policy.is_on_team(folder) {
            Some(false) => policy.bot_id(folder).ok_or("Bot unavailable.".into()),
            Some(true) => Err(TEAM.into()),
            None => Err("Only the user's own bots can use the Vault.".into()),
        }
    }
}

#[cfg(feature = "direct")]
impl Secrets for Lender {
    fn names(&self, folder: &Path) -> Result<Vec<SecretName>, String> {
        self.private_bot(folder)?;
        self.vault.names()
    }

    fn linked(&self, folder: &Path) -> Result<Vec<SecretName>, String> {
        self.vault.linked(&self.private_bot(folder)?)
    }

    fn lend_linked(&self, folder: &Path, names: &[SecretName]) -> Result<Vec<(SecretName, Secret)>, String> {
        self.vault.lend_linked(&self.private_bot(folder)?, names)
    }

    fn destinations(&self, folder: &Path) -> Result<Vec<Grant>, String> {
        let bot = self.policy.lock().unwrap().bot_id(folder).ok_or("Bot unavailable.")?;
        self.vault.grants(&bot)
    }

    fn fetch(
        &self, folder: std::path::PathBuf, grant: Grant,
    ) -> futures_util::future::BoxFuture<'static, guccibot_core::Result<String>> {
        let (policy, vault) = (self.policy.clone(), self.vault.clone());
        Box::pin(async move {
            let bot = policy.lock().unwrap().bot_id(&folder).ok_or_else(|| Error::new("Bot unavailable."))?;
            let saved = grant.clone();
            let secret = tokio::task::spawn_blocking(move || vault.for_destination(&bot, &saved))
                .await
                .map_err(|_| Error::new("Couldn’t open the Vault."))?
                .map_err(Error::new)?;
            crate::vault::https::get(&grant, secret, Some(&folder)).await.map_err(Error::new)
        })
    }

    fn request_secret(
        &self, folder: std::path::PathBuf, name: SecretName, why: String,
    ) -> futures_util::future::BoxFuture<'static, guccibot_core::Result<SecretRequestOutcome>> {
        let (policy, vault, ask) = (self.policy.clone(), self.vault.clone(), self.ask.clone());
        Box::pin(async move {
            let bot = {
                let policy = policy.lock().unwrap();
                match policy.is_on_team(&folder) {
                    Some(false) => policy.bot_id(&folder).ok_or_else(|| Error::new("Bot unavailable."))?,
                    Some(true) => return Err(Error::new(TEAM)),
                    None => return Err(Error::new("Only the user's own bots can use the Vault.")),
                }
            };
            let check_vault = vault.clone();
            let check_bot = bot.clone();
            let check_name = name.clone();
            let ready = tokio::task::spawn_blocking(move || {
                if check_vault.linked(&check_bot)?.contains(&check_name) {
                    return Ok(true);
                }
                if check_vault.names()?.contains(&check_name) {
                    check_vault.set_link(&check_bot, &check_name, true)?;
                    return Ok(true);
                }
                Ok::<_, String>(false)
            })
            .await
            .map_err(|_| Error::new("Couldn’t open the Vault."))?
            .map_err(Error::new)?;

            if ready {
                return Ok(SecretRequestOutcome::Ready);
            }

            let Some(ask) = ask else {
                return Err(Error::new("Cannot prompt for secrets in this context."));
            };
            let (tx, rx) = oneshot::channel();
            ask(bot, name, why, tx);
            Ok(rx.await.unwrap_or(SecretRequestOutcome::Declined))
        })
    }

    fn lend(&self, folder: &Path, names: &[SecretName]) -> Result<Vec<(SecretName, Secret)>, String> {
        self.private_bot(folder)?;
        self.vault.lend(names)
    }
}
