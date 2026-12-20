import SwiftUI
import GucciBotCore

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
            GucciBotApp.main()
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

struct GucciBotApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    @StateObject private var bot = Bot()
    @StateObject private var panel = CallPanel()
    @AppStorage("showInMenuBar") private var showInMenuBar = true

    var body: some Scene {
        Window("GucciBot", id: "main") { MainWindow(bot: bot, panel: panel) }
            .defaultSize(width: 640, height: 600)
            .windowToolbarStyle(.unified(showsTitle: false))
            .commands { SidebarCommands() }
        Settings { SettingsPanel(bot: bot) }
        MenuBarExtra(isInserted: $showInMenuBar) { MenuItems(bot: bot, panel: panel) } label: {
            Image(systemName: icon).accessibilityLabel(bot.name)
        }
    }

    private var icon: String {
        switch bot.phase {
        case .loading: "ellipsis.circle"
        case .ready: "waveform"
        case .listening, .dictating: bot.isMicrophoneMuted ? "mic.slash.fill" : "mic.fill"
        case .transcribing: "text.cursor"
        case .thinking: "brain"
        case .speaking: "speaker.wave.2.fill"
        case .broken: "exclamationmark.triangle"
        }
    }
}

/// Closing the window leaves GucciBot running, so the hotkey still works.
private final class AppDelegate: NSObject, NSApplicationDelegate {
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }
}

private struct MenuItems: View {
    @ObservedObject var bot: Bot
    let panel: CallPanel
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        Text(bot.status)
        Divider()
        Button("Open \(bot.name)") {
            panel.restore { openWindow(id: "main") }
        }
        if bot.roster.bots.count > 1 {
            Picker("Talk to", selection: Binding(get: { bot.roster.currentId }, set: bot.switchTo)) {
                ForEach(bot.roster.bots) { Text($0.name).tag($0.id) }
            }
            .disabled(!bot.isUsable)
        }
        if bot.isDictating {
            if bot.phase == .dictating { Button("Finish Dictation", action: bot.finishDictation) }
            Button("Cancel Dictation", action: bot.cancelDictation)
        } else if bot.isHandsFree {
            Button(bot.isMicrophoneMuted ? "Unmute Microphone" : "Mute Microphone", action: bot.toggleMute)
            Button("End Call", action: bot.hangUp)
        } else if bot.hasMicrophoneAccess {
            Button("Start Hands-free") { panel.startCall(bot) }.disabled(!bot.isUsable)
        } else {
            MicrophoneAccessButton()
        }
        if bot.phase == .thinking || bot.phase == .speaking { Button("Stop", action: bot.stopTalking) }
        Divider()
        SettingsLink()
        Button("Quit GucciBot") { NSApp.terminate(nil) }
    }
}
