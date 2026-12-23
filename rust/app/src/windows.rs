//! The chat and the call bar, which floats over every app during a call and while the chat is away,
//! unless the user closes it.
//! All of this runs on the main thread.

use std::{
    mem,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread,
    time::Duration,
};

use serde_json::json;
use tauri::{
    AppHandle, DragDropEvent, Emitter, Manager, Monitor, PhysicalPosition, PhysicalSize, Theme, UserAttentionType, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder, Window, WindowEvent, Wry,
    webview::{Color, NewWindowResponse, PageLoadEvent},
};

use crate::{
    bot::{app_icon, face},
    bots::{self, Shown},
    journal, menus, update,
    view::{self, AppIcon, Icon, Phase},
};

type Builder<'a> = WebviewWindowBuilder<'a, Wry, AppHandle>;

/// What a page gets as `window.demo`.
#[cfg(debug_assertions)]
pub struct Demo(pub serde_json::Value);

/// A hidden window for the page with the same name, which can't leave for another one.
fn page<'a>(app: &'a AppHandle, name: &str) -> Builder<'a> {
    let window = WebviewWindowBuilder::new(app, name, WebviewUrl::App(format!("{name}.html").into()))
        .visible(false)
        .browser_accelerator_keys(false)
        .on_navigation(|url| {
            url.scheme() == "tauri"
                || url.host_str() == Some("tauri.localhost")
                || (cfg!(debug_assertions) && url.scheme() == "http" && url.host_str() == Some("127.0.0.1"))
        })
        .on_new_window(|_, _| NewWindowResponse::Deny);
    #[cfg(debug_assertions)]
    if let Some(demo) = app.try_state::<Demo>() {
        return window.initialization_script(format!("window.demo = {}", demo.0));
    }
    window
}

/// Opens a window whose page goes up to its top edge. On a Mac the system's buttons sit on top of the page,
/// on Windows the page draws them.
fn open(app: &AppHandle, window: Builder) -> tauri::Result<WebviewWindow> {
    let window = window.theme(chosen(bots::of(app).shown().theme));
    #[cfg(target_os = "macos")]
    let window = window.title_bar_style(tauri::TitleBarStyle::Overlay).hidden_title(true);
    #[cfg(windows)]
    let window = window.decorations(false).shadow(true).center();
    let shown = window.on_page_load(|window, load| {
        if load.event() == PageLoadEvent::Finished {
            // A page that crashed loads again by itself, also after the user quit.
            if !is_in_background() {
                front(&window);
            }
        }
    });
    let window = shown.build()?;
    paint(&window, window.theme()?);
    Ok(window)
}

/// None follows the system.
fn chosen(theme: view::Theme) -> Option<Theme> {
    match theme {
        view::Theme::System => None,
        view::Theme::Light => Some(Theme::Light),
        view::Theme::Dark => Some(Theme::Dark),
    }
}

/// Only the main window, as the bar has to hear when the system changes to redraw the tray icon.
pub fn follow_theme(app: &AppHandle, theme: view::Theme) {
    static APPLIED: Mutex<Option<view::Theme>> = Mutex::new(None);
    if APPLIED.lock().unwrap().replace(theme) == Some(theme) {
        return;
    }
    if let Some(window) = app.get_webview_window("main") {
        _ = window.set_theme(chosen(theme));
    }
}

/// The color behind the page, `--shell` in base.css, seen before it's drawn and at the edges while resizing.
fn paint(window: &WebviewWindow, theme: Theme) {
    let color = if theme == Theme::Dark { Color(12, 12, 14, 255) } else { Color(242, 242, 243, 255) };
    _ = window.set_background_color(Some(color));
}

fn front(window: &WebviewWindow) {
    _ = window.unminimize();
    _ = window.show();
    _ = window.set_focus();
    _ = window.emit_to(window.label(), "window-hidden", false);
}

const LOWEST: f64 = 472.;

/// Makes room for the list of bots next to the conversation.
pub fn show_sidebar(window: &WebviewWindow, is_shown: bool) {
    let least = if is_shown { 582. } else { 400. };
    _ = window.set_min_size(Some(tauri::LogicalSize::new(least, LOWEST)));
}

