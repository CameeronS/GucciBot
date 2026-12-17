/// The hold-to-talk keys to begin with.
pub const STANDARD: &str = "Control+Alt+Space";

const IS_MAC: bool = cfg!(target_os = "macos");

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
