import SwiftUI
import GucciBotCore

struct MainWindow: View {
    @ObservedObject var bot: Bot
    var panel: CallPanel?
    @Environment(\.openWindow) private var openWindow
    @Environment(\.openSettings) private var openSettings
    @State private var isMaking = false
    @State private var isDropping = false
    @State private var compactHeader = false
    @SceneStorage("showBotSidebar") private var showSidebar: Bool?

    var body: some View {
        NavigationSplitView(columnVisibility: Binding(
            get: { (showSidebar ?? (bot.roster.bots.count > 1)) ? .all : .detailOnly },
            set: { showSidebar = $0 != .detailOnly }
        )) {
            BotList(bot: bot, isMaking: $isMaking, inSidebar: true)
                .navigationSplitViewColumnWidth(min: 140, ideal: 156, max: 230)
        } detail: {
            chat
        }
        .onGeometryChange(for: Bool.self) { $0.size.width < 540 } action: { compactHeader = $0 }
        .sheet(isPresented: $isMaking) { NewBotForm(bot: bot) }
    }

    private var chat: some View {
        VStack(spacing: 0) {
            if bot.lines.isEmpty {
                Welcome(bot: bot)
            } else {
                Transcript(bot: bot).id(bot.roster.currentId)
            }
            if let problem = bot.problem {
                Notice(text: problem, dismiss: bot.dismissProblem)
                    .padding(.horizontal, 24).padding(.bottom, 10)
            }
            if bot.isBroken {
                Button("Try Again") { Task { await bot.load() } }
                    .buttonStyle(.borderedProminent).controlSize(.large).padding(.bottom, 28)
            } else {
                Composer(bot: bot, draft: bot.draft, isDropping: isDropping)
                    .id(bot.roster.currentId)
                    .padding(.horizontal, 20).padding(.bottom, 20)
            }
        }
        .frame(maxWidth: 760)
        .frame(minWidth: 400, maxWidth: .infinity, minHeight: 420, maxHeight: .infinity)
        .background(Color(nsColor: .textBackgroundColor).ignoresSafeArea())
        .background {
            if let panel {
                WindowReader { window in
                    panel.attach(to: window, bot: bot,
                                 openChat: { [openWindow] in openWindow(id: "main") },
                                 settings: { [openSettings] in openSettings() })
                }
            }
        }
        .onDrop(of: [.fileURL, .image], isTargeted: $isDropping) { items in
            guard !bot.isBroken, bot.draft.canAttach else { return false }
            bot.draft.attach(items)
            return true
        }
        .navigationTitle(bot.name)
        .toolbar(removing: .title)
        .toolbarBackground(.hidden, for: .windowToolbar)
        .toolbar {
            ToolbarItem(placement: .principal) {
                ChatHeader(bot: bot, compact: compactHeader, isMaking: $isMaking)
            }
            ToolbarItemGroup {
                Button(action: bot.newConversation) {
                    Label("New Conversation", systemImage: "square.and.pencil")
                }
                .help("New Conversation").keyboardShortcut("n")
                .disabled(!bot.isUsable)
                SettingsLink { Label("Settings", systemImage: "gearshape") }.help("Settings")
            }
        }
    }
}

private struct ChatHeader: View {
    @ObservedObject var bot: Bot
    let compact: Bool
    @Binding var isMaking: Bool
    @State private var showBots = false
    @Environment(\.colorScheme) private var scheme

    private var showLevel: Bool {
        bot.isHandsFree || bot.phase == .dictating || bot.phase == .listening
    }

    var body: some View {
        HStack(spacing: compact ? 4 : 12) {
            botPicker
            if !compact && showLevel { waveform.frame(width: 64, height: 22) }
            if bot.isHandsFree {
                HStack(spacing: 5) {
                    MuteButton(bot: bot, diameter: 30)
                    HangUpButton(bot: bot, diameter: 30)
                }
            } else if bot.phase == .listening {
                Button(action: bot.stopListening) { Label("Send Recording", systemImage: "arrow.up") }
                    .buttonStyle(RoundControl(diameter: 30, prominent: true)).help("Send Recording")
            } else if !bot.isDictating {
                if bot.hasMicrophoneAccess { startCall }
                else { MicrophoneAccessButton().buttonStyle(RoundControl(diameter: 30)) }
            }
        }
        .padding(.horizontal, compact ? 2 : 4)
        // At minimum width, reserve the full call width so AppKit keeps clear of the sidebar button.
        .frame(width: compact ? 169 : nil)
        .fixedSize()
    }