pub fn open_main(app: &AppHandle, panel: Option<&str>) -> tauri::Result<()> {
    let window = page(app, "main").title("GucciBot").inner_size(1040., 720.).min_inner_size(400., LOWEST);
    #[cfg(target_os = "macos")]
    let window = window.traffic_light_position(tauri::LogicalPosition::new(20., 29.));
    // A cold open precedes the page's menu listener.
    let window = match panel {
        Some(name) => window.initialization_script(format!("window.initialPanel = {}", json!(name))),
        None => window,
    };
    let _chat = open(app, window)?;
    // A new window starts with the app's own icon.
    #[cfg(windows)]
    {
        *WORN.lock().unwrap() = None;
    }
    // The plugin that remembers its place on Windows would take a full screen for its usual size. The name is the
    // Swift app's, so the chat opens where that one was.
    #[cfg(target_os = "macos")]
    {
        let name = objc2_foundation::ns_string!("main");
        ns_window(&_chat).setFrameUsingName(name);
        ns_window(&_chat).setFrameAutosaveName(name);
    }
    Ok(())
}

/// What the Dock or the taskbar shows, and the bot's own look if it's the bot.
static WORN: Mutex<Option<(AppIcon, Option<Icon>)>> = Mutex::new(None);

/// The Dock and the taskbar show the icon the user chose while the app is open.
pub fn show_icon(app: &AppHandle, shown: &Shown) {
    let bot = shown.bot().filter(|_| shown.app_icon == AppIcon::Bot);
    let new = (shown.app_icon, bot.map(|bot| bot.look()));
    {
        let mut worn = WORN.lock().unwrap();
        if worn.as_ref() == Some(&new) {
            return;
        }
        *worn = Some(new.clone());
    }
    match (shown.app_icon, bot) {
        (AppIcon::Color(color), _) => wear(app, Some(app_icon(color).into())),
        (AppIcon::Bot, None) => wear(app, None),
        (AppIcon::Bot, Some(bot)) if bot.icon.is_none() => wear(app, face(bot.appearance)),
        // It may have to come from the computer that the bot lives on.
        (AppIcon::Bot, Some(bot)) => {
            let (app, face) = (app.clone(), face(bot.appearance));
            let picture = bots::of(&app).picture("icon", bot.id.clone());
            tauri::async_runtime::spawn(async move {
                let picture = picture.await.map(|picture| picture.data);
                let to = app.clone();
                _ = app.run_on_main_thread(move || {
                    let mut worn = WORN.lock().unwrap();
                    if worn.as_ref() != Some(&new) {
                        return;
                    }
                    if picture.is_none() {
                        // The next view tries again.
                        *worn = None;
                    }
                    drop(worn);
                    wear(&to, picture.or(face));
                });
            });
        }
    }
}

/// None is the app's own icon.
#[cfg_attr(target_os = "macos", allow(unused_variables))]
fn wear(app: &AppHandle, icon: Option<Arc<[u8]>>) {
    #[cfg(target_os = "macos")]
    unsafe {
        use objc2::{AnyThread, MainThreadMarker};
        use objc2_app_kit::{NSApplication, NSImage};
        let Some(main) = MainThreadMarker::new() else { return };
        let icon = icon.and_then(|png| NSImage::initWithData(NSImage::alloc(), &objc2_foundation::NSData::with_bytes(&png)));
        NSApplication::sharedApplication(main).setApplicationIconImage(icon.as_deref());
    }
    #[cfg(windows)]
    if let Some(chat) = app.get_webview_window("main") {
        let picture = icon.and_then(|png| image::load_from_memory(&png).ok());
        // Windows makes it smaller itself, but not well when it's much too large.
        let own = picture.map(|it| it.resize(64, 64, image::imageops::FilterType::CatmullRom).into_rgba8());
        let own = own.map(|it| tauri::image::Image::new_owned(it.to_vec(), it.width(), it.height()));
        if let Some(icon) = own.or_else(|| app.default_window_icon().cloned().map(|it| it.to_owned())) {
            _ = chat.set_icon(icon);
            // That's only the small one, and the taskbar wants a large one.
            if let Ok(window) = chat.hwnd() {
                use windows_sys::Win32::UI::WindowsAndMessaging::{ICON_BIG, ICON_SMALL, SendMessageW, WM_GETICON, WM_SETICON};
                unsafe {
                    let icon = SendMessageW(window.0, WM_GETICON, ICON_SMALL as usize, 0);
                    SendMessageW(window.0, WM_SETICON, ICON_BIG as usize, icon);
                }
            }
        }
    }
}

