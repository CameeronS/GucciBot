//! What Bot settings can do with the Vault. No command gives a value back.

use guccibot_core::vault::{Auth, Grant, Secret, SecretName};
use tauri::{Manager, WebviewWindow};

use crate::{
    bot::Seat,
    vault::{BotVault, FAILED},
};

/// The Vault for Settings, which demos don't have.
fn settings_vault(window: &WebviewWindow) -> Result<BotVault, String> {
    if window.label() != "main" {
        return Err("Open Bot settings to change the Vault.".into());
    }
    window.try_state::<BotVault>().map(|vault| vault.inner().clone()).ok_or_else(|| "There's no Vault in demos.".into())
}

/// Away from the window, as the system may ask the user something first.
async fn away<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|_| FAILED.to_string())?
}

#[tauri::command]
pub async fn vault_names(window: WebviewWindow) -> Result<Vec<SecretName>, String> {
    let vault = settings_vault(&window)?;
    away(move || vault.names()).await
}

fn selected(window: &WebviewWindow, bot: &str) -> Result<BotVault, String> {
    let vault = settings_vault(window)?;
    let view = window.state::<Seat>().view();
    let current = view.roster.current();
    if current.id != bot || current.home.is_some() || view.remote_bots.contains(&current.id) {
        return Err("Open the bot on its home computer.".into());
    }
    Ok(vault)
}

#[tauri::command]
pub async fn vault_links(window: WebviewWindow, bot: String) -> Result<Vec<SecretName>, String> {
    let vault = selected(&window, &bot)?;
    away(move || vault.linked(&bot)).await
}

#[tauri::command]
pub async fn set_vault_link(
    window: WebviewWindow, bot: String, name: SecretName, linked: bool,
) -> Result<Vec<SecretName>, String> {
    let vault = selected(&window, &bot)?;
    if linked && window.state::<Seat>().view().roster.group_of(&bot).is_some_and(|group| group.is_team) {
        return Err("Only private bots can link secrets.".into());
    }
    away(move || {
        vault.set_link(&bot, &name, linked)?;
        vault.linked(&bot)
    })
    .await
}

#[tauri::command]
pub async fn vault_grants(window: WebviewWindow, bot: String) -> Result<Vec<Grant>, String> {
    let vault = selected(&window, &bot)?;
    away(move || vault.grants(&bot)).await
}

#[tauri::command]
pub async fn grant_destination(
    window: WebviewWindow, bot: String, name: SecretName, url: String, auth: Auth,
) -> Result<Vec<Grant>, String> {
    let vault = selected(&window, &bot)?;
    if !window.state::<Seat>().view().roster.group_of(&bot).is_some_and(|group| group.is_team) {
        return Err("For a private bot, link the secret in Bot settings → Vault.".into());
    }
    away(move || {
        vault.grant(&bot, name, url, auth)?;
        vault.grants(&bot)
    })
    .await
}

#[tauri::command]
pub async fn revoke_destination(window: WebviewWindow, bot: String, id: String) -> Result<Vec<Grant>, String> {
    let vault = selected(&window, &bot)?;
    away(move || {
        vault.revoke(&bot, &id)?;
        vault.grants(&bot)
    })
    .await
}

/// Adds a secret or replaces one, and returns what's there now. No command gives a value back.
#[tauri::command]
pub async fn save_secret(window: WebviewWindow, name: SecretName, value: String) -> Result<Vec<SecretName>, String> {
    let (vault, value) = (settings_vault(&window)?, Secret::new(value));
    away(move || {
        vault.save(&name, &value)?;
        log::info!("Saved the secret {name} in the Vault");
        vault.names()
    })
    .await
}

#[tauri::command]
pub async fn forget_secret(window: WebviewWindow, name: SecretName) -> Result<Vec<SecretName>, String> {
    let vault = settings_vault(&window)?;
    away(move || {
        vault.forget(&name)?;
        log::info!("Forgot the secret {name}");
        vault.names()
    })
    .await
}

/// Save securely or Cancel on the card in a bot's chat. Cancel has no value.
#[tauri::command]
pub async fn answer_secret(window: WebviewWindow, bot: String, name: SecretName, value: Option<String>) -> Result<(), String> {
    let seat = window.try_state::<Seat>().ok_or("GucciBot isn't ready yet.")?;
    let answered = seat.answer_secret(bot, name, value.map(Secret::new));
    answered.await
}
