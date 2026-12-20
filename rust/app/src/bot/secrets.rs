//! The Vault for bots: the user's secrets, which a bot asks for by name and uses without seeing them. See
//! `t3bot_core::vault` and `crate::vault`.

#[cfg(feature = "direct")]
use std::{
    path::Path,
    sync::{Arc, Mutex},
};

#[cfg(feature = "direct")]
use t3bot_core::{
    direct::Secrets,
    vault::{Secret, SecretName},
};

#[cfg(feature = "direct")]
use super::permissions::Policy;
#[cfg(feature = "direct")]
use crate::vault::Vault;

#[cfg(feature = "direct")]
pub const TEAM: &str = "Bots on a team can't use the Vault.";

/// Lends the bots T3Bot runs the Vault, by the folder their conversation is in. Whether a bot is on a team counts as
/// it is when the bot asks, since its conversation keeps the tools it began with.
#[cfg(feature = "direct")]
pub struct Lender {
    pub policy: Arc<Mutex<Policy>>,
    pub vault: Vault,
}

#[cfg(feature = "direct")]
impl Lender {
    fn may_use(&self, folder: &Path) -> Result<(), String> {
        match self.policy.lock().unwrap().is_on_team(folder) {
            Some(false) => Ok(()),
            Some(true) => Err(TEAM.into()),
            None => Err("Only the user's own bots can use the Vault.".into()),
        }
    }
}

#[cfg(feature = "direct")]
impl Secrets for Lender {
    fn names(&self, folder: &Path) -> Result<Vec<SecretName>, String> {
        self.may_use(folder)?;
        self.vault.names()
    }

    fn lend(&self, folder: &Path, names: &[SecretName]) -> Result<Vec<(SecretName, Secret)>, String> {
        self.may_use(folder)?;
        self.vault.lend(names)
    }
}
