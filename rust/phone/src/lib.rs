//! GucciBot on a phone: the pages of rust/app/ui, showing the bots of a home. A phone is only ever a device, so nothing
//! here runs a bot. See docs/homes.md and docs/phone.md.
//!
//! The pages find the same commands and events as in the desktop app. Most of them go to [`Homes`], and `commands.rs` does
//! the rest. What the pages don't have for a phone is in `phone.js`.

mod choose;
mod commands;
mod keep;
mod name;
mod pictures;

use std::{
    env,
    error::Error,
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Duration,
};

use guccibot_homes::{Homes, HomesSetup, Told, link::Relay};
use keep::{Settings, Theme};
use log::{LevelFilter, warn};
use serde_json::{Value, json};
use tauri::{
    AppHandle, Emitter, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent,
    webview::{NewWindowResponse, WebviewWindow},
};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_deep_link::DeepLinkExt;
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;

/// What the pages go by to know they're on a phone. An iPad calls itself a Mac otherwise, and so does the window for trying
/// it out on a computer.
#[cfg(not(target_os = "android"))]
const AGENT: &str =
    "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148";

/// All that the app has while it runs.
pub(crate) struct Phone {
    homes: Homes,
    folder: PathBuf,
    settings: Mutex<Settings>,
    choosing: choose::Choosing,
    /// Whether the user sees the app now.
    is_here: AtomicBool,
    /// Whether the system was asked if alerts may show, which is once per start at most.
    has_asked: AtomicBool,
}

impl Phone {
    fn theme(&self) -> Theme {
        self.settings.lock().unwrap().theme
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let log = tauri_plugin_log::Builder::new().level(LevelFilter::Info).max_file_size(1_000_000).build();
    let app = tauri::Builder::default()
        .plugin(log)
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_notification::init())
        // The pages ask for `open_link`, so nothing has to follow their links.
        .plugin(tauri_plugin_opener::Builder::new().open_js_links_on_click(false).build());
    #[cfg(mobile)]
    let app = app.plugin(tauri_plugin_barcode_scanner::init());
    app.register_asynchronous_uri_scheme_protocol("guccibot", |context, request, answer| {
        pictures::answer(context.app_handle(), request.uri().path(), answer);
    })
    .invoke_handler(commands::handle)
    .setup(|app| start(app.handle()))
    .build(tauri::generate_context!())
    .expect("the app can start")
    .run(|app, event| match event {
        RunEvent::WindowEvent { event: WindowEvent::Focused(is_here), .. } => be_here(app, is_here),
        // Android stays in focus while the screen is off, and iOS says nothing else after a call.
        #[cfg(mobile)]
        RunEvent::WindowEvent { event: WindowEvent::Suspended, .. } => be_here(app, false),
        #[cfg(mobile)]
        RunEvent::WindowEvent { event: WindowEvent::Resumed, .. } => be_here(app, true),
        _ => {}
    });
}

fn start(app: &AppHandle) -> Result<(), Box<dyn Error>> {
    let folder = app.path().app_data_dir()?;
    std::fs::create_dir_all(&folder)?;
    let settings: Settings = keep::read(&folder, keep::SETTINGS);
    let theme = settings.theme;
    let setup = HomesSetup {
        name: name::of_this_phone(),
        app: app.package_info().version.to_string(),
        relay: relay(),
        host: None,
        file: keep::read(&folder, keep::HOMES),
        secrets: keep::secrets(&folder),
        save_file: keep::saver(&folder, keep::HOMES),
        save_secrets: Box::new({
            let folder = folder.clone();
            move |secrets| keep::save_secrets(&folder, secrets)
        }),
        tell: Box::new({
            let app = app.clone();
            move |told| react(&app, told)
        }),
    };
    let homes = {
        let _inside = tauri::async_runtime::handle().inner().enter();
        Homes::start(setup)
    };
    app.manage(Phone {
        homes,
        folder,
        settings: Mutex::new(settings),
        choosing: Default::default(),
        is_here: Default::default(),
        has_asked: Default::default(),
    });
    follow_links(app);
    open(app, theme)?;
    be_here(app, true);
    Ok(())
}

/// Where a typed code is looked for. While trying it out it can be a relay on the same computer.
fn relay() -> Option<Relay> {
    let own = env::var("GUCCIBOT_RELAY").ok().filter(|_| cfg!(debug_assertions));
    own.and_then(|address| address.parse().ok()).or_else(Relay::standard)
}

/// A `guccibot://join/…` link gets into the field for the code, and no further.
fn follow_links(app: &AppHandle) {
    let offer = {
        let app = app.clone();
        move |link: &str| {
            if !app.state::<Phone>().homes.offer(link) {
                warn!("a link that opened the app isn't one to join a home");
            }
        }
    };
    if let Ok(Some(links)) = app.deep_link().get_current() {
        links.iter().for_each(|link| offer(link.as_str()));
    }
    app.deep_link().on_open_url(move |event| event.urls().iter().for_each(|link| offer(link.as_str())));
}

