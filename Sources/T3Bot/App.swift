import SwiftUI
import T3BotCore

@main
enum Main {
    @MainActor static func main() throws {
        let arguments = CommandLine.arguments
        #if DEBUG
        if let flag = arguments.firstIndex(of: "--snapshot"), flag + 1 < arguments.count {
            return Snapshot.run(folder: arguments[flag + 1])
        }
        #endif
        if arguments.contains("--self-test") {
            SelfTest.run()
        } else if arguments.contains("--connect") {
            connect()
        } else if let flag = arguments.firstIndex(of: "--make-icon"), flag + 1 < arguments.count {
            try IconMaker.run(folder: arguments[flag + 1])
        } else {
            T3BotApp.main()
        }
    }

    /// The same approval as the Connect button, for use from a terminal.
    private static func connect() {
        Task {
            do {
                try await T3SignIn.run { NSWorkspace.shared.open($0) }.save(to: AppPaths.credential)
                print("Connected.")
                exit(0)
            } catch { print("Not connected: \(error.localizedDescription)"); exit(1) }
        }
        dispatchMain()
    }
}

struct T3BotApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    @StateObject private var bot = Bot()
    @AppStorage("showInMenuBar") private var showInMenuBar = true

    var body: some Scene {
        Window("T3Bot", id: "main") { MainWindow(bot: bot) }
            .defaultSize(width: 980, height: 620)
        MenuBarExtra(isInserted: $showInMenuBar) { MenuItems(bot: bot) } label: {
            Image(systemName: icon).accessibilityLabel(bot.name)
        }
    }

    private var icon: String {
        switch bot.phase {
        case .loading: "ellipsis.circle"
        case .ready: "waveform"
        case .listening: "mic.fill"
        case .thinking: "brain"
        case .speaking: "speaker.wave.2.fill"
        case .broken: "exclamationmark.triangle"
        }
    }
}

/// Closing the window leaves T3Bot running, so the hotkey still works.
private final class AppDelegate: NSObject, NSApplicationDelegate {
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }
}

private struct MenuItems: View {
    @ObservedObject var bot: Bot
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        Text(bot.status)
        Divider()
        Button("Open \(bot.name)") {
            openWindow(id: "main")
            NSApp.activate()
        }
        if bot.roster.bots.count > 1 {
            Picker("Talk to", selection: Binding(get: { bot.roster.currentId }, set: bot.switchTo)) {
                ForEach(bot.roster.bots) { Text($0.name).tag($0.id) }
            }
            .disabled(!bot.isUsable)
        }
        Toggle("Hands-free", isOn: Binding(get: { bot.isHandsFree }, set: bot.setHandsFree)).disabled(!bot.isUsable)
        if bot.phase == .thinking || bot.phase == .speaking { Button("Stop", action: bot.stopTalking) }
        Divider()
        Button("Quit T3Bot") { NSApp.terminate(nil) }
    }
}