    private var botPicker: some View {
        Button { showBots.toggle() } label: {
            HStack(spacing: compact ? 3 : 5) {
                if !bot.lines.isEmpty || bot.isHandsFree || bot.isDictating {
                    LiveFace(bot: bot).frame(width: compact ? 28 : 32, height: compact ? 28 : 32)
                }
                VStack(spacing: 1) {
                    Text(bot.name).font(.system(size: 14, weight: .semibold))
                        .allowsTightening(true).minimumScaleFactor(0.85)
                    if compact && showLevel && !bot.isMicrophoneMuted {
                        waveform.frame(height: 11)
                    } else if bot.phase != .ready && bot.isUsable {
                        Text(bot.isMicrophoneMuted && bot.phase == .listening ? "Muted" : bot.status)
                            .font(.system(size: 11)).foregroundStyle(.secondary).minimumScaleFactor(0.85)
                    }
                }
                .lineLimit(1).truncationMode(.middle)
                // Keep mute and hang-up in place when the status changes during a call.
                .frame(width: compact && showLevel ? 51 : nil)
                .frame(minWidth: !compact && bot.isHandsFree ? 72 : nil)
                Image(systemName: "chevron.down").font(.system(size: 10, weight: .semibold)).foregroundStyle(.secondary)
            }
            .frame(maxWidth: compact ? 124 : 134)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Switch bots, \(bot.name)")
        .accessibilityValue(bot.status)
        .help("Switch bots or create a bot")
        .popover(isPresented: $showBots) {
            BotList(bot: bot, isMaking: $isMaking)
        }
    }

    private var startCall: some View {
        Button { bot.setHandsFree(true) } label: {
            HStack(spacing: 5) {
                Image(systemName: "phone.fill")
                if !compact { Text("Hands-free") }
            }
            .font(.system(size: 12, weight: .semibold))
            .padding(.horizontal, compact ? 0 : 11)
            .frame(minWidth: 30, minHeight: 30)
            .contentShape(Capsule())
        }
        .buttonStyle(CallButtonStyle())
        .accessibilityLabel("Start Hands-free")
        .disabled(!bot.isUsable)
        .help("Start a hands-free call")
    }

    private var waveform: some View {
        SoundLevel(meter: bot.meter, color: scheme == .dark ? bot.color : .primary)
            .help(bot.status)
    }
}

private struct CallButtonStyle: ButtonStyle {
    @Environment(\.colorScheme) private var scheme
    @Environment(\.isEnabled) private var enabled
    @State private var hovering = false

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .foregroundStyle(scheme == .dark ? .black : .white)
            .background(scheme == .dark ? Color.white : Color(white: 0.12), in: Capsule())
            .opacity(!enabled ? 0.4 : configuration.isPressed ? 0.65 : hovering ? 0.86 : 1)
            .onHover { hovering = $0 }
    }
}

private struct Welcome: View {
    @ObservedObject var bot: Bot

    var body: some View {
        ViewThatFits(in: .vertical) {
            VStack(spacing: 12) {
                LiveFace(bot: bot).frame(width: 122, height: 122)
                if bot.phase == .ready {
                    Text("How can I help?").font(.system(size: 24, weight: .semibold))
                    Group {
                        if bot.hasMicrophoneAccess {
                            HStack(spacing: 5) {
                                Text("Hold")
                                HotkeyLabel(shortcut: bot.shortcut)
                                Text("to talk from anywhere")
                            }
                        } else {
                            Text("Type a message or attach an image")
                        }
                    }
                    .font(.system(size: 13)).foregroundStyle(.secondary)
                    .accessibilityElement(children: .combine)
                } else if bot.isBroken {
                    Text("Couldn’t start \(bot.name)").font(.title2.weight(.semibold))
                    Text(bot.status).foregroundStyle(.secondary).textSelection(.enabled).frame(maxWidth: 360)
                } else {
                    Text(bot.status).font(.title3.weight(.medium)).contentTransition(.numericText())
                }
            }
            .padding(.vertical, 16)
            HStack(spacing: 10) {
                LiveFace(bot: bot).frame(width: 50, height: 50)
                Text(bot.status).font(.callout).foregroundStyle(.secondary).textSelection(.enabled)
            }
            .padding(.vertical, 12)
            Color.clear
        }
        .multilineTextAlignment(.center)
        .padding(.horizontal, 22)
        .frame(maxWidth: .infinity, minHeight: 0, maxHeight: .infinity)
    }
}

struct HotkeyLabel: View {
    let shortcut: Shortcut