fn open(app: &AppHandle, theme: Theme) -> tauri::Result<WebviewWindow> {
    let begin = format!("window.guccibotPhone = {}", json!({"theme": theme, "isAndroid": cfg!(target_os = "android")}));
    let window = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("main.html".into()))
        .on_navigation(|url| url.scheme() == "tauri" || url.host_str() == Some("tauri.localhost"))
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .initialization_script(begin)
        .initialization_script(include_str!("phone.js"));
    #[cfg(not(target_os = "android"))]
    let window = window.user_agent(AGENT);
    #[cfg(desktop)]
    let window = window.title("GucciBot").inner_size(390.0, 844.0);
    window.build()
}

/// The app came to the front, or the user left it.
fn be_here(app: &AppHandle, is_here: bool) {
    let Some(phone) = app.try_state::<Phone>() else { return };
    if phone.is_here.swap(is_here, Relaxed) == is_here {
        return;
    }
    if is_here {
        phone.homes.wake();
        _ = app.notification().remove_all_active();
    }
    let _inside = tauri::async_runtime::handle().inner().enter();
    let looked = phone.homes.command("act", json!({"act": {"do": "look", "on": is_here}}));
    tauri::async_runtime::spawn(looked);
}

/// Something happened at the home, or with the homes.
fn react(app: &AppHandle, told: Told) {
    let Some(phone) = app.try_state::<Phone>() else { return };
    match told {
        Told::Homes(homes) => {
            if !homes["current"].is_null() {
                ask_for_alerts(app, &phone);
            }
            _ = app.emit("homes", homes);
        }
        Told::View(view) => _ = app.emit("view", commands::on_a_phone(&view, phone.theme())),
        Told::Open(address) => open_link(app, &address),
        Told::Copy(text) => _ = copy(app, text),
        // An app can't come to the front by itself on a phone.
        Told::Front => {}
        Told::Alert => alert(app.clone()),
    }
}

/// Only web pages, as the address can come from a bot.
fn open_link(app: &AppHandle, address: &str) {
    let is_web = tauri::Url::parse(address).is_ok_and(|it| matches!(it.scheme(), "https" | "http"));
    if is_web && let Err(error) = app.opener().open_url(address, None::<&str>) {
        warn!("couldn't open the browser: {error}");
    }
}

fn copy(app: &AppHandle, text: String) -> Result<(), String> {
    app.clipboard().write_text(text).map_err(|error| error.to_string())
}

// MARK: Alerts

/// Asks the system whether alerts may show, once there's a home they can come from.
fn ask_for_alerts(app: &AppHandle, phone: &Phone) {
    if phone.has_asked.swap(true, Relaxed) {
        return;
    }
    let app = app.clone();
    // It waits for the user.
    tauri::async_runtime::spawn_blocking(move || {
        if let Err(error) = app.notification().request_permission() {
            warn!("couldn't ask for alerts: {error}");
        }
    });
}

/// Says which bot has something, for as long as the system lets the app run in the background.
fn alert(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        // The view that says who it was comes right behind.
        tokio::time::sleep(Duration::from_millis(400)).await;
        let phone = app.state::<Phone>();
        if phone.is_here.load(Relaxed) {
            return;
        }
        let view = phone.homes.view();
        let (title, body) = alert_words(view.as_deref().unwrap_or(&Value::Null));
        // The next one takes its place, so they don't pile up.
        let shown = app.notification().builder().id(1).title(title).body(body).icon("ic_alert").show();
        if let Err(error) = shown {
            warn!("couldn't show an alert: {error}");
        }
    });
}

/// Never what the bot said, as a locked phone shows it too.
fn alert_words(view: &Value) -> (String, &'static str) {
    let kinds = [("question", "Has a question for you"), ("finished", "Finished its work"), ("message", "Wrote to you")];
    let bots = view["bots"].as_array().map(Vec::as_slice).unwrap_or_default();
    let found = kinds.iter().find_map(|(kind, words)| {
        let bot = bots.iter().find(|bot| bot["attention"] == *kind)?;
        Some((bot["name"].as_str()?.to_string(), *words))
    });
    found.unwrap_or_else(|| ("GucciBot".into(), "Your bots have something new"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_alert_names_the_bot_that_needs_the_user_most() {
        let view = json!({"bots": [
            {"name": "Ada", "attention": "message"}, {"name": "Max", "attention": "question"}, {"name": "Io", "attention": null},
        ]});
        assert_eq!(alert_words(&view), ("Max".into(), "Has a question for you"));
        assert_eq!(alert_words(&Value::Null).0, "GucciBot");
    }
}
