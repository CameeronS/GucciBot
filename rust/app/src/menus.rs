//! The icon in the menu bar or the tray with its menu, and the Mac's own menu bar.

use std::sync::Mutex;

use guccibot_core::{orders::ThreadRef, roster::Profile};
use serde_json::json;
use tauri::{
    AppHandle, Manager, Wry,
    image::Image,
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, SubmenuBuilder},
    tray::{TrayIcon, TrayIconBuilder},
};

use crate::{
    bot::Bot,
    journal,
    view::{Act, Phase, View},
    windows,
};

#[derive(Debug, Clone, PartialEq)]
enum Item {
    Status(String),
    Line,
    /// What to do, its name and whether it's possible now.
    Do(&'static str, String, bool),
    /// Something to pick, and whether it's the current one.
    Pick(String, String, bool),
    /// The bots to switch to: ID, name and whether it's the current one.
    Bots(Vec<(String, String, bool)>, bool),
}

/// Ends the app and its bots. On a Mac, Quit GucciBot leaves the bots running, so this one has another name.
const QUIT: &str = if cfg!(target_os = "macos") { "Quit and Stop Bots" } else { "Quit GucciBot" };

/// A bot's name, with a dot when it has something the user hasn't seen.
fn named(view: &View, bot: &Profile) -> String {
    if view.attention.contains_key(&bot.id) { format!("{} •", bot.name) } else { bot.name.clone() }
}

fn items(view: &View) -> Vec<Item> {
    let item = |id, name: &str| Item::Do(id, name.into(), true);
    let current = view.roster.current();
    let mut items = vec![Item::Status(view.status()), Item::Line, item("open", &format!("Open {}", view.shown().name))];
    let bots: Vec<_> = view.roster.bots().iter().map(|it| (it.id.clone(), named(view, it), it.id == current.id)).collect();
    if bots.len() > 1 {
        items.push(Item::Bots(bots, view.is_usable()));
    }
    if view.is_dictating() {
        if view.phase == Phase::Dictating {
            items.push(item("finishDictation", "Finish Dictation"));
        }
        items.push(item("cancelDictation", "Cancel Dictation"));
    } else if view.is_hands_free {
        items.push(item("mute", if view.is_muted { "Unmute Microphone" } else { "Mute Microphone" }));
        items.push(item("hangUp", "End Call"));
    } else if view.has_microphone {
        items.push(Item::Do("startCall", "Start Hands-free".into(), view.is_usable()));
    } else {
        items.push(item("microphone", "Microphone Settings…"));
    }
    if matches!(view.phase, Phase::Thinking | Phase::Speaking) {
        items.push(item("stop", "Stop"));
    }
    items.extend([Item::Line, item("settings", "Settings…"), item("quit", QUIT)]);
    items
}

fn menu(app: &AppHandle, items: &[Item]) -> tauri::Result<Menu<Wry>> {
    let menu = Menu::new(app)?;
    for item in items {
        match item {
            Item::Status(text) => menu.append(&MenuItem::new(app, text, false, None::<&str>)?)?,
            Item::Line => menu.append(&PredefinedMenuItem::separator(app)?)?,
            Item::Do(id, name, on) => menu.append(&MenuItem::with_id(app, id, name, *on, None::<&str>)?)?,
            Item::Pick(id, name, is_current) => {
                menu.append(&CheckMenuItem::with_id(app, id, name, true, *is_current, None::<&str>)?)?
            }
            Item::Bots(bots, on) => {
                let talk_to = SubmenuBuilder::new(app, "Talk to").enabled(*on).build()?;
                for (id, name, is_current) in bots {
                    let id = format!("bot:{id}");
                    talk_to.append(&CheckMenuItem::with_id(app, id, name, *on, *is_current, None::<&str>)?)?;
                }
                menu.append(&talk_to)?;
            }
        }
    }
    Ok(menu)
}

/// Whom the user can talk to, for the face on the call bar.
fn people(view: &View) -> Vec<Item> {
    let current = view.roster.current();
    let mut items = vec![];
    if view.roster.bots().len() > 1 {
        items.push(Item::Status(if view.is_hands_free { "Switch call to" } else { "Bots" }.into()));
        let pick = |bot: &Profile| Item::Pick(format!("bot:{}", bot.id), named(view, bot), bot.id == current.id);
        items.extend(view.roster.bots().iter().map(pick));
        items.push(Item::Line);
    }
    let talk_to = |thread: Option<&ThreadRef>| format!("talk:{}", json!(thread));
    let name = if view.contact.is_some() { format!("Back to {}", current.name) } else { current.name.clone() };
    items.push(Item::Pick(talk_to(None), name, view.contact.is_none()));
    let mut machines: Vec<&str> = vec![];
    for contact in &view.contacts {
        if !machines.contains(&contact.machine.as_str()) {
            machines.push(&contact.machine);
        }
    }
    for machine in machines {
        items.extend([Item::Line, Item::Status(machine.into())]);
        for contact in view.contacts.iter().filter(|it| it.machine == machine) {
            let is_current = view.contact.as_ref().is_some_and(|it| it.thread == contact.thread);
            items.push(Item::Pick(talk_to(Some(&contact.thread)), contact.name.clone(), is_current));
        }
    }
    items
}

/// What a right-click on the middle of the call bar gives.
fn bar_items(view: &View) -> Vec<Item> {
    let mut items = vec![Item::Do("open", "Open Chat".into(), true)];
    if matches!(view.phase, Phase::Thinking | Phase::Speaking) {
        items.insert(0, Item::Do("stop", "Stop Reply".into(), true));
    }
    // The bar is what stops a dictation or a recording.
    if !view.is_dictating() && !view.is_recording() {
        items.push(Item::Do("hideBar", "Hide Bar".into(), true));
    }
    items
}

/// The bar is too small for a page to draw a menu in.
pub fn open_on_bar(app: &AppHandle, what: &str) -> tauri::Result<()> {
    let Some(bar) = app.get_webview_window("bar") else { return Ok(()) };
    let view = app.state::<Bot>().view();
    if what == "people" {
        bar.popup_menu_at(&menu(app, &people(&view))?, tauri::LogicalPosition::new(14., 56.))
    } else {
        bar.popup_menu(&menu(app, &bar_items(&view))?)
    }
}

/// On Windows a click opens the chat and a right-click the menu. A Mac has the menu for both.
fn make_tray(app: &AppHandle) -> tauri::Result<TrayIcon> {
    let tray = TrayIconBuilder::with_id("tray");
    #[cfg(windows)]
    let tray = tray.show_menu_on_left_click(false).on_tray_icon_event(|tray, event| {
        use tauri::tray::{MouseButton, MouseButtonState, TrayIconEvent};
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
            windows::show_main(tray.app_handle(), Some("chat"));
        }
    });
    tray.build(app)
}

