//! What Plugins can do with ElevenLabs.

use std::sync::Arc;

use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

use crate::elevenlabs::{ElevenLabs, Playback, SAVE, Status};

pub fn start(app: &AppHandle) -> Arc<ElevenLabs> {
    let events = app.clone();
    let service = Arc::new(ElevenLabs::new(move |status| _ = events.emit("elevenlabs", status)));
    app.manage(service.clone());
    let load = service.clone();
    tauri::async_runtime::spawn_blocking(move || load.load());
    service
}

#[tauri::command]
pub fn elevenlabs_settings(app: AppHandle) -> Status {
    app.try_state::<Arc<ElevenLabs>>().map(|it| it.status()).unwrap_or_default()
}

async fn change(
    window: WebviewWindow, update: impl FnOnce(&ElevenLabs) -> Result<Status, &'static str> + Send + 'static,
) -> Result<Status, String> {
    if window.label() != "main" {
        return Err("Open Plugins to change ElevenLabs.".into());
    }
    let service = window.try_state::<Arc<ElevenLabs>>().ok_or("ElevenLabs is unavailable in demos.")?.inner().clone();
    Ok(tauri::async_runtime::spawn_blocking(move || update(&service)).await.map_err(|_| SAVE)??)
}

#[tauri::command]
pub async fn set_elevenlabs(
    window: WebviewWindow, enabled: bool, api_key: Option<String>, voice_id: String, playback: Option<Playback>,
) -> Result<Status, String> {
    change(window, move |it| it.set(enabled, api_key, voice_id, playback)).await
}

#[tauri::command]
pub async fn forget_elevenlabs(window: WebviewWindow) -> Result<Status, String> {
    change(window, ElevenLabs::forget).await
}
