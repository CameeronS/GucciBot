//! GucciBot's windows. Everything they show comes from `bot`.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bots;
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
mod waking;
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

#[cfg(all(debug_assertions, feature = "direct"))]
use guccibot_home::mail;
use guccibot_home::{bot, elevenlabs, stand_in, vault, view};
use guccibot_homes::File;
use rfd::AsyncFileDialog;
use serde_json::{Value, json};
use tauri::{AppHandle, Manager, Url, WebviewWindow};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, ShortcutState};

use crate::{
    bot::{DeviceId, Home, Setup},
    bots::Bots,
};

/// The file the user picks.
async fn picked(dialog: AsyncFileDialog) -> Option<PathBuf> {
    if let Some(file) = stand_in::file() {
        return Some(file);
    }
    dialog.pick_file().await.map(Into::into)
}

#[tauri::command]
async fn import_skill(window: WebviewWindow, at: Value, bot: String) -> Result<bool, String> {
    let dialog = AsyncFileDialog::new().set_parent(&window).set_title("Choose SKILL.md").add_filter("Markdown", &["md"]);
    let Some(file) = picked(dialog).await else { return Ok(false) };
    let bots = bots::of(window.app_handle());
    let (name, body) = bot::read_skill(&file, bots.are_here())?;
    let given = bots.give("import_skill", json!({"at": at, "bot": bot, "name": name}), File::new("SKILL.md", body.into_bytes()));
    given.await?;
    Ok(true)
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
fn read(file: &Path) -> Result<File, String> {
    if !file.is_file() {
        return Err("Choose an image file.".into());
    }
    let data = fs::read(file).map_err(|_| "I couldn’t read that image.")?;
    Ok(File::new(&file.file_name().unwrap_or_default().to_string_lossy(), data))
}

/// Adds pictures to the draft, in this order. `at` as in [`Bots::answer`].
async fn attach(app: &AppHandle, at: Value, files: Vec<PathBuf>) -> Result<(), String> {
    let files = files.iter().map(|file| read(file)).collect::<Result<Vec<_>, _>>()?;
    let give = |file| bots::of(app).give("paste_image", json!({"at": at}), file);
    let given: Vec<_> = files.into_iter().map(give).collect();
    for given in given {
        given.await?;
    }
    Ok(())
}

#[tauri::command]
async fn pick_images(window: WebviewWindow, at: Value) -> Result<(), String> {
    let files = match stand_in::file() {
        Some(file) => vec![file],
        None => pictures_dialog(&window).pick_files().await.into_iter().flatten().map(Into::into).collect(),
    };
    attach(window.app_handle(), at, files).await
}

#[tauri::command]
async fn pick_icon(window: WebviewWindow, at: Value, bot: String) -> Result<Value, String> {
    let Some(file) = picked(pictures_dialog(&window)).await else { return Ok(Value::Null) };
    let given = bots::of(window.app_handle()).give("pick_icon", json!({"at": at, "bot": bot}), read(&file)?);
    given.await
}

#[tauri::command]
async fn pick_bot_folder(window: WebviewWindow, bot: String) {
    if let Some(folder) = AsyncFileDialog::new().set_parent(&window).set_title("Choose folder").pick_folder().await {
        bots::of(window.app_handle()).own().add_bot_folder(bot, folder.into());
    }
}

/// Has the user choose the file Google gave them for their own client, and signs in with it.
#[cfg(feature = "direct")]
#[tauri::command]
async fn pick_gmail_client(window: WebviewWindow) {
    let dialog = AsyncFileDialog::new().set_parent(&window).add_filter("JSON", &["json"]);
    if let Some(file) = picked(dialog).await {
        bots::of(window.app_handle()).own().connect_gmail(file);
    }
}

#[tauri::command]
async fn attach_dropped(app: AppHandle, at: Value) -> Result<(), String> {
    attach(&app, at, windows::take_dropped()).await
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
async fn paste_image(app: AppHandle, at: Value, name: String, data: Vec<u8>) -> Result<Value, String> {
    let given = bots::of(&app).give("paste_image", json!({"at": at}), File::new(&name, data));
    given.await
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
    // A copy that's being verified would take them from the app that the user has on this Mac.
    if cfg!(target_os = "macos") && stand_in::is_on() {
        return true;
    }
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

/// A copy that's being verified has an identifier of its own. Otherwise it would find the user's app running, bring that
/// to the front and quit.
fn context() -> tauri::Context {
    #[allow(unused_mut)]
    let mut context = tauri::generate_context!();
    #[cfg(debug_assertions)]
    if let Some(identifier) = stand_in::identifier() {
        context.config_mut().identifier = identifier;
    }
    context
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
    let app = tauri::Builder::default().plugin(tauri_plugin_single_instance::init(|app, args, _| {
        windows::show_main(app, None);
        args.iter().skip(1).for_each(|link| bots::open(app, link));
    }));
    let hotkey = tauri_plugin_global_shortcut::Builder::new().with_handler(|app, keys, event| {
        let is_escape = keys.key == Code::Escape && !HOTKEY.lock().unwrap().ends_with("Escape");
        let act = match event.state {
            ShortcutState::Pressed if is_escape => "cancelRecording",
            ShortcutState::Released if is_escape => return,
            ShortcutState::Pressed => "talk",
            ShortcutState::Released => "sendRecording",
        };
        if let Some(bots) = app.try_state::<Bots>() {
            bots.voice(act);
        }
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
        .register_asynchronous_uri_scheme_protocol("guccibot", |context, request, answer| {
            pictures::answer(&bots::of(context.app_handle()), request.uri().path(), answer)
        })
        .invoke_handler(bots::before(tauri::generate_handler![
            import_skill,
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
            paste_image,
            open_link,
            copy,
            report,
            show_logs,
            open_microphone_settings,
            show_microphone_modes,
            commands::elevenlabs::elevenlabs_settings,
            commands::elevenlabs::set_elevenlabs,
            commands::elevenlabs::forget_elevenlabs,
            update::update_state,
            update::check_update,
            update::install_update
        ]))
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
            #[cfg(any(windows, target_os = "macos"))]
            let launch_at_login = Some(bot::LaunchAtLogin { is_on: login::enabled, set: login::set });
            #[cfg(not(any(windows, target_os = "macos")))]
            let launch_at_login = None;
            let hotkey = Arc::new(move |keys: Option<&str>| listen_for(&system, keys));
            // For while the windows show the bots of another home. It has its own line, as each one counts its sentences.
            let (sounds, heard) = (senses::real(Some(elevenlabs.clone())), app.clone());
            let senses = bot::Senses { hotkey, copy: Arc::new(copy), launch_at_login, ..senses::real(Some(elevenlabs)) };
            let setup = Setup::real();
            // A copy that's being verified leaves the user's own settings alone.
            #[cfg(target_os = "macos")]
            if !stand_in::is_on() {
                setup.take_over(|| swift::saved().map(|it| it.settings()));
            }
            let hear = move |change| bots::with(&heard, |bots| bots.hear_there(change));
            let sound = Arc::new(guccibot_home::JoinedSound::start(&setup, sounds, hear));
            let home = Home::start(setup, notice);
            let seat = home.sit(DeviceId::Home, senses, move |change| bots::with(&to, |bots| bots.hear(change)));
            app.manage(Bots::start(app, home, seat, sound));
            bots::open_early(app);
            waking::start(app);
            #[cfg(debug_assertions)]
            verify::start(app);
            update::start(app);
            menus::show(app, &bots::of(app).shown(), false)?;
            windows::make_bar(app)?;
            Ok(windows::open_main(app, None)?)
        })
        .build(context())
        .unwrap();
    app.run(move |_app, event| match event {
        // A click on the Dock icon.
        #[cfg(target_os = "macos")]
        tauri::RunEvent::Reopen { .. } => windows::show_main(_app, None),
        #[cfg(target_os = "macos")]
        tauri::RunEvent::Opened { urls } => urls.iter().for_each(|link| bots::open(_app, link.as_str())),
        tauri::RunEvent::Exit if is_real => journal::end(),
        _ => {}
    });
}

/// Ends the bots' programs, and the app once they're gone.
fn quit(app: &AppHandle) {
    // A demo has no bots.
    #[cfg(feature = "direct")]
    if let Some(home) = bots::of(app).home() {
        drop(home.quit());
    }
    #[cfg(not(feature = "direct"))]
    app.exit(0)
}

/// Shows one screen in a made-up state.
#[cfg(debug_assertions)]
fn show_demo(app: &AppHandle, shot: demo::Shot) -> Result<(), Box<dyn std::error::Error>> {
    let page = serde_json::to_value(&shot)?;
    app.manage(Bots::showing(app, shot.view.clone()));
    verify::start(app);
    app.manage(windows::Demo(page.clone()));
    let shown = bots::of(app).shown();
    menus::show(app, &shown, false)?;
    windows::make_bar(app)?;
    match page["page"].as_str() {
        Some("bar") => windows::show_bar(app),
        _ => windows::open_main(app, None)?,
    }
    windows::show_icon(app, &shown);
    windows::follow_call(app, shown.is_hands_free);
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
