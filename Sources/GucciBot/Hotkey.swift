import AppKit
import Carbon.HIToolbox

/// A key combination, such as Control-Option-Space.
struct Shortcut: Codable, Equatable {
    var keyCode: UInt32
    var modifiers: UInt32
    var label: String

    static let standard = Shortcut(
        keyCode: UInt32(kVK_Space), modifiers: UInt32(controlKey | optionKey), label: "⌃⌥Space")

    private static let keyNames: [Int: String] = [
        kVK_Space: "Space", kVK_Return: "↩", kVK_Tab: "⇥", kVK_Delete: "⌫", kVK_ForwardDelete: "⌦",
        kVK_LeftArrow: "←", kVK_RightArrow: "→", kVK_UpArrow: "↑", kVK_DownArrow: "↓",
        kVK_Home: "↖", kVK_End: "↘", kVK_PageUp: "⇞", kVK_PageDown: "⇟",
    ]
    private static let functionKeys = [
        kVK_F1, kVK_F2, kVK_F3, kVK_F4, kVK_F5, kVK_F6, kVK_F7, kVK_F8, kVK_F9, kVK_F10,
        kVK_F11, kVK_F12, kVK_F13, kVK_F14, kVK_F15, kVK_F16, kVK_F17, kVK_F18, kVK_F19, kVK_F20,
    ]

    /// Nil for keys you'd hit while typing: anything but a function key needs ⌃, ⌥ or ⌘.
    init?(_ event: NSEvent) {
        let code = Int(event.keyCode)
        let function = Self.functionKeys.firstIndex(of: code).map { "F\($0 + 1)" }
        let held: [(NSEvent.ModifierFlags, Int, String)] = [
            (.control, controlKey, "⌃"), (.option, optionKey, "⌥"), (.shift, shiftKey, "⇧"), (.command, cmdKey, "⌘"),
        ].filter { event.modifierFlags.contains($0.0) }
        guard function != nil || held.contains(where: { $0.0 != .shift }) else { return nil }
        let name = function ?? Self.keyNames[code] ?? event.charactersIgnoringModifiers?.uppercased() ?? ""
        guard !name.isEmpty else { return nil }
        keyCode = UInt32(code)
        modifiers = UInt32(held.reduce(0) { $0 | $1.1 })
        label = held.map(\.2).joined() + name
    }

    init(keyCode: UInt32, modifiers: UInt32, label: String) {
        (self.keyCode, self.modifiers, self.label) = (keyCode, modifiers, label)
    }

    static var saved: Shortcut {
        get {
            UserDefaults.standard.data(forKey: "hotkey").flatMap { try? JSONDecoder().decode(Shortcut.self, from: $0) }
                ?? .standard
        }
        set { UserDefaults.standard.set(try? JSONEncoder().encode(newValue), forKey: "hotkey") }
    }
}

/// Listens for a shortcut anywhere on the Mac. Carbon hotkeys report both press and release and,
/// unlike a keyboard monitor, need no Accessibility permission.
final class Hotkey {
    private var key: EventHotKeyRef?
    private var handler: EventHandlerRef?
    private let onPress: () -> Void
    private let onRelease: () -> Void

    /// Nil when macOS won't hand over the shortcut.
    init?(_ shortcut: Shortcut, onPress: @escaping () -> Void, onRelease: @escaping () -> Void) {
        (self.onPress, self.onRelease) = (onPress, onRelease)
        var events = [kEventHotKeyPressed, kEventHotKeyReleased].map {
            EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32($0))
        }
        InstallEventHandler(GetApplicationEventTarget(), { _, event, context in
            let hotkey = Unmanaged<Hotkey>.fromOpaque(context!).takeUnretainedValue()
            GetEventKind(event) == UInt32(kEventHotKeyPressed) ? hotkey.onPress() : hotkey.onRelease()
            return noErr
        }, events.count, &events, Unmanaged.passUnretained(self).toOpaque(), &handler)
        let id = EventHotKeyID(signature: 0x5433_4254, id: 1) // "T3BT"
        let status = RegisterEventHotKey(
            shortcut.keyCode, shortcut.modifiers, id, GetApplicationEventTarget(), 0, &key)
        guard status == noErr else { return nil }
    }

    deinit {
        if let key { UnregisterEventHotKey(key) }
        if let handler { RemoveEventHandler(handler) }
    }
}
