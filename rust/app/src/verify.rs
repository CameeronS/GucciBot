//! Debug-only loopback control bridge for `verify-guccibot` (`--native` mode on macOS/Windows).
//!
//! Only starts when `GUCCIBOT_VERIFY_FILE` is set in the environment. Writes the bound loopback port and a per-launch
//! random bearer token to that file so the verification CLI can inspect `Seat::view()`, dispatch `Act`s, and quit cleanly.

use std::{path::PathBuf, thread, time::Duration};

use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode, header::AUTHORIZATION},
    routing::{get, post},
};
use serde_json::{Value, json};
use tauri::{AppHandle, Manager};

use crate::{
    bot::Seat,
    view::{Act, View},
};

#[derive(Clone)]
struct Bridge {
    app: AppHandle,
    token: String,
}

/// Starts the debug verification server if `GUCCIBOT_VERIFY_FILE` is set.
pub fn start(app: &AppHandle) {
    let Some(file) = std::env::var_os("GUCCIBOT_VERIFY_FILE").filter(|it| !it.is_empty()) else {
        return;
    };
    let path = PathBuf::from(file);
    let app = app.clone();
    thread::spawn(move || {
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() else {
            log::error!("verify bridge: couldn't start tokio runtime");
            return;
        };
        runtime.block_on(serve(app, path));
    });
}

async fn serve(app: AppHandle, path: PathBuf) {
    let listener = match tokio::net::TcpListener::bind("127.0.0.1:0").await {
        Ok(listener) => listener,
        Err(error) => {
            log::error!("verify bridge: couldn't bind loopback port: {error}");
            return;
        }
    };
    let port = match listener.local_addr() {
        Ok(addr) => addr.port(),
        Err(error) => {
            log::error!("verify bridge: couldn't read local addr: {error}");
            return;
        }
    };
    let token = uuid::Uuid::new_v4().to_string();
    if let Err(error) = write_info(&path, port, &token, &app) {
        log::error!("verify bridge: couldn't write {}: {error}", path.display());
        return;
    }
    let state = Bridge { app, token };
    let router = Router::new()
        .route("/health", get(health))
        .route("/view", get(view))
        .route("/act", post(act))
        .route("/quit", post(quit))
        .with_state(state);
    if let Err(error) = axum::serve(listener, router).await {
        log::error!("verify bridge: server stopped: {error}");
    }
}

fn write_info(path: &std::path::Path, port: u16, token: &str, app: &AppHandle) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let body = serde_json::to_vec_pretty(&json!({
        "pid": std::process::id(),
        "port": port,
        "token": token,
        "version": app.package_info().version.to_string(),
    }))?;
    #[cfg(unix)]
    {
        use std::{io::Write, os::unix::fs::OpenOptionsExt};
        let mut file = std::fs::OpenOptions::new().create(true).write(true).truncate(true).mode(0o600).open(path)?;
        file.write_all(&body)?;
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, &body)?;
    }
    Ok(())
}

fn authorized(headers: &HeaderMap, expected: &str) -> Result<(), StatusCode> {
    let header = headers.get(AUTHORIZATION).and_then(|value| value.to_str().ok()).unwrap_or("");
    if header.strip_prefix("Bearer ") == Some(expected) { Ok(()) } else { Err(StatusCode::UNAUTHORIZED) }
}

async fn health(State(state): State<Bridge>, headers: HeaderMap) -> Result<Json<Value>, StatusCode> {
    authorized(&headers, &state.token)?;
    Ok(Json(json!({
        "ok": true,
        "pid": std::process::id(),
        "version": state.app.package_info().version.to_string(),
        "mainWindow": state.app.get_webview_window("main").is_some(),
        "barWindow": state.app.get_webview_window("bar").is_some(),
    })))
}

async fn view(State(state): State<Bridge>, headers: HeaderMap) -> Result<Json<View>, StatusCode> {
    authorized(&headers, &state.token)?;
    Ok(Json(state.app.state::<Seat>().view()))
}

async fn act(State(state): State<Bridge>, headers: HeaderMap, Json(action): Json<Act>) -> Result<Json<Value>, StatusCode> {
    authorized(&headers, &state.token)?;
    crate::act(state.app.clone(), action);
    Ok(Json(json!({ "ok": true })))
}

async fn quit(State(state): State<Bridge>, headers: HeaderMap) -> Result<Json<Value>, StatusCode> {
    authorized(&headers, &state.token)?;
    let app = state.app.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        app.exit(0);
    });
    Ok(Json(json!({ "ok": true })))
}
