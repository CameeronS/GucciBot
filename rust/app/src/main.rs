//! GucciBot's windows. Everything they show comes from `bot`.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
#[cfg(debug_assertions)]
mod demo;
mod journal;
#[cfg(any(windows, target_os = "macos"))]
#[cfg_attr(windows, path = "login_windows.rs")]
#[cfg_attr(target_os = "macos", path = "login_mac.rs")]
mod login;
mod menus;
#[cfg(target_os = "macos")]
mod old_name_mac;
mod pictures;
#[cfg(test)]
mod rehearsal;
mod senses;
#[cfg(target_os = "macos")]
mod swift;
mod update;
#[cfg(debug_assertions)]
mod verify;
mod windows;

/// The devices and the speech models. What works on top of them is in `guccibot_home`.
mod voice {
    pub mod ears;
    pub mod line;
    #[cfg(test)]
    mod measure;
    pub mod models;
    pub mod speech;

    use guccibot_home::voice::*;
}

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        mpsc::{Sender, channel},
    },
    thread,
};

use guccibot_core::question::Picked;
#[cfg(all(debug_assertions, feature = "direct"))]
use guccibot_home::mail;
use guccibot_home::{bot, elevenlabs, notion, stand_in, usage, vault, view};
use rfd::AsyncFileDialog;
use tauri::{AppHandle, Emitter, Manager, State, Url, WebviewWindow};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, ShortcutState};

use crate::{
    bot::{Attachment, Change, DeviceId, Home, Seat, Setup},
    view::{Act, View},
};

#[tauri::command]
fn view(seat: State<Seat>) -> View {
    seat.view()
}

#[tauri::command]
fn act(app: AppHandle, act: Act) {
    #[cfg(debug_assertions)]
    if app.try_state::<windows::Demo>().is_some() {
        return act_in_demo(&app, act);
    }
    app.state::<Seat>().act(act)
}

#[tauri::command]
async fn round_skills(app: AppHandle, runner: Option<String>) -> Vec<bot::RoundSkill> {
    let seat = app.state::<Seat>();
    match runner {
        Some(runner) => seat.skills_with(runner).await,
        None => seat.round_skills().await,
    }
}

#[tauri::command]
async fn skill_connections(app: AppHandle, bot: String) -> Result<bot::Connections, String> {
    app.state::<Seat>().skill_connections(bot).await
}

#[tauri::command]
async fn bot_notes(app: AppHandle, bot: String) -> Result<Vec<guccibot_core::notes::Note>, String> {
    app.state::<Seat>().notes(bot).await
}

#[tauri::command]
async fn import_skill(window: WebviewWindow, bot: String) -> Result<bool, String> {
    let dialog = AsyncFileDialog::new().set_parent(&window).set_title("Choose SKILL.md").add_filter("Markdown", &["md"]);
    let Some(file) = dialog.pick_file().await else { return Ok(false) };
    let (name, body) = bot::read_skill(file.path(), true)?;
    window.state::<Seat>().import_skill(bot, name, body).await?;
    Ok(true)
}

#[tauri::command]
async fn set_skill(app: AppHandle, bot: String, name: String, on: bool) -> Result<(), String> {
    app.state::<Seat>().set_skill(bot, name, on).await
}

#[tauri::command]
fn open_window(app: AppHandle, what: &str) {
    windows::show_main(&app, Some(if what == "settings" { "settings" } else { "chat" }))
}

#[tauri::command]
fn show_sidebar(window: WebviewWindow, is_shown: bool) {
    windows::show_sidebar(&window, is_shown)
}

#[tauri::command]
fn open_bar_menu(app: AppHandle, what: &str) {
    _ = menus::open_on_bar(&app, what);
}

#[tauri::command]
fn close_bar(app: AppHandle) {
    windows::close_bar(&app)
}

fn pictures_dialog(window: &WebviewWindow) -> AsyncFileDialog {
    let kinds = ["png", "jpg", "jpeg", "gif", "webp", "tif", "tiff", "bmp"];
    AsyncFileDialog::new().set_parent(window).add_filter("Images", &kinds)
}