/// Whether the user quit on a Mac, which leaves the bots running with only the icon in the menu bar.
static IS_IN_BACKGROUND: AtomicBool = AtomicBool::new(false);

pub fn is_in_background() -> bool {
    IS_IN_BACKGROUND.load(Relaxed)
}

/// What Quit does on a Mac: everything the user sees goes away, and the bots go on.
#[cfg(target_os = "macos")]
pub fn go_to_background(app: &AppHandle) {
    if IS_IN_BACKGROUND.swap(true, Relaxed) {
        return;
    }
    log::info!("The user quit, so GucciBot runs on in the background");
    let bots = bots::of(app);
    bots.hush();
    bots.hush_there();
    if let Some(chat) = app.get_webview_window("main")
        && !put_away(&chat.as_ref().window())
    {
        _ = chat.destroy();
    }
    hide_bar(app);
    _ = menus::show(app, &bots.shown(), false);
    // Hiding the whole app gives the keyboard back to the one the user was in before.
    _ = app.hide();
    _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
}

#[cfg(target_os = "macos")]
fn leave_background(app: &AppHandle) {
    if !IS_IN_BACKGROUND.swap(false, Relaxed) {
        return;
    }
    _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);
    _ = app.show();
    let shown = bots::of(app).shown();
    _ = menus::show(app, &shown, false);
    // The Dock makes a new icon, which starts as the app's own.
    *WORN.lock().unwrap() = None;
    show_icon(app, &shown);
}

/// Brings the main window forward. Without a menu action, keep the current screen.
pub fn show_main(app: &AppHandle, panel: Option<&'static str>) {
    #[cfg(target_os = "macos")]
    leave_background(app);
    chat_is_back(app);
    if let Some(chat) = app.get_webview_window("main") {
        if let Some(name) = panel {
            _ = app.emit_to("main", "menu", name);
        }
        front(&chat);
    } else if cfg!(windows) {
        // Windows can't make a window while it's telling the app about a click.
        let app = app.clone();
        thread::spawn(move || open_main(&app, panel));
    } else {
        _ = open_main(app, panel);
    }
}

/// Flashes the taskbar button or bounces the Dock icon, while the chat is open behind other windows.
pub fn flash(app: &AppHandle) {
    let Some(chat) = app.get_webview_window("main") else { return };
    if chat.is_visible().unwrap_or(false) && !is_looking(&chat.as_ref().window()) {
        _ = chat.request_user_attention(Some(UserAttentionType::Informational));
    }
}

fn is_hidden(window: &Window) -> bool {
    !window.is_visible().unwrap_or(false) || window.is_minimized().unwrap_or(true)
}

fn is_looking(window: &Window) -> bool {
    !is_hidden(window) && is_focused(window)
}

fn is_focused(window: &Window) -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
        window.hwnd().is_ok_and(|it| unsafe { GetForegroundWindow() } == it.0)
    }
    #[cfg(not(windows))]
    window.is_focused().unwrap_or(false)
}

/// Hides the chat while the app runs on. False if it has to close for real: a hidden full-screen window leaves an
/// empty screen behind.
fn put_away(window: &Window) -> bool {
    let app = window.app_handle();
    let bots = bots::of(app);
    bots.look(false);
    let shown = bots.shown();
    let can_hide = !window.is_fullscreen().unwrap_or(false);
    if can_hide {
        // The user can close the bar too, and without the tray icon only the taskbar would be left.
        let needs_taskbar = cfg!(windows) && shown.is_hands_free && !shown.shows_in_tray;
        _ = if needs_taskbar { window.minimize() } else { window.hide() };
        _ = app.emit_to("main", "window-hidden", true);
    }
    if shown.phase == Phase::Dictating {
        bots.voice("finishDictation");
    }
    can_hide
}

