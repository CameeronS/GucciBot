//! The Vault for bots: the user's secrets, which a bot asks for by name and uses without seeing them. See
//! `guccibot_core::vault` and `crate::vault`.

use std::rc::Rc;
#[cfg(feature = "direct")]
use std::{
    path::Path,
    sync::{Arc, Mutex},
};

#[cfg(feature = "direct")]
use guccibot_core::{Error, direct::Secrets, vault::Grant};
use guccibot_core::{
    brain::{Heard, Kind},
    vault::{Secret, SecretName},
};
use tokio::sync::oneshot;

#[cfg(feature = "direct")]
use super::permissions::Policy;
use super::{Answer, Bots};
use crate::{vault::BotVault, view::SecretAsked};

pub const TEAM: &str = "Team bots can use only approved Vault destinations.";

impl Bots {
    /// Shows the bot's card where the user types the secret, click and type only.
    pub(super) fn ask_for_secret(&self, bot: &str, name: SecretName, why: String) {
        log::info!("A bot asks for the secret {name}");
        self.change().view.secret = Some(SecretAsked { bot: bot.into(), name, why });
    }

    /// Save securely, with the value, or Cancel on the card. The value goes straight to the system's store, and the
    /// bot only hears whether it's there.
    pub(super) fn answer_secret(
        self: &Rc<Self>, bot: &str, name: &SecretName, value: Option<Secret>, done: oneshot::Sender<Result<(), String>>,
    ) {
        let is_open = self.now().view.secret.as_ref().is_some_and(|asked| asked.bot == bot && asked.name == *name);
        if !is_open {
            _ = done.send(Err("This request is no longer open.".into()));
            return;
        }
        let Some(value) = value else {
            log::info!("The user didn't give the secret {name}");
            self.close_secret(bot, format!("The user cancelled, so {name} wasn't saved."));
            _ = done.send(Ok(()));
            return;
        };
        let (this, vault, bot, name) = (self.clone(), self.setup.vault.clone(), bot.to_string(), name.clone());
        self.spawn(async move {
            let saving = name.clone();
            let saved = tokio::task::spawn_blocking(move || vault.save(&saving, &value)).await;
            let saved = saved.unwrap_or_else(|_| Err("GucciBot couldn't save it.".into()));
            if saved.is_ok() {
                log::info!("Saved the secret {name} in the Vault");
                this.close_secret(&bot, format!("Saved {name} securely."));
            }
            _ = done.send(saved);
        });
    }

    /// Puts the card away. The chat keeps what became of it, and the bot hears that and nothing more.
    fn close_secret(self: &Rc<Self>, bot: &str, outcome: String) {
        {
            let state = &mut *self.change();
            state.view.secret = None;
            if state.current() == bot {
                state.add_line(Kind::Note, &outcome, vec![]);
            }
            state.answers.add(Answer { to: bot.into(), from: "GucciBot".into(), text: outcome, heard: Heard::Vault });
        }
        self.speak_up_when_quiet();
    }
}

/// Lends the bots GucciBot runs the Vault, by the folder their conversation is in. Whether a bot is on a team counts as
/// it is when the bot asks, since its conversation keeps the tools it began with.
#[cfg(feature = "direct")]
pub struct Lender {
    pub policy: Arc<Mutex<Policy>>,
    pub vault: BotVault,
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
            crate::vault::https::get(&grant, secret).await.map_err(Error::new)
        })
    }

    fn lend(&self, folder: &Path, names: &[SecretName]) -> Result<Vec<(SecretName, Secret)>, String> {
        self.private_bot(folder)?;
        self.vault.lend(names)
    }
}
