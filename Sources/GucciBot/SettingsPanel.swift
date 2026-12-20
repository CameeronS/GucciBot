import AVFoundation
import SwiftUI
import GucciBotCore

/// The macOS Settings window is shared by the chat, menu bar and compact call.
struct SettingsPanel: View {
    enum Page { case general, bot }

    @ObservedObject var bot: Bot
    @State var page: Page = .general

    var body: some View {
        VStack(spacing: 0) {
            Picker("Settings", selection: $page) {
                Text("General").tag(Page.general)
                Text("Bot Profile").tag(Page.bot)
            }
            .labelsHidden().pickerStyle(.segmented).frame(width: 218)
            .padding(.top, 14)
            if let problem = bot.problem {
                Notice(text: problem, dismiss: bot.dismissProblem).padding(.horizontal, 22).padding(.top, 14)
            }
            switch page {
            case .general:
                GeneralSettings(bot: bot)
            case .bot:
                BotSettings(bot: bot, profile: bot.roster.current).id(bot.roster.currentId)
            }
        }
        .formStyle(.grouped)
        .frame(width: 470, height: 484)
    }
}

private struct GeneralSettings: View {
    private static let codeCommand = "t3 auth pairing create --ttl 5m"
    @ObservedObject var bot: Bot
    @AppStorage("showInMenuBar") private var showInMenuBar = true

    var body: some View {
        Form {
            Section("Voice") {
                if bot.hasMicrophoneAccess {
                    LabeledContent("Hold to talk") { ShortcutRecorder(bot: bot) }
                } else {
                    LabeledContent("Microphone off") { MicrophoneAccessButton() }
                    Text("To talk, allow microphone access in System Settings and reopen GucciBot.")
                        .font(.callout).foregroundStyle(.secondary)
                }
                Picker("Reply after", selection: $bot.pause) {
                    Text("Short pause").tag(Bot.Pause.short)
                    Text("Normal pause").tag(Bot.Pause.normal)
                    Text("Long pause").tag(Bot.Pause.long)
                }
                Toggle("Announce thread updates", isOn: $bot.speaksUp)
                if bot.isHandsFree && !bot.isMicrophoneMuted {
                    // Only available while the microphone is open.
                    LabeledContent("Voice isolation") {
                        Button("Microphone Mode…") { AVCaptureDevice.showSystemUserInterface(.microphoneModes) }
                    }
                    .help("Choose Voice Isolation to filter out nearby voices and TV audio.")
                }
            }
            Section("T3 Code") {
                LabeledContent("Direct connection") {
                    if bot.isConnected {
                        Label("Connected", systemImage: "checkmark.circle.fill")
                            .foregroundStyle(.secondary, .green)
                    } else {
                        Button(bot.isConnecting ? "Waiting…" : "Connect…", action: bot.connect)
                            .disabled(!bot.isUsable || bot.isConnecting)
                    }
                }
                if bot.isConnecting {
                    Text("Run this command in Terminal. Paste the code in the browser and choose **Full access**.")
                        .font(.callout).foregroundStyle(.secondary)
                    HStack {
                        Text(Self.codeCommand).font(.callout.monospaced()).textSelection(.enabled)
                        Spacer()
                        Button("Copy") {
                            NSPasteboard.general.clearContents()
                            NSPasteboard.general.setString(Self.codeCommand, forType: .string)
                        }
                    }
                } else if !bot.isConnected {
                    Text("Connect for image attachments, faster replies and access to linked machines.")
                        .font(.callout).foregroundStyle(.secondary)
                }
            }
            Section("App") {
                Toggle("Show in menu bar", isOn: $showInMenuBar)
            }
        }
    }
}

struct MicrophoneAccessButton: View {
    var body: some View {
        Button {
            if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone") {
                NSWorkspace.shared.open(url)
            }
        } label: {
            Label("Microphone Settings…", systemImage: "mic.slash")
        }
        .help("To talk, allow microphone access in System Settings and reopen GucciBot.")
    }
}

