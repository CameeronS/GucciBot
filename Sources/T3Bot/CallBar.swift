import SwiftUI
import T3BotCore

/// The small window uses the same Bot as the chat. Showing or hiding it never opens the mic.
@MainActor final class CallPanel: NSObject, ObservableObject {
    private weak var main: NSWindow?
    private weak var bot: Bot?
    private(set) var window: BarWindow?

    func attach(to main: NSWindow, bot: Bot, openChat: @escaping () -> Void, settings: @escaping () -> Void) {
        guard main !== self.main else { return }
        let center = NotificationCenter.default
        center.removeObserver(self)
        self.main = main
        self.bot = bot
        center.addObserver(self, selector: #selector(show), name: NSWindow.didMiniaturizeNotification, object: main)
        center.addObserver(self, selector: #selector(hide), name: NSWindow.didDeminiaturizeNotification, object: main)
        center.addObserver(self, selector: #selector(hide), name: NSWindow.didBecomeKeyNotification, object: main)
        center.addObserver(self, selector: #selector(closing), name: NSWindow.willCloseNotification, object: main)

        let panel = window ?? Self.makePanel()
        panel.contentView = NSHostingView(rootView: CallBar(bot: bot, settings: {
            NSApp.activate()
            settings()
        }, chat: { [weak self] in self?.restore(openChat) },
           hide: { [weak self] in self?.hide() },
           ended: { [weak self] in
               // Closing the window during a call leaves the controls up until hang-up.
               if self?.main?.isMiniaturized != true { self?.hide() }
           }))
        window = panel
        if main.isMiniaturized { show() } else { hide() }
    }

    static func makePanel() -> BarWindow {
        let panel = BarWindow(contentRect: .init(origin: .zero, size: CallBar.size),
                            styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        panel.title = "T3Bot Call"
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = true
        panel.level = .floating
        panel.isFloatingPanel = true
        panel.hidesOnDeactivate = false
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle]
        panel.isReleasedWhenClosed = false
        return panel
    }

    func startCall(_ bot: Bot) {
        bot.setHandsFree(true)
        guard bot.isHandsFree else { return }
        if let main, main.isVisible, main.styleMask.contains(.miniaturizable), !main.styleMask.contains(.fullScreen) {
            main.miniaturize(nil)
        } else if main?.isVisible != true {
            show()
        }
    }

    func restore(_ openChat: () -> Void) {
        hide()
        if let main, main.isMiniaturized { main.deminiaturize(nil) }
        if let main, main.isVisible { main.makeKeyAndOrderFront(nil) } else { openChat() }
        NSApp.activate()
    }

    @objc private func closing() {
        bot?.finishDictation()
        if bot?.isHandsFree == true { show() } else { hide() }
    }

    @objc private func show() {
        guard let window else { return }
        if !window.isVisible { window.place(on: main?.screen) }
        window.orderFrontRegardless()
    }

    @objc private func hide() { window?.orderOut(nil) }
}

/// Moves when dragged by any part, also by a button, and stays where it was put. SwiftUI's own window
/// dragging ignores the mouse while another app is in front, which is when this bar is used.
final class BarWindow: NSPanel {
    private static let saved = "callBarPosition"
    /// Where the mouse is on screen. Tests replace it.
    var pointer: () -> CGPoint = { NSEvent.mouseLocation }
    private var grip: (mouse: CGPoint, origin: CGPoint)?
    private var isDragging = false

    override func sendEvent(_ event: NSEvent) {
        switch event.type {
        case .leftMouseDown:
            (grip, isDragging) = ((pointer(), frame.origin), false)
        case .leftMouseDragged:
            guard let grip else { break }
            let mouse = pointer()
            let moved = CGVector(dx: mouse.x - grip.mouse.x, dy: mouse.y - grip.mouse.y)
            // A click often slips a little.
            if !isDragging, hypot(moved.dx, moved.dy) < 4 { return }
            isDragging = true
            setFrameOrigin(.init(x: grip.origin.x + moved.dx, y: grip.origin.y + moved.dy))
            return
        case .leftMouseUp:
            defer { (grip, isDragging) = (nil, false) }
            guard isDragging else { break }
            keepOnScreen()
            UserDefaults.standard.set(NSStringFromPoint(frame.origin), forKey: Self.saved)
            // Letting go far outside a button doesn't press it.
            if let away = NSEvent.mouseEvent(
                with: .leftMouseUp, location: .init(x: -9999, y: -9999), modifierFlags: event.modifierFlags,
                timestamp: event.timestamp, windowNumber: windowNumber, context: nil,
                eventNumber: event.eventNumber, clickCount: event.clickCount, pressure: 0) { super.sendEvent(away) }
            return
        default: break
        }
        super.sendEvent(event)
    }

    /// Where the user left it, or at the top of the screen.
    func place(on screen: NSScreen?) {
        if let spot = UserDefaults.standard.string(forKey: Self.saved) {
            setFrameOrigin(NSPointFromString(spot))
            keepOnScreen()
        } else if let space = (screen ?? .main)?.visibleFrame {
            setFrameOrigin(.init(x: space.midX - frame.width / 2, y: space.maxY - frame.height - 18))
        }
    }

    /// A screen may be gone since last time, and a bar half off the edge is hard to grab.
    private func keepOnScreen() {
        func distance(_ screen: NSScreen) -> CGFloat {
            hypot(max(screen.frame.minX - frame.midX, 0, frame.midX - screen.frame.maxX),
                  max(screen.frame.minY - frame.midY, 0, frame.midY - screen.frame.maxY))
        }
        guard let space = NSScreen.screens.min(by: { distance($0) < distance($1) })?.visibleFrame else { return }
        setFrameOrigin(.init(x: min(max(frame.minX, space.minX), space.maxX - frame.width),
                             y: min(max(frame.minY, space.minY), space.maxY - frame.height)))
    }
}

/// SwiftUI owns the main window. Observe just that window, leaving its delegate and other windows alone.
struct WindowReader: NSViewRepresentable {
    let attach: (NSWindow) -> Void

    final class Reader: NSView {
        var attach: ((NSWindow) -> Void)?
        override func viewDidMoveToWindow() {
            if let window { attach?(window) }
        }
    }

    func makeNSView(context: Context) -> Reader {
        let view = Reader()
        view.attach = attach
        return view
    }

    func updateNSView(_ nsView: Reader, context: Context) {}
}

struct CallBar: View {
    static let size = CGSize(width: 350, height: 62)
    @ObservedObject var bot: Bot
    var settings: () -> Void
    var chat: () -> Void
    var hide: () -> Void = {}
    var ended: () -> Void = {}

    var body: some View {
        HStack(spacing: 6) {
            Menu {
                if bot.roster.bots.count > 1 {
                    Section("Bots") {
                        ForEach(bot.roster.bots) { profile in
                            Button(profile.name) { bot.switchTo(profile.id) }
                        }
                    }
                }
                ContactOptions(bot: bot)
            } label: {
                LiveFace(bot: bot).frame(width: 43, height: 43).contentShape(Rectangle())
            }
            .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden)
            .accessibilityLabel("Talking to \(bot.contact?.name ?? bot.name)")
            .help("Talking to \(bot.contact?.name ?? bot.name)").disabled(!bot.isUsable)
            activity
                .frame(maxWidth: .infinity, minHeight: 40)
                .padding(.trailing, 10)
            Button(action: settings) { Label("Settings", systemImage: "gearshape") }
                .buttonStyle(RoundControl(diameter: 40)).help("Settings")
            Button(action: chat) { Label("Open Chat", systemImage: "ellipsis.bubble") }
                .buttonStyle(RoundControl(diameter: 40)).help("Open Chat")
            if bot.isDictating {
                DictationControls(bot: bot, diameter: 40)
            } else if bot.isHandsFree {
                MuteButton(bot: bot, diameter: 40)
                HangUpButton(bot: bot, diameter: 40)
            } else if !bot.hasMicrophoneAccess && bot.phase == .ready {
                MicrophoneAccessButton().buttonStyle(RoundControl(diameter: 40))
            } else {
                Button(action: bot.primaryAction) {
                    switch bot.phase {
                    case .thinking, .speaking: Label("Stop", systemImage: "stop.fill")
                    case .listening: Label("Send Recording", systemImage: "arrow.up")
                    default: Label("Talk", systemImage: "mic")
                    }
                }
                .buttonStyle(RoundControl(diameter: 40, prominent: bot.phase == .listening))
                .disabled(!bot.isUsable)
                .help(bot.phase == .ready ? "Talk" : bot.phase == .listening ? "Send Recording" : "Stop")
                Button { bot.setHandsFree(true) } label: { Label("Start Hands-free", systemImage: "phone.fill") }
                    .buttonStyle(RoundControl(diameter: 40, color: Color(red: 0.13, green: 0.71, blue: 0.39)))
                    .disabled(!bot.isUsable || !bot.hasMicrophoneAccess).help("Start a hands-free call")
            }
        }
        .padding(.leading, 14).padding(.trailing, 11)
        .frame(width: Self.size.width, height: Self.size.height)
        .background(Color(red: 0.132, green: 0.132, blue: 0.143), in: Capsule())
        .overlay(Capsule().strokeBorder(.white.opacity(0.08), lineWidth: 0.8).allowsHitTesting(false))
        .clipShape(Capsule())
        .environment(\.colorScheme, .dark)
        .onChange(of: bot.isHandsFree) { _, active in if !active { ended() } }
    }

    private var activity: some View {
        VStack(spacing: 3) {
            if let contact = bot.contact {
                Text(contact.name).font(.system(size: 11, weight: .medium)).lineLimit(1).truncationMode(.middle)
            }
            SoundLevel(meter: bot.meter, color: bot.color)
                .frame(height: bot.contact == nil ? 24 : 14)
        }
        .contentShape(Rectangle())
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(bot.status)
        .help(bot.problem ?? bot.status)
        .contextMenu {
            if bot.phase == .thinking || bot.phase == .speaking { Button("Stop Reply", action: bot.stopTalking) }
            Button("Open Chat", action: chat)
            if !bot.isHandsFree && !bot.isDictating { Button("Hide Bar", action: hide) }
        }
    }
}

struct SoundLevel: View {
    @ObservedObject var meter: Meter
    let color: Color
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        GeometryReader { space in
            let width = space.size.width / CGFloat(meter.samples.count)
            HStack(spacing: 0) {
                ForEach(meter.samples.indices, id: \.self) { i in
                    let level = CGFloat(meter.samples[i])
                    let dot = min(3, width * 0.55)
                    Capsule()
                        .fill(level > 0.05 ? color.opacity(0.55 + level * 0.45) : Color.primary.opacity(0.23))
                        .frame(width: dot, height: max(dot, space.size.height * level))
                        .frame(width: width)
                }
            }
            .frame(height: space.size.height)
            .animation(reduceMotion ? nil : .easeOut(duration: 0.1), value: meter.level)
        }
        .accessibilityHidden(true)
    }
}

struct MuteButton: View {
    @ObservedObject var bot: Bot
    var diameter: CGFloat = 34

    var body: some View {
        Button(action: bot.toggleMute) {
            Label(bot.isMicrophoneMuted ? "Unmute Microphone" : "Mute Microphone",
                  systemImage: bot.isMicrophoneMuted ? "mic.slash.fill" : "mic.fill")
        }
        .buttonStyle(RoundControl(diameter: diameter, prominent: bot.isMicrophoneMuted))
        .help(bot.isMicrophoneMuted ? "Unmute Microphone" : "Mute Microphone")
        .accessibilityValue(bot.isMicrophoneMuted ? "Muted" : "On")
    }
}

struct HangUpButton: View {
    @ObservedObject var bot: Bot
    var diameter: CGFloat = 34

    var body: some View {
        Button(action: bot.hangUp) { Label("End Call", systemImage: "phone.down.fill") }
            .buttonStyle(RoundControl(diameter: diameter, color: Color(red: 0.91, green: 0.18, blue: 0.24)))
            .help("End Call")
    }
}

struct RoundControl: ButtonStyle {
    var diameter: CGFloat = 34
    var prominent = false
    var color: Color?
    @Environment(\.colorScheme) private var scheme
    @Environment(\.isEnabled) private var enabled
    @State private var hovering = false

    func makeBody(configuration: Configuration) -> some View {
        let dark = scheme == .dark
        let inverse = dark ? Color.black : Color.white
        let primary = dark ? Color.white : Color(white: 0.12)
        let background = color ?? (prominent ? primary : primary.opacity(hovering ? 0.13 : 0.06))
        configuration.label
            .labelStyle(.iconOnly)
            .font(.system(size: diameter * 0.44, weight: prominent ? .semibold : .medium))
            .foregroundStyle(color != nil ? .white : prominent ? inverse : primary.opacity(0.87))
            .frame(width: diameter, height: diameter)
            .background(background, in: Circle()).contentShape(Circle())
            .opacity(!enabled ? 0.4 : configuration.isPressed ? 0.6 : 1)
            .brightness(hovering && color != nil ? 0.06 : 0)
            .onHover { hovering = $0 }
    }
}