/// What the tray shows now. The view changes with every word of a reply, and the menu rarely does.
static SHOWN: Mutex<Option<(Vec<Item>, &'static Drawing, bool)>> = Mutex::new(None);

/// Makes the tray show this, always in the background, where it's all there is. `again` is for when the system
/// changed something about it.
pub fn show(app: &AppHandle, view: &View, again: bool) -> tauri::Result<()> {
    let new = (items(view), drawing(view), view.shows_in_tray || windows::is_in_background());
    let mut shown = SHOWN.lock().unwrap();
    if !again && shown.as_ref() == Some(&new) {
        return Ok(());
    }
    let tray = match app.tray_by_id("tray") {
        Some(tray) => tray,
        None => make_tray(app)?,
    };
    tray.set_menu(Some(menu(app, &new.0)?))?;
    tray.set_icon_templated(Some(draw(new.1)))?;
    tray.set_tooltip(Some(&view.roster.current().name))?;
    tray.set_visible(new.2)?;
    *shown = Some(new);
    Ok(())
}

/// Does what the user chose in any menu.
pub fn choose(app: &AppHandle, id: &str) {
    let bot = app.state::<Bot>();
    match id {
        "open" => windows::show_main(app, Some("chat")),
        "settings" => windows::show_main(app, Some("settings")),
        "quit" => {
            journal::closing(format!("the user chose {QUIT}"));
            #[cfg(feature = "direct")]
            bot.quit();
            #[cfg(not(feature = "direct"))]
            app.exit(0)
        }
        #[cfg(target_os = "macos")]
        "background" => windows::go_to_background(app),
        "microphone" => crate::open_microphone_settings(),
        "newBot" => windows::show_main(app, bot.view().is_usable().then_some("newBot")),
        "startCall" => {
            bot.act(Act::StartCall);
            windows::call_started(app);
        }
        "finishDictation" => bot.act(Act::FinishDictation),
        "cancelDictation" => bot.act(Act::CancelDictation),
        "mute" => bot.act(Act::ToggleMute),
        "hangUp" => bot.act(Act::HangUp),
        "stop" => bot.act(Act::Stop),
        "hideBar" => windows::close_bar(app),
        _ => {
            if let Some(id) = id.strip_prefix("bot:") {
                bot.act(Act::PutThrough { id: id.into() });
                // The system has already moved the check mark, even if it's the same bot or the switch fails.
                _ = show(app, &bot.view(), true);
            } else if let Some(thread) = id.strip_prefix("talk:").and_then(|it| serde_json::from_str(it).ok()) {
                bot.act(Act::TalkTo { thread });
            }
        }
    }
}

/// The text field only gets copy, paste and undo from here.
#[cfg(target_os = "macos")]
pub fn menu_bar(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let item = |id, name, keys| MenuItem::with_id(app, id, name, true, Some(keys));
    let about = tauri::menu::AboutMetadata {
        name: Some("GucciBot".into()),
        icon: app.default_window_icon().cloned(),
        ..Default::default()
    };
    let guccibot = SubmenuBuilder::new(app, "GucciBot")
        .about_with_text("About GucciBot", Some(about))
        .separator()
        .item(&item("settings", "Settings…", "Cmd+,")?)
        .separator()
        .services()
        .separator()
        .hide_with_text("Hide GucciBot")
        .hide_others()
        .show_all()
        .separator()
        // Not the system's own, which ends the app at once.
        .item(&item("background", "Quit GucciBot", "Cmd+Q")?)
        .item(&item("quit", QUIT, "Cmd+Alt+Q")?)
        .build()?;
    let file =
        SubmenuBuilder::new(app, "File").item(&item("newBot", "New Bot…", "Cmd+Shift+N")?).separator().close_window().build()?;
    let edit = SubmenuBuilder::new(app, "Edit").undo().redo().separator().cut().copy().paste().select_all().build()?;
    let window = SubmenuBuilder::new(app, "Window").minimize().maximize().fullscreen().build()?;
    Menu::with_items(app, &[&guccibot, &file, &edit, &window])
}

/// Lines through points on an 18 by 18 square, each with its width. A negative width rubs out what's below.
type Drawing = [(f32, &'static [(f32, f32)])];

fn drawing(view: &View) -> &'static Drawing {
    match view.seen_phase() {
        Phase::Loading(_) | Phase::Choosing => DOTS,
        Phase::Opening | Phase::Ready => WAVES,
        Phase::Listening | Phase::Dictating if view.is_muted => MUTED,
        Phase::Listening | Phase::Dictating => MICROPHONE,
        Phase::Transcribing => CURSOR,
        Phase::Thinking => THOUGHT,
        Phase::Speaking => SPEAKER,
        Phase::Broken(_) => WARNING,
    }
}

const DOTS: &Drawing = &[(3., &[(3.5, 9.)]), (3., &[(9., 9.)]), (3., &[(14.5, 9.)])];
const WAVES: &Drawing = &[
    (1.7, &[(2., 8.), (2., 10.)]),
    (1.7, &[(5.5, 5.), (5.5, 13.)]),
    (1.7, &[(9., 2.), (9., 16.)]),
    (1.7, &[(12.5, 5.5), (12.5, 12.5)]),
    (1.7, &[(16., 8.), (16., 10.)]),
];
const BODY: (f32, &[(f32, f32)]) = (5.6, &[(9., 4.3), (9., 8.2)]);
const HOLDER: (f32, &[(f32, f32)]) =
    (1.4, &[(4., 8.), (4.4, 10.), (5.5, 11.8), (7., 12.8), (9., 13.2), (11., 12.8), (12.5, 11.8), (13.6, 10.), (14., 8.)]);
const FOOT: (f32, &[(f32, f32)]) = (1.4, &[(9., 13.2), (9., 16.), (6.2, 16.), (11.8, 16.)]);
const MICROPHONE: &Drawing = &[BODY, HOLDER, FOOT];
const MUTED: &Drawing = &[BODY, HOLDER, FOOT, (-5., &[(3., 2.5), (15.5, 15.5)]), (1.4, &[(3., 2.5), (15.5, 15.5)])];
const CURSOR: &Drawing = &[
    (1.5, &[(6., 2.), (8., 2.5), (9., 4.), (9., 14.), (8., 15.5), (6., 16.)]),
    (1.5, &[(12., 2.), (10., 2.5), (9., 4.), (9., 14.), (10., 15.5), (12., 16.)]),
];
const THOUGHT: &Drawing =
    &[(10., &[(7., 7.), (11.5, 7.)]), (-7., &[(7., 7.), (11.5, 7.)]), (2.6, &[(4.6, 13.6)]), (1.6, &[(2.4, 16.2)])];
const SPEAKER: &Drawing = &[
    (1.5, &[(2., 7.), (4.5, 7.), (8.5, 3.5), (8.5, 14.5), (4.5, 11.), (2., 11.), (2., 7.)]),
    (3.8, &[(3.6, 9.), (6.8, 9.)]),
    (2.4, &[(5.2, 8.2), (7.4, 6.), (7.4, 12.), (5.2, 9.8)]),
    (1.5, &[(11.4, 6.6), (12.2, 9.), (11.4, 11.4)]),
    (1.5, &[(13.8, 4.2), (15.2, 6.4), (15.7, 9.), (15.2, 11.6), (13.8, 13.8)]),
];
const WARNING: &Drawing =
    &[(1.6, &[(9., 2.5), (16.3, 15.), (1.7, 15.), (9., 2.5)]), (1.6, &[(9., 7.), (9., 9.6)]), (1.8, &[(9., 12.4)])];

/// Twice as large as it's shown, for sharp screens, and with the space around it that Mac icons have.
fn draw(drawing: &Drawing) -> Image<'static> {
    const EDGE: u32 = if cfg!(target_os = "macos") { 2 } else { 0 };
    const SIDE: u32 = (18 + 2 * EDGE) * 2;
    let shade = if is_taskbar_dark() { 255 } else { 0 };
    let mut pixels = vec![];
    for at in 0..SIDE * SIDE {
        let place = |pixel| pixel as f32 / 2. + 0.25 - EDGE as f32;
        let spot = (place(at % SIDE), place(at / SIDE));
        let mut ink = 0_f32;
        for (width, points) in drawing {
            let ends = points.iter().zip(points.iter().skip(1).chain(points.last()));
            let away = ends.map(|(from, to)| distance(spot, *from, *to)).fold(f32::MAX, f32::min);
            let cover = ((width.abs() / 2. - away) * 2. + 0.5).clamp(0., 1.);
            ink = if *width > 0. { ink.max(cover) } else { ink.min(1. - cover) };
        }
        pixels.extend([shade, shade, shade, (ink * 255.) as u8]);
    }
    Image::new_owned(pixels, SIDE, SIDE)
}

/// From a spot to the nearest point of a line.
fn distance((x, y): (f32, f32), from: (f32, f32), to: (f32, f32)) -> f32 {
    let (across, down) = (to.0 - from.0, to.1 - from.1);
    let length = across * across + down * down;
    let along = if length == 0. { 0. } else { (((x - from.0) * across + (y - from.1) * down) / length).clamp(0., 1.) };
    (x - from.0 - along * across).hypot(y - from.1 - along * down)
}

/// A Mac colors the icon itself.
fn is_taskbar_dark() -> bool {
    #[cfg(windows)]
    unsafe {
        use windows_sys::{Win32::System::Registry::*, w};
        let (mut light, mut size) = (0_u32, 4);
        let key = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
        let (name, to) = (w!("SystemUsesLightTheme"), (&raw mut light).cast());
        RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_DWORD, std::ptr::null_mut(), to, &mut size);
        light == 0
    }
    #[cfg(not(windows))]
    false
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;

    fn view(shot: &str) -> View {
        crate::demo::shots().into_iter().find(|it| it.name == shot).unwrap().view
    }

    fn menu_of(shot: &str) -> String {
        written(items(&view(shot)))
    }

    /// The menu as text, with what can't be chosen in brackets.
    fn written(items: Vec<Item>) -> String {
        let text = |item| match item {
            Item::Status(text) => format!("[{text}]"),
            Item::Line => "-".into(),
            Item::Pick(_, name, on) => format!("{}{name}", if on { "✓" } else { "" }),
            Item::Do(_, name, on) => {
                if on {
                    name
                } else {
                    format!("[{name}]")
                }
            }
            Item::Bots(bots, _) => {
                bots.into_iter().map(|(_, name, on)| if on { format!("✓{name}") } else { name }).collect::<Vec<_>>().join("/")
            }
        };
        items.into_iter().map(text).collect::<Vec<_>>().join(", ")
    }

    #[test]
    fn the_menu_follows_what_the_bot_does() {
        let keys = if cfg!(target_os = "macos") { "⌃⌥Space" } else { "Ctrl+Alt+Space" };
        let ready = format!("[Hold {keys} to talk], -, Open GucciBot");
        let end = format!("-, Settings…, {QUIT}");
        assert_eq!(menu_of("empty"), format!("{ready}, Start Hands-free, {end}"));
        assert_eq!(menu_of("chat"), format!("{ready}, ✓GucciBot/Chef/Coach, Start Hands-free, {end}"));
        assert_eq!(menu_of("call"), format!("[Listening…], -, Open GucciBot, Mute Microphone, End Call, {end}"));
        assert_eq!(menu_of("muted"), format!("[Microphone muted], -, Open GucciBot, Unmute Microphone, End Call, {end}"));
        assert_eq!(menu_of("dictation"), format!("[Dictating…], -, Open GucciBot, Finish Dictation, Cancel Dictation, {end}"));
        assert_eq!(menu_of("talking"), format!("[Speaking…], -, Open GucciBot, Start Hands-free, Stop, {end}"));
        assert_eq!(menu_of("text-only"), format!("[Ready to chat], -, Open GucciBot, Microphone Settings…, {end}"));
        assert!(menu_of("glance").contains("Open Chef, ✓GucciBot/Chef/Coach, Mute Microphone, End Call"));
        assert!(menu_of("broken-small").contains("[Start Hands-free]"));
    }

    #[test]
    fn the_bar_offers_everyone_to_talk_to() {
        let contact = |id: &str, name: &str, on: Option<&str>| guccibot_core::overview::Contact {
            thread: ThreadRef { id: id.into(), environment: on.map(Into::into) },
            name: name.into(),
            machine: on.unwrap_or("This Mac").into(),
        };
        let mut view = view("chat");
        view.contacts = vec![contact("a", "Website", None), contact("b", "Game", Some("PC"))];
        view.contact = None;
        let bots = "[Bots], ✓GucciBot, Chef, Coach, -";
        let rest = "-, [This Mac], Website, -, [PC]";
        assert_eq!(written(people(&view)), format!("{bots}, ✓GucciBot, {rest}, Game"));
        view.contact = Some(view.contacts[1].clone());
        assert_eq!(written(people(&view)), format!("{bots}, Back to GucciBot, {rest}, ✓Game"));
        // During a call picking one takes the call along, and the menu says so.
        view.is_hands_free = true;
        assert!(written(people(&view)).starts_with("[Switch call to], ✓GucciBot, Chef, Coach, -"));
        let Some(Item::Pick(id, ..)) = people(&view).pop() else { panic!() };
        assert_eq!(serde_json::from_str::<ThreadRef>(id.strip_prefix("talk:").unwrap()).unwrap(), view.contacts[1].thread);
    }

    #[test]
    fn bots_with_something_new_are_marked_in_both_menus() {
        let mut view = view("chat");
        let chef = view.roster.others()[0].id.clone();
        view.notice(&chef, crate::view::Attention::Question);
        assert!(written(items(&view)).contains(", ✓GucciBot/Chef •/Coach, "));
        assert!(written(people(&view)).starts_with("[Bots], ✓GucciBot, Chef •, Coach, -"));
        view.read(&chef);
        assert!(written(items(&view)).contains(", ✓GucciBot/Chef/Coach, "));
    }

    #[test]
    fn the_bar_can_be_hidden_unless_it_is_recording() {
        assert_eq!(written(bar_items(&view("chat"))), "Open Chat, Hide Bar");
        assert_eq!(written(bar_items(&view("call"))), "Open Chat, Hide Bar");
        assert_eq!(written(bar_items(&view("talking"))), "Stop Reply, Open Chat, Hide Bar");
        assert_eq!(written(bar_items(&view("recording"))), "Open Chat");
        assert_eq!(written(bar_items(&view("dictation"))), "Open Chat");
    }
}