pub fn on_event(window: &Window, event: &WindowEvent) {
    let app = window.app_handle();
    #[cfg(target_os = "macos")]
    if window.label() != "bar" {
        follow_front(app, is_in_front(app));
    }
    // Worked out afresh rather than taken from the event: on Windows the page inside has the focus, so the window
    // hears it lost it while it's still in front, and minimizing may say nothing at all.
    if window.label() == "main" && matches!(event, WindowEvent::Focused(_) | WindowEvent::Resized(_)) {
        // WebView2 can still report document.visibilityState as visible while minimized.
        let hidden = is_hidden(window);
        _ = app.emit_to("main", "window-hidden", hidden);
        bots::of(app).look(!hidden && is_focused(window));
    }
    match (window.label(), event) {
        ("main", WindowEvent::CloseRequested { api, .. }) => {
            if put_away(window) {
                api.prevent_close();
            }
            let shown = bots::of(app).shown();
            if shown.is_hands_free {
                show_bar(app)
            } else if cfg!(windows) && !shown.shows_in_tray {
                // Nothing would be left on the screen to open or quit it with. A Mac has the Dock.
                journal::closing("the user closed its window, and it has no tray icon");
                crate::quit(app)
            } else {
                hide_bar(app)
            }
        }
        ("main", WindowEvent::Focused(true)) => {
            update::recheck(app);
            bots::of(app).wake();
            chat_is_back(app)
        }
        #[cfg(windows)]
        ("main", WindowEvent::Resized(_)) if window.is_minimized().unwrap_or(false) && !IS_CLOSED.load(Relaxed) => show_bar(app),
        ("main", WindowEvent::DragDrop(files)) => match files {
            DragDropEvent::Enter { paths, .. } if !paths.is_empty() => _ = app.emit_to("main", "dropping", true),
            DragDropEvent::Leave => _ = app.emit_to("main", "dropping", false),
            DragDropEvent::Drop { paths, .. } if !paths.is_empty() => {
                _ = app.emit_to("main", "dropping", false);
                *DROPPED.lock().unwrap() = paths.clone();
                _ = app.emit_to("main", "dropped", ());
            }
            _ => {}
        },
        ("bar", WindowEvent::ThemeChanged(_)) => _ = menus::show(app, &bots::of(app).shown(), true),
        (name, WindowEvent::ThemeChanged(theme)) => {
            if let Some(window) = app.get_webview_window(name) {
                paint(&window, *theme);
            }
        }
        ("bar", WindowEvent::Moved(_)) => follow_drag(app),
        _ => {}
    }
}

/// What the user dropped on the window last. It waits here for the page, which knows what they dropped it on.
static DROPPED: Mutex<Vec<PathBuf>> = Mutex::new(vec![]);

pub fn take_dropped() -> Vec<PathBuf> {
    mem::take(&mut DROPPED.lock().unwrap())
}