/// The user may have chosen something else than a file, such as a folder.
fn read(file: &Path) -> Result<Attachment, String> {
    if !file.is_file() {
        return Err("Choose an image file.".into());
    }
    let data = fs::read(file).map_err(|_| "I couldn’t read that image.")?;
    Ok(Attachment { name: file.file_name().unwrap_or_default().to_string_lossy().into(), data })
}

async fn attach(seat: Seat, files: Vec<PathBuf>) -> Result<(), String> {
    let files = files.iter().map(|file| read(file)).collect::<Result<_, _>>()?;
    seat.attach(files).await;
    Ok(())
}

#[tauri::command]
async fn pick_images(window: WebviewWindow) -> Result<(), String> {
    let Some(files) = pictures_dialog(&window).pick_files().await else { return Ok(()) };
    attach(window.state::<Seat>().inner().clone(), files.into_iter().map(Into::into).collect()).await
}

#[tauri::command]
async fn pick_icon(window: WebviewWindow, bot: String) -> Result<(), String> {
    let Some(file) = pictures_dialog(&window).pick_file().await else { return Ok(()) };
    let picture = read(file.path())?.data;
    window.state::<Seat>().choose_icon(bot, picture).await
}

#[tauri::command]
async fn pick_bot_folder(window: WebviewWindow, bot: String) {
    if let Some(folder) = AsyncFileDialog::new().set_parent(&window).set_title("Choose folder").pick_folder().await {
        window.state::<Seat>().add_bot_folder(bot, folder.into());
    }
}

/// Has the user choose the file Google gave them for their own client, and signs in with it.
#[cfg(feature = "direct")]
#[tauri::command]
async fn pick_gmail_client(window: WebviewWindow) {
    if let Some(file) = stand_in::file() {
        return window.state::<Seat>().connect_gmail(file);
    }
    let dialog = AsyncFileDialog::new().set_parent(&window).add_filter("JSON", &["json"]);
    if let Some(file) = dialog.pick_file().await {
        window.state::<Seat>().connect_gmail(file.into());
    }
}

#[tauri::command]
async fn attach_dropped(app: AppHandle) -> Result<(), String> {
    attach(app.state::<Seat>().inner().clone(), windows::take_dropped()).await
}

/// The text of the file dropped on New Bot.
#[tauri::command(async)]
fn read_dropped() -> Result<String, String> {
    let files = windows::take_dropped();
    let [file] = &files[..] else { return Err("Drop one .json file.".into()) };
    if !file.extension().is_some_and(|it| it.eq_ignore_ascii_case("json")) {
        return Err(format!("{} isn’t a .json file.", file.file_name().unwrap_or_default().to_string_lossy()));
    }
    let text = fs::read_to_string(file).map_err(|_| "Couldn’t read that file.")?;
    // Notepad may put this mark in front. The page leaves it out of the files it reads itself.
    Ok(text.trim_start_matches('\u{feff}').into())
}

#[tauri::command]
async fn import_bundle(app: AppHandle, json: String) -> Result<(), String> {
    app.state::<Seat>().import_bundle(json).await
}

/// Links another computer by its address and secret, or by a code from there. Returns its name.
#[tauri::command]
async fn link_environment(
    app: AppHandle, name: Option<String>, url: Option<String>, secret: Option<String>, code: Option<String>,
) -> Result<String, String> {
    let given = |text: Option<String>| text.unwrap_or_default();
    app.state::<Seat>().link_environment(given(name), given(url), given(secret), given(code)).await
}

#[tauri::command]
async fn paste_image(app: AppHandle, name: String, data: Vec<u8>) {
    app.state::<Seat>().attach(vec![Attachment { name, data }]).await
}

/// Send or Cancel on the card for a bot's question. Cancel picks nothing.
#[tauri::command]
async fn answer_question(window: WebviewWindow, bot: String, picked: Option<Picked>) -> Result<(), String> {
    let seat = window.try_state::<Seat>().ok_or("GucciBot isn't ready yet.")?;
    seat.answer_question(bot, picked).await
}

#[tauri::command]
fn open_link(address: String) {
    if let Ok(address) = Url::parse(&address)
        && matches!(address.scheme(), "https" | "http")
    {
        _ = stand_in::open(address.as_str());
    }
}

#[tauri::command]
fn copy(text: String) -> Result<(), String> {
    arboard::Clipboard::new().and_then(|mut it| it.set_text(text)).map_err(|error| error.to_string())
}

