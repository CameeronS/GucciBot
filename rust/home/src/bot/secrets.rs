//! The Vault for bots: the user's secrets, which a bot asks for by name and uses without seeing them. See
//! `guccibot_core::vault` and `crate::vault`.

use std::rc::Rc;
#[cfg(feature = "direct")]
use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, LazyLock, Mutex},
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
use super::{Answer, Bots};
#[cfg(feature = "direct")]
use crate::vault::BotVault;
use crate::view::SecretAsked;

pub const TEAM: &str = "Team bots can use only approved Vault destinations.";

#[cfg(feature = "direct")]
pub type AskSecret = Arc<dyn Fn(String, SecretName, String, oneshot::Sender<SecretRequestOutcome>) + Send + Sync>;

#[cfg(feature = "direct")]
type PendingSecretWaiters = Mutex<HashMap<(String, SecretName), Vec<oneshot::Sender<SecretRequestOutcome>>>>;

#[cfg(feature = "direct")]
static PENDING_SECRET_WAITERS: LazyLock<PendingSecretWaiters> = LazyLock::new(|| Mutex::new(HashMap::new()));

#[cfg(feature = "direct")]
fn resolve_secret_waiters(bot: &str, name: &SecretName, outcome: SecretRequestOutcome) -> bool {
    let waiters = PENDING_SECRET_WAITERS.lock().unwrap().remove(&(bot.to_string(), name.clone()));
    match waiters {
        Some(waiters) if !waiters.is_empty() => {
            for tx in waiters {
                _ = tx.send(outcome);
            }
            true
        }
        _ => false,
    }
}

impl Bots {
    /// Shows the bot's card where the user types the secret, click and type only.
    pub(super) fn ask_for_secret(&self, bot: &str, name: SecretName, why: String) {
        log::info!("A bot asks for the secret {name}");
        self.change().view.secret = Some(SecretAsked { bot: bot.into(), name, why });
    }

    /// Shows the bot's secret card and notifies `reply` when the user saves or cancels.
    #[cfg(feature = "direct")]
    pub(super) fn ask_for_secret_and_wait(
        &self, bot: &str, name: SecretName, why: String, reply: oneshot::Sender<SecretRequestOutcome>,
    ) {
        PENDING_SECRET_WAITERS.lock().unwrap().entry((bot.to_string(), name.clone())).or_default().push(reply);
        self.ask_for_secret(bot, name, why);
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
    pub(super) fn answer_secret(
        self: &Rc<Self>, bot: &str, name: &SecretName, value: Option<Secret>, done: oneshot::Sender<Result<(), String>>,
    ) {
        let is_open = self.now().view.secret.as_ref().is_some_and(|asked| asked.bot == bot && asked.name == *name);
        // Another device may have answered just now.
        if !is_open || self.now().is_saving_secret {
            _ = done.send(Err("This request is no longer open.".into()));
            return;
        }
        let Some(value) = value else {
            log::info!("The user didn't give the secret {name}");
            #[cfg(feature = "direct")]
            let had_waiters = resolve_secret_waiters(bot, name, SecretRequestOutcome::Declined);
            #[cfg(not(feature = "direct"))]
            let had_waiters = false;
            self.close_secret(bot, format!("The user cancelled, so {name} wasn't saved."), !had_waiters);
            _ = done.send(Ok(()));
            return;
        };
        self.change().is_saving_secret = true;
        let is_private = !self.now().view.roster.group_of(bot).is_some_and(|group| group.is_team);
        let (this, vault, bot, name) = (self.clone(), self.setup.vault.clone(), bot.to_string(), name.clone());
        self.spawn(async move {
            let saving = name.clone();
            let bot_for_vault = bot.clone();
            let saved = tokio::task::spawn_blocking(move || {
                if is_private { vault.save_and_link(&bot_for_vault, &saving, &value) } else { vault.save(&saving, &value) }
            })
            .await;
            let saved = saved.unwrap_or_else(|_| Err("GucciBot couldn't save it.".into()));
            this.change().is_saving_secret = false;
            if saved.is_ok() {
                log::info!("Saved the secret {name} in the Vault");
                #[cfg(feature = "direct")]
                let had_waiters = resolve_secret_waiters(&bot, &name, SecretRequestOutcome::Saved);
                #[cfg(not(feature = "direct"))]
                let had_waiters = false;
                this.close_secret(&bot, format!("Saved {name} securely."), !had_waiters);
            }
            _ = done.send(saved);
        });
    }

    /// Puts the card away. The chat keeps what became of it, and the bot hears that and nothing more.
    fn close_secret(self: &Rc<Self>, bot: &str, outcome: String, notify_bot: bool) {
        {
            let state = &mut *self.change();
            state.view.secret = None;
            if self.is_open(bot) {
                state.add_line(bot, Kind::Note, &outcome, vec![]);
            }
            if notify_bot {
                state.answers.add(Answer { to: bot.into(), from: "GucciBot".into(), text: outcome, heard: Heard::Vault });
            }
        }
        if notify_bot {
            self.speak_up_when_quiet();
        }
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
