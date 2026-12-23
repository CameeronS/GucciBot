//! The commands of the pages, by the names that rust/app gives them. What's about the bots or the homes goes to `Homes`,
//! and what's about the computer in front of the user is answered here.

use guccibot_homes::{File, Way, way};
use log::error;
use serde::Deserialize;
use serde_json::{Value, json};
use tauri::{
    AppHandle, Manager, Wry,
    ipc::{Invoke, InvokeBody, InvokeError},
};

use crate::{
    Phone,
    choose::{self, Chosen, Kind},
    copy,
    keep::{self, Theme},
    open_link,
};

type Outcome = guccibot_homes::Outcome;

const RELEASES: &str = "https://github.com/CameeronS/GucciBot/releases/latest";
const NO_VOICE: &str = "Talking and speech aren’t on the phone yet. You can write.";

/// Answers every command. They come in the order the user did things, and what's for the home leaves in that order.
pub fn handle(invoke: Invoke<Wry>) -> bool {
    let Invoke { message, resolver, .. } = invoke;
    let app = message.webview_ref().app_handle().clone();
    let name = message.command().to_string();
    let with = match message.payload() {
        InvokeBody::Json(with) => with.clone(),
        InvokeBody::Raw(_) => Value::Null,
    };
    let route = route(&name, &with);
    if route == Route::Homes {
        let phone = app.state::<Phone>();
        let theme = phone.theme();
        let _inside = tauri::async_runtime::handle().inner().enter();
        let answer = phone.homes.command(&name, with);
        tauri::async_runtime::spawn(async move {
            let answer = answer.await.map(|answer| if name == "view" { on_a_phone(&answer, theme) } else { answer });
            resolver.respond(answer.map_err(InvokeError::from));
        });
    } else {
        tauri::async_runtime::spawn(async move {
            let answer = match route {
                Route::File => file(&app, &name, with).await,
                Route::Act => act(&app, &with["act"]),
                _ => device(&app, &name, with).await,
            };
            resolver.respond(answer.map_err(InvokeError::from));
        });
    }
    true
}

#[derive(Debug, PartialEq, Eq)]
enum Route {
    Homes,
    /// The user chooses a file here first.
    File,
    /// Something the user did that's only about this phone.
    Act,
    Device,
}

fn route(name: &str, with: &Value) -> Route {
    if name == "act" {
        let act = &with["act"];
        let is_here = way(act["do"].as_str().unwrap_or_default(), act) == Some(Way::Device);
        return if is_here { Route::Act } else { Route::Homes };
    }
    match way(name, with) {
        Some(Way::File) => Route::File,
        Some(Way::Device) => Route::Device,
        // Only this app has it.
        None if name == "phone_chosen" => Route::Device,
        _ => Route::Homes,
    }
}

async fn device(app: &AppHandle, name: &str, with: Value) -> Outcome {
    let text = |name: &str| with[name].as_str().unwrap_or_default();
    match name {
        "open_link" => open_link(app, text("address")),
        "copy" => copy(app, text("text").into())?,
        "report" => {
            let what: String = text("what").chars().take(2_000).collect();
            error!("in the page: {what}");
        }
        "pick_images" => {
            for picture in choose::files(app, Kind::Pictures).await {
                if let Err(why) = app.state::<Phone>().homes.give("paste_image", json!({}), picture).await {
                    choose::tell(app, &why);
                    break;
                }
            }
        }
        "phone_chosen" => {
            let chosen = Chosen::deserialize(with).map_err(|_| "The file came through broken.")?;
            app.state::<Phone>().choosing.end(chosen)?;
        }
        // The stores or the user bring a new version.
        "check_update" | "install_update" => open_link(app, RELEASES),
        "elevenlabs_settings" => return Ok(json!({"enabled": false, "hasKey": false, "voiceId": ""})),
        "set_elevenlabs" => return Err(NO_VOICE.into()),
        // The rest is about windows, a tray, dropped files and a microphone, which there are none of.
        _ => {}
    }
    Ok(Value::Null)
}