/// Something went wrong in a page. It says what itself, so a broken page can't fill the journal.
#[tauri::command]
fn report(window: WebviewWindow, what: String) {
    let what: String = what.chars().take(2_000).collect();
    log::error!("In the {} window: {what}", window.label());
}

#[tauri::command]
fn show_logs() {
    if let Err(error) = open::that_detached(journal::folder()) {
        log::warn!("Couldn't show the logs: {error}");
    }
}

#[tauri::command]
fn open_microphone_settings() {
    let mac = "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone";
    _ = open::that_detached(if cfg!(target_os = "macos") { mac } else { "ms-settings:privacy-microphone" });
}

#[tauri::command]
fn show_microphone_modes() {
    #[cfg(target_os = "macos")]
    unsafe {
        #[link(name = "AVFoundation", kind = "framework")]
        unsafe extern "C" {}
        const MICROPHONE_MODES: isize = 2;
        let _: () = objc2::msg_send![objc2::class!(AVCaptureDevice), showSystemUserInterface: MICROPHONE_MODES];
    }
}

/// Passes on what happened to the bots.
fn react(app: &AppHandle, change: Change) {
    let to = app.clone();
    _ = app.run_on_main_thread(move || match change {
        Change::View(view) => {
            _ = to.emit("view", &*view);
            _ = menus::show(&to, &view, false);
            windows::show_icon(&to, &view);
            windows::follow_call(&to, view.is_hands_free);
            windows::follow_theme(&to, view.theme);
            windows::follow_locked(&to, &view);
            follow_recording(&to, view.is_recording());
        }
        Change::Level(level) => _ = to.emit("level", level),
        Change::Heard => play_heard(),
        Change::Open(address) => open_link(address),
        Change::Front => windows::show_main(&to, None),
        Change::Alert => windows::flash(&to),
        #[cfg(feature = "direct")]
        Change::Quit => to.exit(0),
    });
}

/// macOS slows down the timers of an app without a window, and the bots' Rounds would start late. The computer can
/// still go to sleep.
#[cfg(target_os = "macos")]
fn stay_on_time() {
    use objc2_foundation::{NSActivityOptions, NSProcessInfo, ns_string};
    let options = NSActivityOptions::UserInitiatedAllowingIdleSystemSleep;
    let activity =
        NSProcessInfo::processInfo().beginActivityWithOptions_reason(options, ns_string!("Bots work in the background"));
    // It lasts until this is dropped, so until the app ends.
    std::mem::forget(activity);
}

/// The sound that tells the user straight away that they were heard.
fn play_heard() {
    #[cfg(target_os = "macos")]
    if let Some(sound) = objc2_app_kit::NSSound::soundNamed(objc2_foundation::ns_string!("Pop")) {
        sound.setVolume(0.35);
        sound.play();
    }
}

/// Has the system tell the app about these keys, also while another app is in front. It waits for the main thread.
fn listen_for(app: &AppHandle, keys: Option<&str>) -> bool {
    let hotkey = app.global_shortcut();
    _ = hotkey.unregister_all();
    let is_given = keys.is_none_or(|keys| hotkey.register(keys).is_ok());
    *HOTKEY.lock().unwrap() = keys.filter(|_| is_given).unwrap_or_default().into();
    is_given
}

static HOTKEY: Mutex<String> = Mutex::new(String::new());

/// While recording, Escape calls it off from any app. The rest of the time other apps need that key.
fn follow_recording(app: &AppHandle, is_recording: bool) {
    static CHANGES: OnceLock<Sender<bool>> = OnceLock::new();
    // Not on the main thread, which registering waits for, and on only one, so the last change wins.
    let changes = CHANGES.get_or_init(|| {
        let (changes, changed) = channel();
        let app = app.clone();
        thread::spawn(move || {
            let mut taken = vec![];
            for is_recording in changed {
                if is_recording != taken.is_empty() {
                    continue;
                }
                let keys = app.global_shortcut();
                taken.drain(..).for_each(|key: String| _ = keys.unregister(key.as_str()));
                if is_recording {
                    taken = escapes(&HOTKEY.lock().unwrap().clone());
                    taken.retain(|key| keys.register(key.as_str()).is_ok());
                }
            }
        });
        changes
    });
    _ = changes.send(is_recording);
}

