import SwiftUI
import T3BotCore

/// T3Bot's face. It shows what the bot is doing at a glance: it blinks while it waits, widens its
/// eyes when you talk, looks around while it thinks and moves its mouth when it speaks.
struct BotFace: View {
    enum Mood { case asleep, awake, listening, thinking, speaking }

    var mood: Mood
    var level: Double = 0
    var color = Self.shell
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    static let shell = Color(red: 1.0, green: 0.42, blue: 0.24)
    /// The first is the app's own color. The rest tell the user's other bots apart.
    static let colors = [shell] + [(0.25, 0.55, 1.0), (0.2, 0.72, 0.45), (0.62, 0.42, 0.98), (0.96, 0.36, 0.62), (0.1, 0.68, 0.74)]
        .map { Color(red: $0.0, green: $0.1, blue: $0.2) }
    private static let visor = Color(red: 0.10, green: 0.09, blue: 0.12)
    private static let glow = Color(red: 1.0, green: 0.95, blue: 0.86)

    var body: some View {
        Group {
            // Only redraw when something moves: this is on screen all day.
            switch mood {
            case .thinking where !reduceMotion, .speaking where !reduceMotion:
                TimelineView(.animation(minimumInterval: 1 / 30)) { face(at: $0.date.timeIntervalSinceReferenceDate) }
            case .awake where !reduceMotion:
                TimelineView(Blinks()) { face(at: $0.date.timeIntervalSinceReferenceDate) }
            default:
                face(at: 1)
            }
        }
        .aspectRatio(1, contentMode: .fit)
        .accessibilityHidden(true)
    }

    func face(at time: Double) -> some View {
        GeometryReader { space in
            let size = min(space.size.width, space.size.height)
            ZStack {
                RoundedRectangle(cornerRadius: size * 0.3, style: .continuous)
                    .fill(color.opacity(0.22))
                    .scaleEffect(mood == .listening ? 0.92 + level * 0.16 : 0.86)
                    .animation(.easeOut(duration: 0.12), value: level)
                RoundedRectangle(cornerRadius: size * 0.26, style: .continuous)
                    .fill(color.gradient)
                    .frame(width: size * 0.84, height: size * 0.84)
                RoundedRectangle(cornerRadius: size * 0.18, style: .continuous)
                    .fill(Self.visor)
                    .frame(width: size * 0.66, height: size * 0.5)
                VStack(spacing: size * 0.06) {
                    HStack(spacing: size * 0.16) {
                        eye(size, time)
                        eye(size, time)
                    }
                    .frame(height: size * 0.16)
                    mouth(size, time)
                }
                .offset(x: mood == .thinking ? sin(time * 2.2) * size * 0.05 : 0)
            }
            .frame(width: space.size.width, height: space.size.height)
        }
    }

    private func eye(_ size: Double, _ time: Double) -> some View {
        let isBlinking = mood == .asleep || (mood != .listening && time.truncatingRemainder(dividingBy: Blinks.every) < Blinks.length)
        let height = isBlinking ? 0.025 : mood == .listening ? 0.16 : 0.13
        return Capsule().fill(Self.glow).frame(width: size * (mood == .asleep ? 0.12 : 0.095), height: size * height)
    }

    private func mouth(_ size: Double, _ time: Double) -> some View {
        HStack(spacing: size * 0.018) {
            ForEach(0..<5, id: \.self) { bar in
                let wave = abs(sin(time * 9 + Double(bar) * 1.3)) * abs(sin(time * 3.1 + Double(bar)))
                Capsule().fill(Self.glow.opacity(mood == .asleep ? 0.35 : 0.85))
                    .frame(width: size * 0.03, height: size * (mood == .speaking ? 0.03 + wave * 0.09 : 0.03))
            }
        }
        .frame(height: size * 0.12)
    }
}

/// The two moments of each blink: eyes shut, eyes open.
private struct Blinks: TimelineSchedule {
    static let every = 4.2
    static let length = 0.13

    func entries(from start: Date, mode: TimelineScheduleMode) -> AnyIterator<Date> {
        var blink = (start.timeIntervalSinceReferenceDate / Self.every).rounded(.down) * Self.every
        var isShut = false
        return AnyIterator {
            defer { if isShut { blink += Self.every }; isShut.toggle() }
            // A hair late, so rounding never lands on the wrong side.
            return Date(timeIntervalSinceReferenceDate: blink + (isShut ? Self.length : 0) + 0.005)
        }
    }
}

/// How loud the microphone is. Kept apart from `Bot` so only the face redraws as it changes.
@MainActor final class Meter: ObservableObject {
    @Published var level: Float = 0
}

/// A bot's chosen icon, or its own face without one.
struct Face: View {
    var mood: BotFace.Mood
    var icon: NSImage?
    var color: Color
    var level: Double = 0

    var body: some View {
        if let icon {
            IconFace(icon: icon, color: color, mood: mood, level: level)
        } else {
            BotFace(mood: mood, level: level, color: color)
        }
    }
}

/// The face of the bot the user is talking to, moving along with the microphone.
struct LiveFace: View {
    @ObservedObject var bot: Bot
    @ObservedObject var meter: Meter

    init(bot: Bot) { (self.bot, meter) = (bot, bot.meter) }

    var body: some View {
        Face(mood: bot.mood, icon: bot.icon, color: bot.color, level: Double(meter.level))
    }
}

extension Profile {
    var faceColor: Color { BotFace.colors[color % BotFace.colors.count] }
}

/// `T3Bot --make-icon folder.iconset` draws the app icon, so the icon and the bot always match.
enum IconMaker {
    @MainActor static func run(folder: String) throws {
        try FileManager.default.createDirectory(atPath: folder, withIntermediateDirectories: true)
        for points in [16, 32, 128, 256, 512] {
            for scale in [1, 2] {
                let side = Double(points * scale)
                let renderer = ImageRenderer(content: BotFace(mood: .awake).face(at: 1).frame(width: side, height: side))
                guard let image = renderer.cgImage,
                      let png = NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])
                else { throw CocoaError(.fileWriteUnknown) }
                let name = "icon_\(points)x\(points)\(scale == 2 ? "@2x" : "").png"
                try png.write(to: URL(fileURLWithPath: folder).appending(path: name))
            }
        }
    }
}
