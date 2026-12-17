use std::rc::Rc;

use super::{Bots, elsewhere};

/// The hold-to-talk keys to begin with.
pub const STANDARD: &str = "Control+Alt+Space";

const IS_MAC: bool = cfg!(target_os = "macos");
const SYSTEM: &str = if IS_MAC { "macOS" } else { "Windows" };

impl Bots {
    /// Has the system listen for these keys in place of the ones before, or for none.
    async fn listen_for(&self, keys: Option<String>) -> bool {
        let register = self.setup.hotkey.clone();
        elsewhere(move || register(keys.as_deref())).await
    }

    pub(super) async fn start_hotkey(&self) {
        if self.now().view.has_microphone {
            let _turn = self.keys.lock().await;
            self.listen_for_saved().await;
        }
    }

    /// Listens for the saved keys again. Another app may have let go of them by now.
    async fn listen_for_saved(&self) {
        let keys = self.now().shortcut.clone();
        let is_given = self.listen_for(Some(keys)).await;
        let view = &mut self.change().view;
        let refusal = format!("{SYSTEM} wouldn't give me {}.", joined(&view.shortcut));
        view.has_hotkey = is_given;
        if !is_given {
            view.problem = Some(format!("{refusal} Close the app that uses it, or pick another hotkey in settings."));
        } else if view.problem.as_ref().is_some_and(|problem| problem.starts_with(&refusal)) {
            view.problem = None;
        }
    }

    /// Lets go of the hotkey while a new one is being chosen, so pressing it doesn't start a turn.
    pub(super) fn pause_hotkey(self: &Rc<Self>) {
        let this = self.clone();
        self.spawn(async move {
            let _turn = this.keys.lock().await;
            this.listen_for(None).await;
        });
    }

    pub(super) fn choose_shortcut(self: &Rc<Self>, keys: Option<String>) {
        let this = self.clone();
        self.spawn(async move {
            let _turn = this.keys.lock().await;
            let old = this.now().shortcut.clone();
            let new = keys.and_then(|keys| Some((labels(&keys)?, keys))).filter(|(_, keys)| *keys != old);
            let Some((labels, keys)) = new else {
                return this.listen_for_saved().await;
            };
            if this.listen_for(Some(keys.clone())).await {
                {
                    let state = &mut *this.change();
                    (state.view.shortcut, state.shortcut, state.view.problem) = (labels, keys, None);
                    state.view.has_hotkey = true;
                }
                return this.save();
            }
            let is_given = this.listen_for(Some(old)).await;
            let view = &mut this.change().view;
            view.has_hotkey = is_given;
            let (new, old) = (joined(&labels), joined(&view.shortcut));
            view.problem = Some(format!("{SYSTEM} wouldn't give me {new}, so I kept {old}."));
        });
    }
}

/// The way this computer writes the keys in one piece.
pub fn joined(labels: &[String]) -> String {
    labels.join(if IS_MAC { "" } else { "+" })
}

/// Keys such as "Control+Alt+KeyK", the way this computer writes them. None for keys you'd hit while typing:
/// anything but a function key needs more than Shift.
pub fn labels(keys: &str) -> Option<Vec<String>> {
    let (held, key) = keys.rsplit_once('+').unwrap_or(("", keys));
    let mut is_held = [false; 4];
    for name in held.split('+').filter(|name| !name.is_empty()) {
        let place = match name.to_lowercase().as_str() {
            "control" | "ctrl" => 0,
            "alt" | "option" => 1,
            "shift" => 2,
            "super" | "meta" | "command" | "cmd" => 3,
            _ => return None,
        };
        is_held[place] = true;
    }
    let is_function = key.strip_prefix('F').is_some_and(|number| number.parse::<u8>().is_ok());
    if key.is_empty() || !is_function && !(is_held[0] || is_held[1] || is_held[3]) {
        return None;
    }
    let names = if IS_MAC { ["⌃", "⌥", "⇧", "⌘"] } else { ["Ctrl", "Alt", "Shift", "Win"] };
    let held = names.into_iter().zip(is_held).filter(|(_, is_held)| *is_held).map(|(name, _)| name);
    Some(held.chain([label(key)]).map(String::from).collect())
}

/// `key` goes by its place on the keyboard, as in a web page's `event.code`.
fn label(key: &str) -> &str {
    let (mac, other) = match key {
        "ArrowLeft" => return "←",
        "ArrowRight" => return "→",
        "ArrowUp" => return "↑",
        "ArrowDown" => return "↓",
        "Minus" => return "-",
        "Equal" => return "=",
        "BracketLeft" => return "[",
        "BracketRight" => return "]",
        "Backslash" => return "\\",
        "Semicolon" => return ";",
        "Quote" => return "'",
        "Backquote" => return "`",
        "Comma" => return ",",
        "Period" => return ".",
        "Slash" => return "/",
        "Enter" => ("↩", "Enter"),
        "Tab" => ("⇥", "Tab"),
        "Backspace" => ("⌫", "Backspace"),
        "Delete" => ("⌦", "Delete"),
        "Home" => ("↖", "Home"),
        "End" => ("↘", "End"),
        "PageUp" => ("⇞", "Page Up"),
        "PageDown" => ("⇟", "Page Down"),
        _ => return ["Key", "Digit"].iter().find_map(|start| key.strip_prefix(start)).unwrap_or(key),
    };
    if IS_MAC { mac } else { other }
}