/// Escape by itself, and together with what's held down for the hotkey.
fn escapes(hotkey: &str) -> Vec<String> {
    let (held, key) = hotkey.rsplit_once('+').unwrap_or_default();
    let keys = if held.is_empty() { vec!["Escape".into()] } else { vec!["Escape".into(), format!("{held}+Escape")] };
    // Someone may have Escape in the hotkey itself.
    if key == "Escape" { vec![] } else { keys }
}

fn main() {
    #[cfg(debug_assertions)]
    let demo = {
        let args: Vec<String> = std::env::args().collect();
        let value = |flag: &str| args.iter().position(|it| it == flag).and_then(|at| args.get(at + 1));
        if let Some(file) = value("--demos") {
            std::fs::write(file, serde_json::to_vec(&demo::shots()).unwrap()).unwrap();
            return;
        }
        if args.iter().any(|it| it == "--try-line") {
            return voice::line::try_out().unwrap_or_else(|error| println!("{error}"));
        }
        value("--demo").map(|name| demo::shots().into_iter().find(|it| it.name == name).expect("a demo with that name"))
    };
    #[cfg(debug_assertions)]
    let is_real = demo.is_none();
    #[cfg(not(debug_assertions))]
    let is_real = true;
    #[cfg(target_os = "macos")]
    if is_real {
        if old_name_mac::rename() {
            return;
        }
        old_name_mac::finish();
    }
    if is_real {
        journal::start();
    }
    let app = tauri::Builder::default().plugin(tauri_plugin_single_instance::init(|app, _, _| react(app, Change::Front)));
    let hotkey = tauri_plugin_global_shortcut::Builder::new().with_handler(|app, keys, event| {
        let is_escape = keys.key == Code::Escape && !HOTKEY.lock().unwrap().ends_with("Escape");
        app.state::<Seat>().act(match event.state {
            ShortcutState::Pressed if is_escape => Act::CancelRecording,
            ShortcutState::Released if is_escape => return,
            ShortcutState::Pressed => Act::Talk,
            ShortcutState::Released => Act::SendRecording,
        });
    });
    let app = app.plugin(hotkey.build()).plugin(tauri_plugin_updater::Builder::new().build());
    #[cfg(windows)]
    let app = {
        use tauri_plugin_window_state::{Builder, StateFlags};
        let flags = StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED;
        app.plugin(Builder::new().with_state_flags(flags).with_filter(|window| window == "main").build())
    };
    // WebKit would load it again by itself, but then nobody hears of the crash. With this, that's up to us.
    #[cfg(target_os = "macos")]
    let app = app.on_web_content_process_terminate(|page| {
        log::error!("The page in the {} window crashed, so it loads again", page.label());
        _ = page.reload();
    });
    let app = app
        .register_uri_scheme_protocol("guccibot", |context, request| {
            pictures::answer(&context.app_handle().state::<Seat>(), request.uri().path())
        })
        .invoke_handler(tauri::generate_handler![
            view,
            act,
            round_skills,
            skill_connections,
            bot_notes,
            import_skill,
            set_skill,
            open_window,
            open_bar_menu,
            close_bar,
            show_sidebar,
            pick_images,
            pick_icon,
            pick_bot_folder,
            #[cfg(feature = "direct")]
            pick_gmail_client,
            attach_dropped,
            read_dropped,
            import_bundle,
            link_environment,
            paste_image,
            answer_question,
            open_link,
            copy,
            report,
            show_logs,
            open_microphone_settings,
            show_microphone_modes,
            commands::notion::notion_connections,
            commands::notion::notion_connect,
            commands::notion::notion_cancel,
            commands::elevenlabs::elevenlabs_settings,
            commands::elevenlabs::set_elevenlabs,
            commands::elevenlabs::forget_elevenlabs,
            commands::vault::vault_names,
            commands::vault::vault_links,
            commands::vault::set_vault_link,
            commands::vault::vault_grants,
            commands::vault::grant_destination,
            commands::vault::revoke_destination,
            commands::vault::save_secret,
            commands::vault::forget_secret,
            commands::vault::answer_secret,
            commands::usage,
            update::update_state,
            update::check_update,
            update::install_update
        ])
        .on_menu_event(|app, event| menus::choose(app, &event.id().0))
        .on_window_event(windows::on_event)
        .setup(move |app| {
            let app = app.handle();
            #[cfg(target_os = "macos")]
            app.set_menu(menus::menu_bar(app)?)?;
            #[cfg(debug_assertions)]
            if let Some(shot) = demo {
                return show_demo(app, shot);
            }
            let notice = journal::begin(app);
            #[cfg(unix)]
            journal::heed_signals(app);
            #[cfg(target_os = "macos")]
            journal::heed_quitting(app);
            #[cfg(target_os = "macos")]
            stay_on_time();
            // Before anything reads a secret.
            if !stand_in::is_on() {
                vault::copy_over(&guccibot_core::place::support());
            }
            let (to, system) = (app.clone(), app.clone());
            let elevenlabs = commands::elevenlabs::start(app);
            app.manage(vault::BotVault::system());
            #[cfg(any(windows, target_os = "macos"))]
            let launch_at_login = Some(bot::LaunchAtLogin { is_on: login::enabled, set: login::set });
            #[cfg(not(any(windows, target_os = "macos")))]
            let launch_at_login = None;
            let hotkey = Arc::new(move |keys: Option<&str>| listen_for(&system, keys));
            let senses = bot::Senses { hotkey, copy: Arc::new(copy), launch_at_login, ..senses::real(Some(elevenlabs)) };
            let setup = Setup::real();
            #[cfg(target_os = "macos")]
            setup.take_over(|| swift::saved().map(|it| it.settings()));
            let home = Home::start(setup, notice);
            let seat = home.sit(DeviceId::Home, senses, move |change| react(&to, change));
            let view = seat.view();
            app.manage(home);
            app.manage(seat);
            #[cfg(debug_assertions)]
            verify::start(app);
            update::start(app);
            menus::show(app, &view, false)?;
            windows::make_bar(app)?;
            Ok(windows::open_main(app, None)?)
        })
        .build(tauri::generate_context!())
        .unwrap();
    app.run(move |_app, event| match event {
        // A click on the Dock icon.
        #[cfg(target_os = "macos")]
        tauri::RunEvent::Reopen { .. } => windows::show_main(_app, None),
        tauri::RunEvent::Exit if is_real => journal::end(),
        _ => {}
    });
}

