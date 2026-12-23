//! What Plugins can do with Notion.

use tauri::{Manager, WebviewWindow};

use crate::{
    bot::Seat,
    notion::{self, Access, Mode},
    vault::BotVault,
};

/// The bots in a demo are made up, but the first one has the same id as the user's own.
fn is_demo(window: &WebviewWindow) -> bool {
    window.try_state::<BotVault>().is_none()
}

/// Only for the main window, and only for a bot that's there.
fn check(window: &WebviewWindow, bot: &str) -> Result<(), String> {
    if window.label() != "main" {
        return Err("Open Plugins to change Notion.".into());
    }
    if is_demo(window) {
        return Err("Demos can't connect to Notion.".into());
    }
    match window.state::<Seat>().view().roster.get(bot) {
        Some(_) => Ok(()),
        None => Err("That bot is gone.".into()),
    }
}

#[tauri::command]
pub async fn notion_connections(window: WebviewWindow) -> Result<Vec<Access>, String> {
    let bots: Vec<_> = window.state::<Seat>().view().roster.bots().iter().map(|bot| bot.id.clone()).collect();
    if is_demo(&window) {
        return Ok(bots.into_iter().map(Access::off).collect());
    }
    notion::connections(bots).await
}

#[tauri::command]
pub async fn notion_connect(window: WebviewWindow, bot: String, mode: Mode, token: Option<String>) -> Result<Access, String> {
    notion::connect(bot, mode, token, |bot| check(&window, bot)).await
}

#[tauri::command]
pub fn notion_cancel() {
    notion::cancel();
}
