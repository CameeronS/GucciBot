import Carbon.HIToolbox
import Foundation
import Testing
@testable import GucciBot
@testable import GucciBotCore

/// Saves settings through the app's own code and writes them down for the Rust app, which takes them over:
/// `GUCCIBOT_DEFAULTS=$PWD/rust/parity/swift-defaults.plist swift test --filter savedForTheRustApp`
@Test(.enabled(if: ProcessInfo.processInfo.environment["GUCCIBOT_DEFAULTS"] != nil))
@MainActor func savedForTheRustApp() async throws {
    let saved = UserDefaults.standard
    let keys = ["bots", "hotkey", "replyPause", "speaksUp", "showInMenuBar", "group", "watches"]
    let before = keys.map { saved.object(forKey: $0) }
    defer { for (key, value) in zip(keys, before) { saved.set(value, forKey: key) } }

    var roster = Roster(Profile(id: "first", name: "Overlord", voice: "Zoey"))
    roster.current.model = "claudeAgent/claude-opus-5-5"
    roster.current.thread = "t1"
    roster.current.taught = "10 "
    roster.current.placed = "t1"
    roster.current.shown = "t1 Overlord face-1a2b3c4d.png"
    let max = roster.add(name: "Max", job: "Cook", voices: ["Zoey", "Alfie"])
    roster[max.id]?.thread = "t2"
    roster.choose(max.id)
    Look.save(roster)
    Shortcut.saved = Shortcut(keyCode: UInt32(kVK_ANSI_K), modifiers: UInt32(shiftKey | cmdKey), label: "⇧⌘K")
    let bot = Bot(loading: false)
    bot.pause = .long
    bot.speaksUp = false
    // What the settings' toggle saves, and what the app saves once it has made the Bots group.
    saved.set(false, forKey: "showInMenuBar")
    saved.set("a-group", forKey: "group")
    let watcher = Watcher(
        saved: nil, look: { _ in throw T3Error("Not now.") }, save: { UserDefaults.standard.set($0, forKey: "watches") },
        tell: { _ in })
    await watcher.add(ThreadRef(id: "t3", environment: "e1"))

    let values = Dictionary(uniqueKeysWithValues: keys.compactMap { key in saved.object(forKey: key).map { (key, $0) } })
    #expect(values.count == keys.count)
    let file = URL(fileURLWithPath: ProcessInfo.processInfo.environment["GUCCIBOT_DEFAULTS"]!)
    try PropertyListSerialization.data(fromPropertyList: values, format: .xml, options: 0).write(to: file)
}
