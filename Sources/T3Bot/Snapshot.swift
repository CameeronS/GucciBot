#if DEBUG
import SwiftUI
import T3BotCore

/// Draw the actual chat, settings and floating call panel without a microphone, hotkey or T3 Code session.
enum Snapshot {
    @MainActor static func run(folder: String) {
        let app = NSApplication.shared
        app.setActivationPolicy(.accessory)
        let directory = URL(fileURLWithPath: folder, isDirectory: true)
        let talk: [Brain.Line] = [
            .init(isUser: true, text: "What’s running right now?"),
            .init(isUser: false, text: "Bot Builder is adding support for multiple bots. The login screen is ready for review."),
            .init(isUser: true, text: "Ask Bot Builder to give each bot its own voice."),
            .init(isUser: false, text: "Sent to Bot Builder: “Give each bot its own voice.”"),
        ]
        let small = CGSize(width: 400, height: 420)
        let idle = Bot(demo: .ready)
        let speaking = Bot(demo: .speaking, lines: talk)
        let active = Bot(demo: .listening, lines: talk, handsFree: true)
        let muted = Bot(demo: .listening, lines: talk, handsFree: true, muted: true)
        let chat = Bot(demo: .ready, lines: talk)
        chat.talk(to: chat.contacts.first)
        chat.show("T3Bot", nil, others: ["Chef", "Coach"])
        let draft = Bot(demo: .ready, lines: Array(talk.prefix(2)))
        draft.draft.text = "Can we make the call controls look like this?"
        if let data = try? Data(contentsOf: directory.appending(path: "image.png")),
           let image = try? ChatImage(data: data, name: "Reference.png") {
            draft.draft.images = [image]
        }
        let renamed = Bot(demo: .listening, lines: talk)
        renamed.show("Max", NSImage(contentsOf: directory.appending(path: "icon.png")), others: ["Chef", "Coach"])
        let narrow = Bot(demo: .ready, lines: talk)
        narrow.show("Another bot with a longer name", nil, others: [])
        narrow.talk(to: .init(thread: .init(id: "long"), name: "Fix the occasional login failure on the main branch", machine: "This Mac"))
        let broken = Bot(demo: .broken("I need the microphone. Allow T3Bot in System Settings, Privacy & Security, Microphone."))

        Task {
            do {
                try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
                @MainActor func capture<V: View>(
                    _ name: String, _ view: V, size: CGSize = CGSize(width: 640, height: 600), light: Bool = false, bar: Bool = false
                ) async throws {
                    let window: NSWindow
                    if bar {
                        window = CallPanel.makePanel()
                        window.contentView = NSHostingView(rootView: view)
                    } else {
                        window = NSWindow(contentRect: .init(origin: .zero, size: size),
                            styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                            backing: .buffered, defer: false)
                        window.isReleasedWhenClosed = false
                        window.titleVisibility = .hidden
                        window.toolbarStyle = .unified
                        window.contentViewController = NSHostingController(rootView: view)
                    }
                    window.appearance = NSAppearance(named: light ? .aqua : .darkAqua)
                    window.setContentSize(size)
                    window.setFrameOrigin(.init(x: -4000, y: -4000))
                    window.orderFrontRegardless()
                    defer { window.close() }
                    try await Task.sleep(for: .milliseconds(500))
                    guard let view = window.contentView?.superview,
                          let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds)
                    else { throw CocoaError(.fileWriteUnknown) }
                    view.cacheDisplay(in: view.bounds, to: bitmap)
                    guard let png = bitmap.representation(using: .png, properties: [:]) else { throw CocoaError(.fileWriteUnknown) }
                    try png.write(to: directory.appending(path: "\(name).png"))
                }
                for (name, bot) in [("standby", idle), ("call", active), ("muted", muted)] {
                    try await capture(name, CallBar(bot: bot, settings: {}, chat: {}), size: CallBar.size, bar: true)
                }
                try await capture("empty", MainWindow(bot: idle))
                try await capture("chat", MainWindow(bot: chat))
                try await capture("draft", MainWindow(bot: draft), light: true)
                try await capture("talking", MainWindow(bot: speaking))
                try await capture("hands-free-light", MainWindow(bot: active), light: true)
                try await capture("renamed", MainWindow(bot: renamed))
                try await capture("small", MainWindow(bot: narrow), size: small)
                try await capture("broken-small", MainWindow(bot: broken), size: small, light: true)
                let settings = CGSize(width: 470, height: 484)
                try await capture("settings", SettingsPanel(bot: active), size: settings)
                try await capture("profile", SettingsPanel(bot: chat, page: .bot), size: settings, light: true)
                try await capture("connection", SettingsPanel(bot: Bot(demo: .ready, connected: false)), size: settings)
                try await capture("bots", BotList(bot: chat, isMaking: .constant(false)), size: .init(width: 254, height: 220))
                exit(0)
            } catch {
                print("Couldn’t render snapshots: \(error)")
                exit(1)
            }
        }
        app.run()
    }
}

extension Bot {
    convenience init(demo phase: Phase, lines: [Brain.Line] = [], handsFree: Bool = false, muted: Bool = false, connected: Bool = true) {
        self.init(loading: false)
        show(phase, lines, handsFree, muted: muted, connected: connected)
    }
}
#endif
