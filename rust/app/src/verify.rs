//! Debug-only loopback control bridge for `verify-guccibot` (`--native` mode on macOS/Windows).
//!
//! Only starts when `GUCCIBOT_VERIFY_FILE` is set in the environment. Writes the bound loopback port and a per-launch
//! random bearer token to that file so the verification CLI can see what the pages and the tray show, do what a page can, and
//! quit cleanly.

use std::{path::PathBuf, sync::Mutex, thread, time::Duration};

use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode, header::AUTHORIZATION},
    routing::{get, post},
};
use futures_util::future::BoxFuture;
use guccibot_homes::Outcome;
use serde_json::{Value, json};
use tauri::{AppHandle, Manager};

use crate::{bots, menus};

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
        .route("/command", post(command))
        .route("/page", post(page))
        .route("/size", post(size))
        .route("/shot", post(shot))
        .route("/invite", post(invite))
        .route("/menu", get(menu))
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

/// As the pages get it, also when the bots live on another computer.
async fn view(State(state): State<Bridge>, headers: HeaderMap) -> Result<Json<Value>, StatusCode> {
    authorized(&headers, &state.token)?;
    Ok(Json(bots::of(&state.app).view()))
}

async fn act(State(state): State<Bridge>, headers: HeaderMap, Json(act): Json<Value>) -> Result<Json<Value>, StatusCode> {
    authorized(&headers, &state.token)?;
    let bots = bots::of(&state.app);
    Ok(told(bots.answer("act", json!({"at": bots.at(), "act": act}), true)).await)
}

/// A command of the main page, such as `{"name": "homes", "with": {}}`. It's for the bots that the page shows now.
async fn command(State(state): State<Bridge>, headers: HeaderMap, Json(it): Json<Value>) -> Result<Json<Value>, StatusCode> {
    authorized(&headers, &state.token)?;
    let name = it["name"].as_str().unwrap_or_default();
    let (bots, mut with) = (bots::of(&state.app), it["with"].clone());
    with["at"] = bots.at();
    Ok(told(bots.answer(name, with, true)).await)
}

async fn told(answer: Option<BoxFuture<'static, Outcome>>) -> Json<Value> {
    Json(match answer {
        Some(answer) => match answer.await {
            Ok(value) => json!({"ok": true, "value": value}),
            Err(why) => json!({"ok": false, "why": why}),
        },
        None => json!({"ok": false, "why": "that's for the windows"}),
    })
}

/// Runs this in the page of a window, and gives what it comes to: `{"window": "main", "js": "document.title"}`.
async fn page(State(state): State<Bridge>, headers: HeaderMap, Json(it): Json<Value>) -> Result<Json<Value>, StatusCode> {
    authorized(&headers, &state.token)?;
    let window = state.app.get_webview_window(it["window"].as_str().unwrap_or("main")).ok_or(StatusCode::NOT_FOUND)?;
    let (done, came) = tokio::sync::oneshot::channel();
    let done = Mutex::new(Some(done));
    let js = it["js"].as_str().ok_or(StatusCode::BAD_REQUEST)?;
    let ran = window.eval_with_callback(js, move |came| _ = done.lock().unwrap().take().map(|done| done.send(came)));
    ran.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let came = tokio::time::timeout(Duration::from_secs(5), came).await.ok().and_then(Result::ok);
    let came = came.ok_or(StatusCode::GATEWAY_TIMEOUT)?;
    Ok(Json(serde_json::from_str(&came).unwrap_or(Value::Null)))
}

/// Puts the main window here, this big. Two windows shouldn't cover each other, as a page that nobody can see isn't drawn.
async fn size(State(state): State<Bridge>, headers: HeaderMap, Json(it): Json<Value>) -> Result<Json<Value>, StatusCode> {
    authorized(&headers, &state.token)?;
    let window = state.app.get_webview_window("main").ok_or(StatusCode::NOT_FOUND)?;
    let side = |name: &str| it[name].as_f64().ok_or(StatusCode::BAD_REQUEST);
    let size = tauri::LogicalSize::new(side("width")?, side("height")?);
    let place = tauri::LogicalPosition::new(side("x")?, side("y")?);
    window.set_size(size).and_then(|()| window.set_position(place)).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(json!({ "ok": true })))
}