async fn file(app: &AppHandle, name: &str, with: Value) -> Outcome {
    let homes = &app.state::<Phone>().homes;
    match name {
        "paste_image" => {
            #[derive(Deserialize)]
            struct Pasted {
                name: String,
                data: Vec<u8>,
            }
            let Pasted { name, data } = Pasted::deserialize(with).map_err(|_| "The picture came through broken.")?;
            homes.give("paste_image", json!({}), File::new(&name, data)).await
        }
        "pick_icon" => {
            if let Some(picture) = choose::files(app, Kind::Picture).await.pop()
                && let Err(why) = homes.give(name, with, picture).await
            {
                choose::tell(app, &why);
            }
            Ok(Value::Null)
        }
        // The page says itself what's wrong with a skill, and wants to know whether there was one.
        _ => match choose::files(app, Kind::Skill).await.pop() {
            Some(skill) => homes.give(name, with, skill).await.map(|_| json!(true)),
            None => Ok(json!(false)),
        },
    }
}

fn act(app: &AppHandle, act: &Value) -> Outcome {
    match act["do"].as_str().unwrap_or_default() {
        "chooseTheme" => {
            let theme = Theme::deserialize(&act["theme"]).map_err(|_| "There’s no such appearance.")?;
            choose_theme(app, theme)?;
        }
        "talk" | "startCall" | "startDictation" | "previewVoice" => return Err(NO_VOICE.into()),
        // Hotkeys, the tray, the app's icon, and ending what never began.
        _ => {}
    }
    Ok(Value::Null)
}

fn choose_theme(app: &AppHandle, theme: Theme) -> Result<(), String> {
    use tauri::Emitter;
    let phone = app.state::<Phone>();
    {
        let mut settings = phone.settings.lock().unwrap();
        let mut next = settings.clone();
        next.theme = theme;
        keep::save(&phone.folder, keep::SETTINGS, &next)?;
        *settings = next;
    }
    if let Some(view) = phone.homes.view() {
        _ = app.emit("view", on_a_phone(&view, theme));
    }
    Ok(())
}

/// The home's view, with what's only about the computer in front of the user as it is on this phone.
pub fn on_a_phone(view: &Value, theme: Theme) -> Value {
    let mut view = view.clone();
    let Some(all) = view.as_object_mut() else { return view };
    let off = [
        "hasMicrophone",
        "canDictate",
        "isHandsFree",
        "hasHotkey",
        "keepsReady",
        "canLaunchAtLogin",
        "launchAtLogin",
        "showsInTray",
    ];
    all.extend(off.map(|name| (name.into(), json!(false))));
    all.insert("shortcut".into(), json!([]));
    // The home's own hotkey, such as "Hold Ctrl Space to talk".
    if all.get("status").and_then(Value::as_str).is_some_and(|status| status.starts_with("Hold ")) {
        all.insert("status".into(), json!("Ready to chat"));
    }
    all.insert("theme".into(), json!(theme));
    view
}

#[cfg(test)]
mod tests {
    use guccibot_homes::TABLE;

    use super::*;

    #[test]
    fn each_command_goes_where_it_belongs() {
        let plain = Value::Null;
        for (name, way) in TABLE {
            let expected = match way {
                Way::Act(_) => continue,
                Way::File => Route::File,
                Way::Device => Route::Device,
                _ => Route::Homes,
            };
            assert_eq!(route(name, &plain), expected, "{name}");
        }
        assert_eq!(route("phone_chosen", &plain), Route::Device);
        // `Homes` says that it isn't known.
        assert_eq!(route("nonsense", &plain), Route::Homes);
    }

    #[test]
    fn only_acts_about_the_phone_stay_here() {
        let of = |act: Value| route("act", &json!({"act": act}));
        assert_eq!(of(json!({"do": "submit", "text": "Hi"})), Route::Homes);
        assert_eq!(of(json!({"do": "look", "on": true})), Route::Homes);
        assert_eq!(of(json!({"do": "chooseTheme", "theme": "dark"})), Route::Act);
        assert_eq!(of(json!({"do": "startCall"})), Route::Act);
        assert_eq!(of(json!({})), Route::Homes);
    }

    #[test]
    fn a_view_is_about_this_phone() {
        let home = json!({"hasMicrophone": true, "theme": "light", "shortcut": ["⌃", "Space"], "status": "Hold ⌃ Space to talk", "bots": [{"name": "Max"}], "model": "opus"});
        let here = on_a_phone(&home, Theme::Dark);
        assert_eq!(here["hasMicrophone"], false);
        assert_eq!(here["canDictate"], false);
        assert_eq!(here["theme"], "dark");
        assert_eq!((&here["shortcut"], &here["status"]), (&json!([]), &json!("Ready to chat")));
        assert_eq!((&here["bots"], &here["model"]), (&home["bots"], &home["model"]));
        // No view stays none, so the page says that it waits.
        assert_eq!(on_a_phone(&Value::Null, Theme::Dark), Value::Null);
    }
}