    var body: some View {
        let modifiers = shortcut.label.prefix { "⌃⌥⇧⌘".contains($0) }
        let parts = modifiers.map(String.init) + [String(shortcut.label.dropFirst(modifiers.count))]
        HStack(spacing: 3) {
            ForEach(parts.indices, id: \.self) { i in
                Text(parts[i])
                    .font(.system(size: 12, weight: .medium))
                    .padding(.horizontal, 5).frame(minWidth: 21, minHeight: 21)
                    .background(.primary.opacity(0.05), in: .rect(cornerRadius: 5))
                    .overlay(RoundedRectangle(cornerRadius: 5).stroke(.primary.opacity(0.12), lineWidth: 0.7))
            }
        }
        .accessibilityElement(children: .ignore).accessibilityLabel(shortcut.label)
    }
}

private struct Transcript: View {
    @ObservedObject var bot: Bot

    var body: some View {
        ScrollView {
            LazyVStack(spacing: 21) {
                ForEach(bot.lines) { line in
                    if line.isUser {
                        VStack(alignment: .trailing, spacing: 6) {
                            attachments(for: line)
                            if !line.text.isEmpty {
                                Text(line.text)
                                    .textSelection(.enabled)
                                    .padding(.vertical, 10).padding(.horizontal, 15)
                                    .background(.primary.opacity(0.065), in: .rect(cornerRadius: 19))
                                    .accessibilityLabel("You, \(line.text)")
                            }
                        }
                        .frame(maxWidth: 490, alignment: .trailing).padding(.leading, 50)
                        .frame(maxWidth: .infinity, alignment: .trailing)
                    } else if line.isNote {
                        HStack(alignment: .top, spacing: 10) {
                            Image(systemName: "arrow.turn.down.right").frame(width: 31).accessibilityHidden(true)
                            VStack(alignment: .leading, spacing: 6) {
                                Text(line.text).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
                                attachments(for: line)
                            }
                        }
                        .font(.system(size: 13)).foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    } else {
                        HStack(alignment: .top, spacing: 10) {
                            Face(mood: .awake, icon: bot.icon, color: bot.color, isStill: true)
                                .frame(width: 31, height: 31).offset(y: -5)
                            Text(line.text)
                                .textSelection(.enabled)
                                .accessibilityLabel("\(bot.name), \(line.text)")
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        .padding(.trailing, 22)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
                if bot.phase == .thinking && !bot.draft.isSending {
                    Label("Thinking…", systemImage: "ellipsis")
                        .foregroundStyle(.secondary).frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            .font(.system(size: 15)).lineSpacing(3)
            .padding(.horizontal, 25).padding(.vertical, 16)
        }
        .defaultScrollAnchor(.bottom)
        .defaultScrollAnchor(.top, for: .alignment)
        // Keep part of the spacing outside the scroll view so it stops below the transparent toolbar.
        .padding(.vertical, 8)
    }

    @ViewBuilder private func attachments(for line: Brain.Line) -> some View {
        if !line.input.images.isEmpty {
            ImageStrip(images: line.input.images, alignment: line.isUser ? .trailing : .leading)
        } else if line.imageCount > 0 {
            Label(line.imageCount == 1 ? "1 image attached" : "\(line.imageCount) images attached", systemImage: "photo")
                .font(.callout).foregroundStyle(.secondary)
        }
    }
}

struct Notice: View {
    var text: String
    var dismiss: () -> Void

    var body: some View {
        HStack(spacing: 8) {
            Image(systemName: "exclamationmark.circle").foregroundStyle(.orange).accessibilityHidden(true)
            Text(text).font(.callout).textSelection(.enabled).lineLimit(3).help(text)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
            Button(action: dismiss) { Image(systemName: "xmark.circle.fill") }
                .buttonStyle(.plain).foregroundStyle(.secondary).accessibilityLabel("Dismiss")
        }
    }
}

extension Bot {
    var isBroken: Bool { if case .broken = phase { true } else { false } }
    var isUsable: Bool { if case .loading = phase { false } else { !isBroken } }

    var status: String {
        switch phase {
        case .loading(let what), .broken(let what): what
        case .ready: hasMicrophoneAccess ? "Hold \(shortcut.label) to talk" : "Ready to chat"
        case .dictating: "Dictating…"
        case .transcribing: "Transcribing…"
        case .listening: isMicrophoneMuted ? "Microphone muted" : isHearingSpeech ? "Hearing you…" : "Listening…"
        case .thinking: draft.isSending ? "Sending…" : "Thinking…"
        case .speaking: "Speaking…"
        }
    }

    var mood: BotFace.Mood {
        switch phase {
        case .loading, .broken: .asleep
        case .ready: .awake
        case .dictating: .listening
        case .transcribing: .thinking
        case .listening: isMicrophoneMuted ? .awake : .listening
        case .thinking: .thinking
        case .speaking: .speaking
        }
    }
}
