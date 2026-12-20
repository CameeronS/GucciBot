#if DEBUG
import SwiftUI
import GucciBotCore

/// Draw the actual chat, settings and floating call panel without a microphone, hotkey or T3 Code session.
enum Snapshot {
    @MainActor static func run(folder: String) {
        let app = NSApplication.shared
        app.setActivationPolicy(.accessory)
        let directory = URL(fileURLWithPath: folder, isDirectory: true)
        let talk: [Brain.Line] = [
            .init(isUser: true, text: "What’s running right now?"),
            .init(isUser: false, text: "The dashboard tests are running. The login screen is ready for review."),
            .init(isUser: true, text: "Ask Dashboard to add a dark theme."),
            .init(isUser: false, text: "Sent to Dashboard: “Add a dark theme.”"),
        ]
        let small = CGSize(width: 400, height: 420)
        let idle = Bot(demo: .ready)
        let home = Bot(demo: .ready)
        home.show("GucciBot", nil, others: ["Chef", "Coach"])
        let many = Bot(demo: .ready, lines: talk)
        many.show("GucciBot", nil, others: ["Chef", "Coach", "Research Assistant", "Editor", "Trip Planner", "Atlas",
                                         "Nova", "Recipe Helper", "Daily Brief", "Designer", "Scout", "Tutor"])
        let speaking = Bot(demo: .speaking, lines: talk)
        let active = Bot(demo: .listening, lines: talk, handsFree: true)
        let muted = Bot(demo: .listening, lines: talk, handsFree: true, muted: true)
        let call = Bot(demo: .listening, lines: talk, handsFree: true)
        call.show("GucciBot", nil, others: ["Chef", "Coach"])
        call.draft.text = "Can you check the mobile layout too?"
        let dictating = Bot(demo: .dictating, lines: talk)
        dictating.draft.dictation = "Can you check the mobile layout too?"
        let chat = Bot(demo: .ready, lines: talk)
        chat.talk(to: chat.contacts.first)
        chat.show("GucciBot", nil, others: ["Chef", "Coach"])
        let draft = Bot(demo: .ready, lines: Array(talk.prefix(2)))
        draft.draft.text = "Can we make the call controls look like this?"
        let crowded = Bot(demo: .ready, connected: false)
        crowded.draft.text = String(repeating: "Here is an example of a long message. ", count: 10)
        var sent: [Brain.Line] = []
        if let data = try? Data(contentsOf: directory.appending(path: "image.png")),
           let image = try? ChatImage(data: data, name: "Reference.png") {
            draft.draft.images = [image]
            crowded.draft.images = [image]
            sent.append(.init(isUser: true, text: draft.draft.text, input: .typed([image])))
            sent.append(.init(isUser: false, text: "I’ll use a dark bar with a live waveform, mute and end call."))
        }
        var note = Brain.Line(isUser: false, text: "Chef sent: “What’s a good lunch before a run?”")
        note.isNote = true
        let inbox = Bot(demo: .ready, lines: [
            note, .init(isUser: false, text: "A banana and some toast about an hour beforehand."),
            .init(isUser: true, text: "Tell Chef we have bananas."),
            .init(isUser: false, text: "Sent to Chef: “We have bananas.”"),
        ])
        inbox.show("Coach", nil, others: ["Chef"])
        if sent.isEmpty {
            sent = [.init(isUser: true, text: draft.draft.text, input: .typed([]), imageCount: 1)]
        }
        let renamed = Bot(demo: .listening, lines: talk)
        renamed.show("Max", NSImage(contentsOf: directory.appending(path: "icon.png")), others: ["Chef", "Coach"])
        let narrow = Bot(demo: .ready, lines: talk)
        narrow.show("Another bot with a longer name", nil, others: [])
        narrow.talk(to: .init(thread: .init(id: "long"), name: "Fix the occasional login failure on the main branch", machine: "This Mac"))
        let broken = Bot(demo: .broken("I can’t find a provider that’s ready. Set one up in T3 Code, then try again."))
        let noMicrophone = Bot(demo: .ready)
        noMicrophone.show(.ready, [], false, microphone: false)

        Task {
            do {
                try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
                @MainActor func capture<V: View>(
                    _ name: String, _ view: V, size: CGSize = CGSize(width: 640, height: 600), light: Bool = false, borderless: Bool = false
                ) async throws {
                    let window: NSWindow
                    if borderless {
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
                    window.makeFirstResponder(nil)
                    defer { window.close() }
                    try await Task.sleep(for: .milliseconds(500))
                    guard let view = borderless ? window.contentView : window.contentView?.superview,
                          let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds)
                    else { throw CocoaError(.fileWriteUnknown) }
                    view.cacheDisplay(in: view.bounds, to: bitmap)
                    guard let png = bitmap.representation(using: .png, properties: [:]) else { throw CocoaError(.fileWriteUnknown) }
                    try png.write(to: directory.appending(path: "\(name).png"))
                }
                for (name, bot) in [("standby", idle), ("call", active), ("muted", muted)] {
                    try await capture(name, CallBar(bot: bot, settings: {}, chat: {}), size: CallBar.size, borderless: true)
                }
                try await capture("empty", MainWindow(bot: idle))
                try await capture("chat", MainWindow(bot: chat))
                try await capture("hands-free", MainWindow(bot: call))
                try await capture("hands-free-small", MainWindow(bot: active), size: small)
                try await capture("hands-free-muted", MainWindow(bot: muted), size: small, light: true)
                try await capture("dictation", MainWindow(bot: dictating))
                try await capture("dictation-small", MainWindow(bot: dictating), size: small, light: true)
                try await capture("sidebar-home", MainWindow(bot: home))
                try await capture("sidebar-many", MainWindow(bot: many), size: .init(width: 640, height: 480))
                try await capture("sidebar-small", MainWindow(bot: chat), size: small)
                try await capture("sidebar-light", MainWindow(bot: chat), size: .init(width: 760, height: 600), light: true)
                try await capture("draft", MainWindow(bot: draft), light: true)
                try await capture("sent", MainWindow(bot: Bot(demo: .ready, lines: sent)))
                try await capture("inbox", MainWindow(bot: inbox), light: true)
                try await capture("crowded", MainWindow(bot: crowded), size: small)
                try await capture("talking", MainWindow(bot: speaking))
                try await capture("hands-free-light", MainWindow(bot: active), light: true)
                try await capture("renamed", MainWindow(bot: renamed))
                try await capture("small", MainWindow(bot: narrow), size: small)
                try await capture("broken-small", MainWindow(bot: broken), size: small, light: true)
                try await capture("text-only", MainWindow(bot: noMicrophone), size: small, light: true)
                let settings = CGSize(width: 470, height: 484)
                try await capture("settings", SettingsPanel(bot: active), size: settings)
                try await capture("profile", SettingsPanel(bot: chat, page: .bot), size: settings, light: true)
                try await capture("connection", SettingsPanel(bot: Bot(demo: .ready, connected: false)), size: settings)
                try await capture("bots", BotList(bot: chat, isMaking: .constant(false))
                    .background(Color(nsColor: .windowBackgroundColor), in: .rect(cornerRadius: 16)),
                    size: .init(width: 254, height: 220), borderless: true)
                try await capture("new-bot", NewBotForm(bot: chat), size: .init(width: 400, height: 270), light: true)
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
