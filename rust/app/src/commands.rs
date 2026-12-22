//! What the pages can ask for apart from the bots themselves.

pub mod elevenlabs;
pub mod notion;
pub mod vault;

use guccibot_core::place;

use crate::usage::{self, Provider};

#[tauri::command]
pub async fn usage() -> Result<Vec<Provider>, &'static str> {
    usage::reports(&place::t3_home()).await
}
