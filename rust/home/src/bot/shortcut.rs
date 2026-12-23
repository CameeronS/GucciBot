use super::{elsewhere, seats::Here};

/// The hold-to-talk keys to begin with.
pub const STANDARD: &str = "Control+Alt+Space";

const IS_MAC: bool = cfg!(target_os = "macos");
const SYSTEM: &str = if IS_MAC { "macOS" } else { "Windows" };

impl Here {
    /// Has the system listen for these keys in place of the ones before, or for none.
    async fn listen_for(&self, keys: Option<String>) -> bool {
        let register = self.device().senses.hotkey.clone();
        elsewhere(move || register(keys.as_deref())).await
    }

    pub(super) async fn start_hotkey(&self) {
        // Another computer has its own keys.
        if self.own().has_microphone && !self.seat.speech().is_far() {
            let device = self.device();
            let _turn = device.keys.lock().await;
            self.listen_for_saved().await;
        }
    }

    /// Listens for the saved keys again. Another app may have let go of them by now.
    async fn listen_for_saved(&self) {
        let keys = self.own().likes.shortcut.clone();
        let refusal = format!("{SYSTEM} wouldn't give me {}.", written(&keys));
        let is_given = self.listen_for(Some(keys)).await;
        let own = &mut *self.change_own();
        own.has_hotkey = is_given;
        if !is_given {
            own.problem = Some(format!("{refusal} Close the app that uses it, or pick another hotkey in settings."));
        } else if own.problem.as_ref().is_some_and(|problem| problem.starts_with(&refusal)) {
            own.problem = None;
        }
    }

    /// Lets go of the hotkey while a new one is being chosen, so pressing it doesn't start a turn.
    pub(super) fn pause_hotkey(&self) {
        let this = self.clone();
        self.spawn(async move {
            let device = this.device();
            let _turn = device.keys.lock().await;
            this.listen_for(None).await;
        });
    }

    pub(super) fn choose_shortcut(&self, keys: Option<String>) {
        let this = self.clone();
        self.spawn(async move {
            let device = this.device();
            let _turn = device.keys.lock().await;
            let old = this.own().likes.shortcut.clone();
            let Some(keys) = keys.filter(|keys| labels(keys).is_some() && *keys != old) else {
                return this.listen_for_saved().await;
            };
            if this.listen_for(Some(keys.clone())).await {
                {
                    let own = &mut *this.change_own();
                    (own.likes.shortcut, own.has_hotkey, own.problem) = (keys, true, None);
                }
                return this.save();
            }
            let (new, kept) = (written(&keys), written(&old));
            let is_given = this.listen_for(Some(old)).await;
            let own = &mut *this.change_own();
            own.has_hotkey = is_given;
            own.problem = Some(format!("{SYSTEM} wouldn't give me {new}, so I kept {kept}."));
        });
    }
}

fn written(keys: &str) -> String {
    joined(&labels(keys).unwrap_or_default())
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

/// The keys the Swift app saved, as a Carbon key code and modifiers, written the way this app writes them. None for
/// a key it doesn't know.
#[cfg(target_os = "macos")]
pub fn from_carbon(code: u32, modifiers: u32) -> Option<String> {
    const HELD: [(u32, &str); 4] = [(1 << 12, "Control"), (1 << 11, "Alt"), (1 << 9, "Shift"), (1 << 8, "Super")];
    #[rustfmt::skip]
    const KEYS: [(u32, &str); 81] = [
        (0x00, "KeyA"), (0x01, "KeyS"), (0x02, "KeyD"), (0x03, "KeyF"), (0x04, "KeyH"), (0x05, "KeyG"), (0x06, "KeyZ"),
        (0x07, "KeyX"), (0x08, "KeyC"), (0x09, "KeyV"), (0x0B, "KeyB"), (0x0C, "KeyQ"), (0x0D, "KeyW"), (0x0E, "KeyE"),
        (0x0F, "KeyR"), (0x10, "KeyY"), (0x11, "KeyT"), (0x12, "Digit1"), (0x13, "Digit2"), (0x14, "Digit3"), (0x15, "Digit4"),
        (0x16, "Digit6"), (0x17, "Digit5"), (0x18, "Equal"), (0x19, "Digit9"), (0x1A, "Digit7"), (0x1B, "Minus"), (0x1C, "Digit8"),
        (0x1D, "Digit0"), (0x1E, "BracketRight"), (0x1F, "KeyO"), (0x20, "KeyU"), (0x21, "BracketLeft"), (0x22, "KeyI"),
        (0x23, "KeyP"), (0x24, "Enter"), (0x25, "KeyL"), (0x26, "KeyJ"), (0x27, "Quote"), (0x28, "KeyK"), (0x29, "Semicolon"),
        (0x2A, "Backslash"), (0x2B, "Comma"), (0x2C, "Slash"), (0x2D, "KeyN"), (0x2E, "KeyM"), (0x2F, "Period"), (0x30, "Tab"),
        (0x31, "Space"), (0x32, "Backquote"), (0x33, "Backspace"), (0x35, "Escape"), (0x40, "F17"), (0x4F, "F18"), (0x50, "F19"),
        (0x5A, "F20"), (0x60, "F5"), (0x61, "F6"), (0x62, "F7"), (0x63, "F3"), (0x64, "F8"), (0x65, "F9"), (0x67, "F11"),
        (0x69, "F13"), (0x6A, "F16"), (0x6B, "F14"), (0x6D, "F10"), (0x6F, "F12"), (0x71, "F15"), (0x73, "Home"), (0x74, "PageUp"),
        (0x75, "Delete"), (0x76, "F4"), (0x77, "End"), (0x78, "F2"), (0x79, "PageDown"), (0x7A, "F1"), (0x7B, "ArrowLeft"),
        (0x7C, "ArrowRight"), (0x7D, "ArrowDown"), (0x7E, "ArrowUp"),
    ];
    let key = KEYS.iter().find(|(known, _)| *known == code)?.1;
    let held = HELD.iter().filter(|(bit, _)| modifiers & bit != 0).map(|(_, name)| *name);
    Some(held.chain([key]).collect::<Vec<_>>().join("+"))
}