private struct BotSettings: View {
    private enum Field { case name, job }
    @ObservedObject var bot: Bot
    let profile: Profile
    @State private var name = ""
    @State private var job = ""
    @State private var choosing = false
    @FocusState private var editing: Field?

    var body: some View {
        Form {
            Section {
                HStack(spacing: 14) {
                    LiveFace(bot: bot).frame(width: 66, height: 66)
                    VStack(alignment: .leading, spacing: 6) {
                        Text(profile.name).font(.title3.weight(.semibold)).lineLimit(1)
                        HStack {
                            Button("Choose Icon…") { choosing = true }
                            if bot.icon != nil { Button("Use Original", action: bot.useOriginalIcon) }
                        }
                    }
                }
                TextField("Name", text: $name)
                    .focused($editing, equals: .name).onSubmit { save(.name) }
                    .onChange(of: profile.name, initial: true) { name = profile.name }
                TextField("What it does", text: $job, prompt: Text("Anything"), axis: .vertical)
                    .lineLimit(1...4).focused($editing, equals: .job).onSubmit { save(.job) }
                    .onChange(of: profile.job, initial: true) { job = profile.job }
            }
            Section("Brain and voice") {
                if !bot.models.isEmpty {
                    Picker("Brain", selection: Binding(get: { bot.modelId }, set: bot.choose(model:))) {
                        ForEach(providers, id: \.self) { provider in
                            Section(provider) {
                                ForEach(bot.models.filter { $0.providerName == provider && (!$0.isLegacy || $0.id == bot.modelId) }) {
                                    Text($0.name).tag($0.id)
                                }
                            }
                        }
                    }
                }
                if !bot.voices.isEmpty {
                    Picker("Voice", selection: Binding(get: { bot.voice }, set: bot.choose(voice:))) {
                        ForEach(bot.voices, id: \.self) { Text($0) }
                    }
                }
            }
        }
        .disabled(!bot.isUsable)
        .onChange(of: editing) { old, _ in save(old) }
        .onDisappear { save(editing) }
        .fileImporter(isPresented: $choosing, allowedContentTypes: [.image]) { result in
            bot.chooseIcon(result, for: profile.id)
        }
    }

    private func save(_ field: Field?) {
        switch field {
        case .name:
            bot.rename(name, profile.id)
            name = bot.roster[profile.id]?.name ?? ""
        case .job:
            bot.change(job: job, of: profile.id)
        case nil: break
        }
    }

    private var providers: [String] {
        bot.models.map(\.providerName).reduce(into: []) { if !$0.contains($1) { $0.append($1) } }
    }
}

/// Shows the hotkey. Click it, then press the new one. Escape or clicking again keeps the old one.
private struct ShortcutRecorder: View {
    @ObservedObject var bot: Bot
    @State private var monitor: Any?

    var body: some View {
        Button { monitor == nil ? record() : finish(nil) } label: {
            if monitor == nil { HotkeyLabel(shortcut: bot.shortcut) } else { Text("Press keys…") }
        }
            .buttonStyle(.plain)
            .help("Click, then press a key with ⌃, ⌥ or ⌘")
            .accessibilityLabel(monitor == nil ? "Hotkey, \(bot.shortcut.label). Click to change." : "Press the new hotkey")
            .onDisappear { if monitor != nil { finish(nil) } }
            .onReceive(NotificationCenter.default.publisher(for: NSWindow.didResignKeyNotification)) { _ in
                if monitor != nil { finish(nil) }
            }
    }

    private func record() {
        bot.pauseHotkey()
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
            if event.keyCode == 53 { finish(nil) } else if let shortcut = Shortcut(event) { finish(shortcut) } else { NSSound.beep() }
            return nil
        }
    }

    private func finish(_ shortcut: Shortcut?) {
        if let monitor { NSEvent.removeMonitor(monitor) }
        monitor = nil
        bot.choose(shortcut: shortcut)
    }
}
