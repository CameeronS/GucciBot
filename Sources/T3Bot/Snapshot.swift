#if DEBUG
import SwiftUI
import T3BotCore

/// `T3Bot --snapshot folder` draws the window in a few states, to check the layout without
/// a microphone or T3 Code. Debug builds only.
enum Snapshot {
    @MainActor static func run(folder: String) {
        let app = NSApplication.shared
        app.setActivationPolicy(.accessory)
        let talk: [Brain.Line] = [
            .init(isUser: true, text: "What's running right now?"),
            .init(isUser: false, text: "Just one thread, the voice bot for T3 Code. Everything else is finished."),
            .init(isUser: true, text: "Start a thread in my app project to fix the login bug, and use Codex."),
            .init(isUser: false, text: "I started a thread called Fix login bug in your app project, using Codex. I'll leave it running, so ask me about it whenever you like."),
        ]
        let fox = try? NSImage(data: Data(contentsOf: URL(fileURLWithPath: folder).appending(path: "icon.png")))
        let renamed = Bot(demo: .listening, lines: talk)
        renamed.show("Max", fox, others: ["Chef", "Coach"])
        let states: [(String, Bot, CGSize, NSAppearance.Name)] = [
            ("empty", Bot(demo: .ready, lines: []), .init(width: 980, height: 620), .darkAqua),
            ("talking", Bot(demo: .speaking, lines: talk), .init(width: 980, height: 620), .darkAqua),
            ("hands-free-light", Bot(demo: .listening, lines: talk, handsFree: true), .init(width: 980, height: 620), .aqua),
            ("renamed", renamed, .init(width: 980, height: 620), .darkAqua),
            ("broken-small", Bot(demo: .broken("I need the microphone. Allow T3Bot in System Settings, Privacy & Security, Microphone."), lines: []), .init(width: 671, height: 420), .aqua),
        ]
        Task {
            for (name, bot, size, appearance) in states {
                let window = NSWindow(
                    contentRect: .init(origin: .zero, size: size), styleMask: [.titled, .resizable, .fullSizeContentView],
                    backing: .buffered, defer: false)
                window.isReleasedWhenClosed = false
                window.appearance = NSAppearance(named: appearance)
                window.contentViewController = NSHostingController(rootView: MainWindow(bot: bot))
                window.setContentSize(size)
                window.setFrameOrigin(.init(x: -4000, y: -4000))
                window.orderFrontRegardless()
                try? await Task.sleep(for: .seconds(1.5))
                let view = window.contentView!.superview!
                let image = view.bitmapImageRepForCachingDisplay(in: view.bounds)!
                view.cacheDisplay(in: view.bounds, to: image)
                try? image.representation(using: .png, properties: [:])!
                    .write(to: URL(fileURLWithPath: folder).appending(path: "\(name).png"))
                window.close()
            }
            exit(0)
        }
        app.run()
    }
}

extension Bot {
    convenience init(demo phase: Phase, lines: [Brain.Line], handsFree: Bool = false) {
        self.init(loading: false)
        show(phase, lines, handsFree)
    }
}
#endif