/// A picture of the page in a window, as a PNG. It's the page's own, so the user's screen is never in it and macOS doesn't
/// ask for anything. `width` makes it that wide, in points, and
/// `raw` leaves it a TIFF, which is ready sooner. On Windows the page's debugger gives one.
async fn shot(State(state): State<Bridge>, headers: HeaderMap, Json(it): Json<Value>) -> Result<Vec<u8>, StatusCode> {
    authorized(&headers, &state.token)?;
    let window = state.app.get_webview_window(it["window"].as_str().unwrap_or("main")).ok_or(StatusCode::NOT_FOUND)?;
    #[cfg(target_os = "macos")]
    {
        let (done, came) = tokio::sync::oneshot::channel();
        let width = it["width"].as_f64();
        window
            .with_webview(move |page| snapshot(page.inner().cast(), width, done))
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let tiff = tokio::time::timeout(Duration::from_secs(10), came).await.ok().and_then(Result::ok);
        let tiff = tiff.ok_or(StatusCode::GATEWAY_TIMEOUT)?;
        if it["raw"] == true {
            return Ok(tiff);
        }
        let picture = image::load_from_memory(&tiff);
        let mut png = std::io::Cursor::new(vec![]);
        let written = picture.and_then(|it| it.write_to(&mut png, image::ImageFormat::Png));
        written.map(|()| png.into_inner()).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
    }
    #[cfg(not(target_os = "macos"))]
    {
        _ = window;
        Err(StatusCode::NOT_IMPLEMENTED)
    }
}

#[cfg(target_os = "macos")]
fn snapshot(page: *mut objc2::runtime::AnyObject, width: Option<f64>, done: tokio::sync::oneshot::Sender<Vec<u8>>) {
    let done = Mutex::new(Some(done));
    let taken = block2::RcBlock::new(move |image: *mut objc2_app_kit::NSImage, _: *mut objc2_foundation::NSError| {
        // SAFETY: WebKit gives an image that's there at least until this returns, or none.
        let tiff = unsafe { image.as_ref() }.and_then(|it| it.TIFFRepresentation());
        if let (Some(tiff), Some(done)) = (tiff, done.lock().unwrap().take()) {
            _ = done.send(tiff.to_vec());
        }
    });
    let width = width.map(objc2_foundation::NSNumber::new_f64);
    // SAFETY: `page` is the window's WKWebView, and this is on the main thread, where Tauri hands it out.
    unsafe {
        use objc2::{class, msg_send, rc::Retained, runtime::AnyObject};
        let config: Retained<AnyObject> = msg_send![class!(WKSnapshotConfiguration), new];
        let () = msg_send![&config, setSnapshotWidth: width.as_deref()];
        let () = msg_send![page, takeSnapshotWithConfiguration: &*config, completionHandler: &*taken];
    }
}

/// A code to join this computer with, and its link, which the page only shows as a picture.
async fn invite(State(state): State<Bridge>, headers: HeaderMap) -> Result<Json<Value>, StatusCode> {
    authorized(&headers, &state.token)?;
    let host = bots::of(&state.app).host.clone().ok_or(StatusCode::NOT_FOUND)?;
    Ok(Json(match host.invite().await {
        Ok(invite) => json!({"ok": true, "code": invite.code, "link": invite.link}),
        Err(why) => json!({"ok": false, "why": why}),
    }))
}

/// What's in the menu of the tray.
async fn menu(State(state): State<Bridge>, headers: HeaderMap) -> Result<Json<Value>, StatusCode> {
    authorized(&headers, &state.token)?;
    Ok(Json(json!(menus::written(&bots::of(&state.app).shown()))))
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