/// Makes the bar, hidden. It's there from the start, so it can appear at once.
pub fn make_bar(app: &AppHandle) -> tauri::Result<()> {
    let bar = page(app, "bar")
        .title("GucciBot Call")
        .inner_size(376., 62.)
        .decorations(false)
        .transparent(true)
        .shadow(cfg!(target_os = "macos"))
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focusable(false)
        .focused(false)
        .accept_first_mouse(true)
        .build()?;
    #[cfg(target_os = "macos")]
    {
        use objc2::{ClassType, ffi::object_setClass, msg_send, runtime::NSObjectProtocol, sel};
        use objc2_app_kit::{NSPanel, NSWindowCollectionBehavior as Behavior, NSWindowStyleMask};
        let window = ns_window(&bar);
        // Only a panel takes clicks without bringing its app to the front, and Tauri makes plain windows. A panel
        // is a window with nothing added, so one can become the other.
        unsafe { object_setClass((&raw const *window).cast_mut().cast(), NSPanel::class()) };
        window.setStyleMask(window.styleMask() | NSWindowStyleMask::NonactivatingPanel);
        // That style only counts for a new window. This is what it does then.
        let prevents_activation = sel!(_setPreventsActivation:);
        if window.respondsToSelector(prevents_activation) {
            let _: () = unsafe { msg_send![window, _setPreventsActivation: true] };
        }
        window.setHidesOnDeactivate(false);
        window.setCollectionBehavior(Behavior::CanJoinAllSpaces | Behavior::FullScreenAuxiliary | Behavior::IgnoresCycle);
        when_minimized(app);
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        let window = bar.hwnd()?.0;
        // Tool windows are on every desktop and not in the window switcher.
        SetWindowLongPtrW(window, GWL_EXSTYLE, GetWindowLongPtrW(window, GWL_EXSTYLE) | WS_EX_TOOLWINDOW as isize);
        when_front_changes(app);
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn ns_window(window: &WebviewWindow) -> &objc2_app_kit::NSWindow {
    unsafe { &*window.ns_window().unwrap().cast() }
}

/// Tauri doesn't tell on a Mac. Only the chat can be minimized.
#[cfg(target_os = "macos")]
fn when_minimized(app: &AppHandle) {
    use objc2_foundation::NSNotificationCenter;
    let app = app.clone();
    let show = block2::RcBlock::new(move |_| {
        _ = app.emit_to("main", "window-hidden", true);
        follow_front(&app, is_in_front(&app));
        if !IS_CLOSED.load(Relaxed) {
            show_bar(&app);
        }
    });
    unsafe {
        let name = objc2_app_kit::NSWindowDidMiniaturizeNotification;
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(Some(name), None, None, &show);
    }
}

/// Tells which window comes to the front. Asking for it is too early when Windows or Tauri says something changed: it
/// may still be the last one.
#[cfg(windows)]
fn when_front_changes(app: &AppHandle) {
    use std::sync::{
        OnceLock,
        mpsc::{Sender, channel},
    };
    use windows_sys::Win32::{
        Foundation::HWND,
        UI::{
            Accessibility::{HWINEVENTHOOK, SetWinEventHook},
            WindowsAndMessaging::{EVENT_SYSTEM_FOREGROUND, WINEVENT_OUTOFCONTEXT},
        },
    };
    static CHANGES: OnceLock<Sender<usize>> = OnceLock::new();
    unsafe extern "system" fn tell(_: HWINEVENTHOOK, _: u32, window: HWND, _: i32, _: i32, _: u32, _: u32) {
        _ = CHANGES.get().map(|changes| changes.send(window as usize));
    }
    let (changes, changed) = channel();
    _ = CHANGES.set(changes);
    let (event, any) = (EVENT_SYSTEM_FOREGROUND, 0);
    unsafe { SetWinEventHook(event, event, std::ptr::null_mut(), Some(tell), any, any, WINEVENT_OUTOFCONTEXT) };
    let app = app.clone();
    // Through another thread, as Windows may tell while Tauri is in the middle of something.
    thread::spawn(move || {
        for window in changed {
            let to = app.clone();
            _ = app.run_on_main_thread(move || {
                let is = |name| {
                    let handle = to.get_webview_window(name).and_then(|it| it.hwnd().ok());
                    handle.is_some_and(|it| it.0 as usize == window)
                };
                // A click on the bar puts it in front for a moment.
                if !is("bar") {
                    follow_front(&to, is("main"));
                }
            });
        }
    });
}

/// Whether the user closed the bar. That lasts until they next leave GucciBot.
static IS_CLOSED: AtomicBool = AtomicBool::new(false);

static IS_IN_FRONT: AtomicBool = AtomicBool::new(false);

#[cfg(target_os = "macos")]
fn is_in_front(app: &AppHandle) -> bool {
    app.get_webview_window("main").is_some_and(|it| is_looking(&it.as_ref().window()))
}

/// Brings back a bar the user closed, once they leave GucciBot for another app.
fn follow_front(app: &AppHandle, is_in_front: bool) {
    let has_left = IS_IN_FRONT.swap(is_in_front, Relaxed) && !is_in_front;
    if has_left && IS_CLOSED.swap(false, Relaxed) && (bots::of(app).shown().is_hands_free || is_chat_minimized(app)) {
        show_bar(app);
    }
}

pub fn close_bar(app: &AppHandle) {
    IS_CLOSED.store(true, Relaxed);
    hide_bar(app);
}

pub fn show_bar(app: &AppHandle) {
    IS_CLOSED.store(false, Relaxed);
    raise_bar(app);
}

/// Tauri's own way to show a window would take the keyboard from the app the user is typing in.
fn raise_bar(app: &AppHandle) {
    let Some(bar) = app.get_webview_window("bar") else { return };
    if !bar.is_visible().unwrap_or(false) {
        place(&bar);
    }
    #[cfg(target_os = "macos")]
    {
        // Nothing of a hidden app shows, and Quit hides it. The hotkey still works then.
        if is_in_background()
            && let Some(main) = objc2::MainThreadMarker::new()
        {
            objc2_app_kit::NSApplication::sharedApplication(main).unhideWithoutActivation();
        }
        ns_window(&bar).orderFrontRegardless();
        ns_window(&bar).invalidateShadow();
    }
    #[cfg(windows)]
    show_window(&bar, windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNOACTIVATE);
}

fn hide_bar(app: &AppHandle) {
    let Some(bar) = app.get_webview_window("bar") else { return };
    #[cfg(target_os = "macos")]
    ns_window(&bar).orderOut(None);
    #[cfg(windows)]
    show_window(&bar, windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE);
}

/// During a call the bar also stays next to the chat: going to another app or desktop can leave the chat in
/// view, and the system doesn't always tell.
fn chat_is_back(app: &AppHandle) {
    if !bots::of(app).shown().is_hands_free {
        hide_bar(app);
    }
}

#[cfg(windows)]
fn show_window(window: &WebviewWindow, how: i32) {
    if let Ok(window) = window.hwnd() {
        unsafe { windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow(window.0, how) };
    }
}

/// Makes room for the call the user started from the menu.
pub fn call_started(app: &AppHandle) {
    match app.get_webview_window("main") {
        Some(chat) if chat.is_visible().unwrap_or(false) => {
            if !chat.is_fullscreen().unwrap_or(false) {
                _ = chat.minimize();
            }
        }
        _ => show_bar(app),
    }
}

/// Every call brings the bar. After it, it only stays while the chat is minimized.
pub fn follow_call(app: &AppHandle, in_call: bool) {
    static IN_CALL: AtomicBool = AtomicBool::new(false);
    if IN_CALL.swap(in_call, Relaxed) == in_call {
        return;
    }
    if in_call {
        show_bar(app);
    } else if !is_chat_minimized(app) {
        hide_bar(app);
    }
}

fn is_chat_minimized(app: &AppHandle) -> bool {
    !is_in_background() && app.get_webview_window("main").is_some_and(|it| it.is_minimized().unwrap_or(false))
}

/// With nobody holding the hotkey, something has to show that it's still recording, and stop it. A bar the user
/// closed comes back just for that.
pub fn follow_locked(app: &AppHandle, shown: &Shown) {
    static SHOWN: AtomicBool = AtomicBool::new(false);
    let is_in_chat = || app.get_webview_window("main").is_some_and(|it| is_looking(&it.as_ref().window()));
    let is_there = || app.get_webview_window("bar").is_some_and(|it| it.is_visible().unwrap_or(false));
    if !shown.is_locked {
        let has_reason = shown.is_hands_free || is_chat_minimized(app);
        if SHOWN.swap(false, Relaxed) && (IS_CLOSED.load(Relaxed) || !has_reason) {
            hide_bar(app);
        }
    } else if !is_in_chat() && !is_there() {
        SHOWN.store(true, Relaxed);
        raise_bar(app);
    }
}

/// Part of the desktop, in what the system counts in across all screens: points on a Mac, pixels on Windows.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Area {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl Area {
    fn new(at: PhysicalPosition<i32>, size: PhysicalSize<u32>, scale: f64) -> Self {
        let scale = if cfg!(target_os = "macos") { scale } else { 1. };
        let [x, y, width, height] = [at.x.into(), at.y.into(), size.width.into(), size.height.into()].map(|it: f64| it / scale);
        Self { x, y, width, height }
    }

    /// Without the menu bar, the Dock or the taskbar.
    fn usable(screen: &Monitor) -> Self {
        Self::new(screen.work_area().position, screen.work_area().size, screen.scale_factor())
    }

    /// The nearest place that's completely on a screen. One may be gone since last time, and a bar that's half
    /// off the edge is hard to grab.
    fn kept_on(self, screens: &[Area]) -> Self {
        let (x, y) = (self.x + self.width / 2., self.y + self.height / 2.);
        let away = |it: &Area| {
            let (right, bottom) = (it.x + it.width, it.y + it.height);
            (it.x - x).max(x - right).max(0.).hypot((it.y - y).max(y - bottom).max(0.))
        };
        let Some(screen) = screens.iter().min_by(|a, b| away(a).total_cmp(&away(b))) else { return self };
        Self {
            x: self.x.min(screen.x + screen.width - self.width).max(screen.x),
            y: self.y.min(screen.y + screen.height - self.height).max(screen.y),
            ..self
        }
    }
}

fn area(window: &WebviewWindow) -> tauri::Result<Area> {
    Ok(Area::new(window.outer_position()?, window.outer_size()?, window.scale_factor()?))
}

fn put(bar: &WebviewWindow, to: Area) {
    let screens: Vec<_> = bar.available_monitors().unwrap_or_default().iter().map(Area::usable).collect();
    let Area { x, y, .. } = to.kept_on(&screens);
    #[cfg(target_os = "macos")]
    let spot = tauri::LogicalPosition::new(x, y);
    #[cfg(not(target_os = "macos"))]
    let spot = PhysicalPosition::new(x, y);
    _ = bar.set_position(spot);
}

fn saved(app: &AppHandle) -> Option<std::path::PathBuf> {
    Some(app.path().app_config_dir().ok()?.join("bar.json"))
}

/// Puts the bar where the user left it, here or in the Swift app, or at the top of the chat's screen.
fn place(bar: &WebviewWindow) {
    let Ok(now) = area(bar) else { return };
    let app = bar.app_handle();
    let left = saved(app).and_then(|file| serde_json::from_slice(&std::fs::read(file).ok()?).ok());
    if let Some((x, y)) = left {
        return put(bar, Area { x, y, ..now });
    }
    #[cfg(target_os = "macos")]
    if !guccibot_home::stand_in::is_on()
        && let Some((x, y)) = crate::swift::call_bar()
    {
        ns_window(bar).setFrameOrigin(objc2_foundation::NSPoint::new(x, y));
        return put(bar, area(bar).unwrap_or(now));
    }
    let screen = app.get_webview_window("main").and_then(|chat| chat.current_monitor().ok()?);
    let Some(screen) = screen.or_else(|| bar.primary_monitor().ok()?) else { return };
    let gap = if cfg!(target_os = "macos") { 18. } else { 18. * screen.scale_factor() };
    let space = Area::usable(&screen);
    put(bar, Area { x: space.x + (space.width - now.width) / 2., y: space.y + gap, ..now });
}

/// The system does the dragging and only tells that the bar moved, not when the user lets go.
fn follow_drag(app: &AppHandle) {
    static DRAGGING: AtomicBool = AtomicBool::new(false);
    if !is_mouse_down() || DRAGGING.swap(true, Relaxed) {
        return;
    }
    let app = app.clone();
    thread::spawn(move || {
        while is_mouse_down() {
            thread::sleep(Duration::from_millis(50));
        }
        DRAGGING.store(false, Relaxed);
        app.clone().run_on_main_thread(move || dropped(&app))
    });
}

fn dropped(app: &AppHandle) {
    let Some(bar) = app.get_webview_window("bar") else { return };
    if let Ok(now) = area(&bar) {
        put(&bar, now);
    }
    if let (Ok(now), Some(file)) = (area(&bar), saved(app)) {
        _ = std::fs::create_dir_all(file.parent().unwrap());
        _ = std::fs::write(file, json!([now.x, now.y]).to_string());
    }
}

fn is_mouse_down() -> bool {
    #[cfg(target_os = "macos")]
    return objc2_app_kit::NSEvent::pressedMouseButtons() != 0;
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
        // Either one, as the user may have swapped them.
        GetAsyncKeyState(VK_LBUTTON.into()) < 0 || GetAsyncKeyState(VK_RBUTTON.into()) < 0
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn area(x: f64, y: f64, width: f64, height: f64) -> Area {
        Area { x, y, width, height }
    }

    const SCREENS: [Area; 2] = [area(0., 30., 1440., 800.), area(1440., 0., 1920., 1080.)];

    fn kept(x: f64, y: f64, screens: &[Area]) -> (f64, f64) {
        let bar = area(x, y, 376., 62.).kept_on(screens);
        (bar.x, bar.y)
    }

    #[test]
    fn the_bar_stays_where_it_was_put() {
        assert_eq!(kept(200., 300., &SCREENS), (200., 300.));
        assert_eq!(kept(2000., 900., &SCREENS), (2000., 900.));
    }

    #[test]
    fn the_bar_comes_back_from_an_edge() {
        assert_eq!(kept(-100., 0., &SCREENS), (0., 30.));
        assert_eq!(kept(3300., 1060., &SCREENS), (2984., 1018.));
    }

    #[test]
    fn the_bar_comes_back_from_a_screen_that_is_gone() {
        assert_eq!(kept(2000., 900., &SCREENS[..1]), (1064., 768.));
        assert_eq!(kept(5., 5., &[]), (5., 5.));
    }
}
