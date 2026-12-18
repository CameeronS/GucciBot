//! Finds a newer T3Bot on GitHub and downloads it in the background, so updating only has to swap it in and restart.

use std::{mem, sync::Mutex, time::Duration};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

/// How long to wait before looking again when there's nothing newer.
const WAIT: Duration = Duration::from_secs(4 * 60 * 60);

enum Stage {
    Looking,
    Ready { update: Box<Update>, bytes: Vec<u8> },
    Installing { version: String },
}

/// What the page sees, also as the "update" event: nothing, or this.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shown {
    version: String,
    is_installing: bool,
}

pub struct Updates(Mutex<Stage>);

impl Updates {
    fn shown(&self) -> Option<Shown> {
        match &*self.0.lock().unwrap() {
            Stage::Looking => None,
            Stage::Ready { update, .. } => Some(Shown { version: update.version.clone(), is_installing: false }),
            Stage::Installing { version } => Some(Shown { version: version.clone(), is_installing: true }),
        }
    }

    fn set(&self, app: &AppHandle, stage: Stage) {
        *self.0.lock().unwrap() = stage;
        _ = app.emit("update", self.shown());
    }
}

/// Looks for an update now and every few hours, until one is downloaded. Builds for development never look, and
/// neither do ones with the direct route, which the public releases would take away.
pub fn start(app: &AppHandle) {
    app.manage(Updates(Mutex::new(Stage::Looking)));
    if cfg!(any(debug_assertions, feature = "direct")) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            match download(&app).await {
                Ok(Some((update, bytes))) => {
                    return app.state::<Updates>().set(&app, Stage::Ready { update: update.into(), bytes });
                }
                Ok(None) => {}
                Err(error) => eprintln!("T3Bot couldn't look for an update: {error}"),
            }
            tokio::time::sleep(WAIT).await;
        }
    });
}

async fn download(app: &AppHandle) -> tauri_plugin_updater::Result<Option<(Update, Vec<u8>)>> {
    let Some(update) = app.updater()?.check().await? else { return Ok(None) };
    let bytes = update.download(|_, _| {}, || {}).await?;
    Ok(Some((update, bytes)))
}

#[tauri::command]
pub fn update_state(app: AppHandle) -> Option<Shown> {
    app.try_state::<Updates>()?.shown()
}

/// Puts the downloaded update in place and restarts. On Windows the installer restarts the app instead.
#[tauri::command]
pub async fn install_update(app: AppHandle) {
    let updates = app.state::<Updates>();
    let (update, bytes) = {
        let mut stage = updates.0.lock().unwrap();
        match mem::replace(&mut *stage, Stage::Looking) {
            Stage::Ready { update, bytes } => {
                *stage = Stage::Installing { version: update.version.clone() };
                (update, bytes)
            }
            other => {
                *stage = other;
                return;
            }
        }
    };
    _ = app.emit("update", updates.shown());
    if let Err(error) = update.install(&bytes) {
        eprintln!("T3Bot couldn't update: {error}");
        return updates.set(&app, Stage::Ready { update, bytes });
    }
    app.restart()
}