/// Ends the bots' programs, and the app once they're gone.
fn quit(app: &AppHandle) {
    // A demo has no bots.
    #[cfg(feature = "direct")]
    if let Some(home) = app.try_state::<Home>() {
        drop(home.quit());
    }
    #[cfg(not(feature = "direct"))]
    app.exit(0)
}

/// A demo has no bots to do anything, but the app's own look can be tried out.
#[cfg(debug_assertions)]
fn act_in_demo(app: &AppHandle, act: Act) {
    let view = app.state::<Seat>().restyled(|view| match act {
        Act::ChooseTheme { theme } => view.theme = theme,
        Act::ChooseAppIcon { icon } => view.app_icon = icon,
        _ => {}
    });
    react(app, Change::View(Box::new(view)));
}

/// Shows one screen in a made-up state.
#[cfg(debug_assertions)]
fn show_demo(app: &AppHandle, shot: demo::Shot) -> Result<(), Box<dyn std::error::Error>> {
    let page = serde_json::to_value(&shot)?;
    app.manage(Seat::showing(shot.view.clone()));
    verify::start(app);
    app.manage(windows::Demo(page.clone()));
    menus::show(app, &shot.view, false)?;
    windows::make_bar(app)?;
    match page["page"].as_str() {
        Some("bar") => windows::show_bar(app),
        _ => windows::open_main(app, None)?,
    }
    windows::show_icon(app, &shot.view);
    windows::follow_call(app, shot.view.is_hands_free);
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn escape_also_counts_while_the_hotkey_is_held() {
        assert_eq!(super::escapes("Control+Alt+Space"), ["Escape", "Control+Alt+Escape"]);
        assert_eq!(super::escapes("F5"), ["Escape"]);
        assert!(super::escapes("Control+Escape").is_empty());
    }
}
