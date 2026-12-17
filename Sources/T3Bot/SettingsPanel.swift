import AVFoundation
import SwiftUI
import T3BotCore

struct SettingsPanel: View {
    private static let codeCommand = "t3 auth pairing create --ttl 5m"
    @ObservedObject var bot: Bot
    @State private var newName = ""
    @State private var newJob = ""
    /// Whose job is being edited. Clicking another bot ends the editing too, and must not save it there.
    @State private var editedBot = ""
    @FocusState private var isEditingJob: Bool
    @AppStorage("showInMenuBar") private var showInMenuBar = true

    var body: some View {
        Form {
            Section("Talking") {
                LabeledContent("Hotkey") { ShortcutRecorder(bot: bot) }
                Picker("Reply after", selection: $bot.pause) {
                    Text("Short pause").tag(Bot.Pause.short)
                    Text("Normal pause").tag(Bot.Pause.normal)
                    Text("Long pause").tag(Bot.Pause.long)
                }
                Toggle("Speak up when a thread is done", isOn: $bot.speaksUp)
                Text("Hold the hotkey to talk from any app. Hands-free works like a phone call: just talk, and talk over \(bot.name) to cut in.")
                    .font(.callout).foregroundStyle(.secondary)
                if bot.isHandsFree {
                    // macOS only offers this while the microphone is open, and only the user can change it.
                    LabeledContent("TV or people nearby?") {
                        Button("Microphone Mode…") { AVCaptureDevice.showSystemUserInterface(.microphoneModes) }
                    }
                    Text("Pick **Voice Isolation** to keep other sounds out.").font(.callout).foregroundStyle(.secondary)
                }
            }
            Section("Bot") {
                TextField("Name", text: $newName)
                    .onSubmit { bot.rename(newName); newName = bot.name }
                    .onChange(of: bot.name, initial: true) { newName = bot.name }
                // Saving makes the bot read its instructions again, so wait until they're done typing.
                TextField("What it does", text: $newJob, prompt: Text("Anything"), axis: .vertical)
                    .lineLimit(1...6).focused($isEditingJob)
                    .onSubmit { bot.change(job: newJob, of: editedBot) }
                    .onChange(of: isEditingJob) { if !isEditingJob { bot.change(job: newJob, of: editedBot) } }
                    .onChange(of: bot.roster.current, initial: true) { old, new in
                        if old != new, old.id == new.id, old.job == new.job { return }
                        if isEditingJob { bot.change(job: newJob, of: editedBot) }
                        (newJob, editedBot) = (new.job, new.id)
                    }
                LabeledContent("Icon") {
                    if bot.icon == nil { Text("Original").foregroundStyle(.secondary) } else {
                        Button("Use Original", action: bot.useOriginalIcon)
                    }
                }
                Text("Or just ask: “Call yourself Max, and find a fox for your icon.”")
                    .font(.callout).foregroundStyle(.secondary)
                Picker("Brain", selection: Binding(get: { bot.modelId }, set: bot.choose(model:))) {
                    ForEach(providers, id: \.self) { provider in
                        Section(provider) {
                            ForEach(bot.models.filter { $0.providerName == provider && (!$0.isLegacy || $0.id == bot.modelId) }) {
                                Text($0.name).tag($0.id)
                            }
                        }
                    }
                }
                Picker("Voice", selection: Binding(get: { bot.voice }, set: bot.choose(voice:))) {
                    ForEach(bot.voices, id: \.self) { Text($0) }
                }
            }
            .disabled(!bot.isUsable)
            Section("T3 Code") {
                LabeledContent("Direct connection") {
                    if bot.isConnected {
                        Label("On", systemImage: "checkmark.circle.fill").foregroundStyle(.green)
                    } else {
                        Button(bot.isConnecting ? "Waiting…" : "Connect…", action: bot.connect).disabled(bot.isConnecting)
                    }
                }
                if bot.isConnecting {
                    Text("On the page that just opened, paste a sign-in code and pick **Full access**. To get a code, run this in Terminal:")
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
                    Text("Makes T3Bot answer faster and lets it check all your machines while you talk. You approve it once in your browser.")
                        .font(.callout).foregroundStyle(.secondary)
                }
            }
            .disabled(!bot.isUsable)
            Section("App") {
                Toggle("Show in menu bar", isOn: $showInMenuBar)
            }
        }
        .formStyle(.grouped)
        .multilineTextAlignment(.leading)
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
        Button(monitor == nil ? bot.shortcut.label : "Press keys…") { monitor == nil ? record() : finish(nil) }
            .help("Click, then press a key with ⌃, ⌥ or ⌘")
            .accessibilityLabel(monitor == nil ? "Hotkey, \(bot.shortcut.label). Click to change." : "Press the new hotkey")
            .onDisappear { if monitor != nil { finish(nil) } }
            .onReceive(NotificationCenter.default.publisher(for: NSApplication.didResignActiveNotification)) { _ in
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

