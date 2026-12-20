import SwiftUI
import GucciBotCore

struct BotFace: View {
    enum Mood { case asleep, awake, listening, thinking, speaking }

    var mood: Mood
    var level: Double = 0
    var color = Self.shell
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    static let shell = Color(red: 0.02, green: 0.98, blue: 1)
    /// The first is the app's own color. The rest tell the user's other bots apart.
    static let colors = [shell] + [(1.0, 0.72, 0.32), (0.32, 0.98, 0.61), (0.76, 0.55, 1.0), (1.0, 0.45, 0.7), (0.36, 0.72, 1.0)]
        .map { Color(red: $0.0, green: $0.1, blue: $0.2) }

    var body: some View {
        Group {
            if reduceMotion {
                BotFace(mood: mood, color: color).face(at: 1)
            } else {
                switch mood {
                case .thinking, .speaking:
                    TimelineView(.animation(minimumInterval: 1 / 30)) {
                        face(at: $0.date.timeIntervalSinceReferenceDate)
                    }
                case .awake:
                    TimelineView(Blinks()) { face(at: $0.date.timeIntervalSinceReferenceDate) }
                case .listening, .asleep:
                    face(at: 1)
                }
            }
        }
        .aspectRatio(1, contentMode: .fit)
        .accessibilityHidden(true)
    }

    /// The same deterministic pose is used by the app icon renderer.
    func face(at time: Double) -> some View {
        let volume = mood == .listening ? min(1, max(0, level)) : 0
        let gaze = mood == .thinking ? tanh(2 * sin(time * 2.3)) : 0
        let nod = mood == .speaking ? sin(time * 5) : 0
        return ZStack {
            Canvas { context, size in
                Self.normalize(&context, size)
                Self.drawGlass(in: &context)
            }
            Canvas { context, size in
                Self.normalize(&context, size)
                context.translateBy(x: 48 * gaze, y: (mood == .thinking ? -57 : 0) + nod * 9)
                drawExpression(in: &context, time: time, volume: volume, small: size.width <= 32)
            }
        }
        .rotation3DEffect(.degrees(gaze * 9), axis: (0, 1, 0), perspective: 0.35)
        .scaleEffect(1 + volume * 0.055 + nod * 0.008)
        .animation(.easeOut(duration: 0.1), value: volume)
    }

    private static func normalize(_ context: inout GraphicsContext, _ size: CGSize) {
        let side = min(size.width, size.height)
        context.translateBy(x: (size.width - side) / 2, y: (size.height - side) / 2)
        context.scaleBy(x: side / 1000, y: side / 1000)
    }

    private static func drawGlass(in context: inout GraphicsContext) {
        let bounds = CGRect(x: 60, y: 155, width: 880, height: 690)
        func bezel(_ inset: Double) -> Path {
            Path(roundedRect: bounds.insetBy(dx: inset, dy: inset),
                 cornerRadius: 317 - inset, style: .continuous)
        }
        let violet = Color(red: 0.61, green: 0.13, blue: 1)
        let blue = Color(red: 0.02, green: 0.53, blue: 1)
        let ink = Color(red: 0.01, green: 0.012, blue: 0.045)
        func band(_ inset: Double, _ colors: [Color]) {
            context.fill(bezel(inset), with: .linearGradient(Gradient(colors: colors),
                startPoint: CGPoint(x: 75, y: 650), endPoint: CGPoint(x: 925, y: 350)))
        }
        band(0, [violet, .white, violet, .white, blue, .cyan])
        band(5, [violet, ink, .indigo, ink, blue])
        band(15, [.black, ink, .black])
        band(20, [violet, .white, blue])
        band(23, [ink, .black, ink])

        // Reflected light on the curved edges fades into the black display.
        context.clip(to: bezel(23))
        func light(_ x: Double, _ y: Double, _ radius: Double, _ color: Color) {
            context.fill(Path(bounds), with: .radialGradient(Gradient(colors: [color, color.opacity(0)]),
                center: CGPoint(x: x, y: y), startRadius: 0, endRadius: radius))
        }
        var rim = context
        rim.addFilter(.blur(radius: 29))
        rim.stroke(bezel(12), with: .linearGradient(Gradient(colors: [
            violet, ink, .indigo, ink, blue
        ]), startPoint: CGPoint(x: 90, y: 500), endPoint: CGPoint(x: 910, y: 500)), lineWidth: 49)
        light(750, 110, 306, .indigo.opacity(0.5))
        light(250, 122, 325, violet.opacity(0.5))
        var reflection = Path()
        reflection.move(to: CGPoint(x: 106, y: 383))
        reflection.addCurve(to: CGPoint(x: 905, y: 355),
                            control1: CGPoint(x: 245, y: 273), control2: CGPoint(x: 690, y: 235))
        reflection.addLine(to: CGPoint(x: 890, y: 140))
        reflection.addLine(to: CGPoint(x: 120, y: 140))
        reflection.closeSubpath()
        context.clip(to: reflection)
        light(280, 136, 310, .white)
        light(530, 22, 305, .white.opacity(0.67))
    }

    private func drawExpression(in context: inout GraphicsContext, time: Double, volume: Double, small: Bool) {
        let sleeping = mood == .asleep
        let closed = sleeping || (mood == .awake && time.truncatingRemainder(dividingBy: Blinks.every) < Blinks.length)
        let alert = mood == .listening
        let height = closed ? 32.0 : alert ? 282 + 42 * volume : 254
        let width = alert ? 166.0 : 148
        var features = Path()
        for x in [316.0, 684.0] {
            var eye = Path(roundedRect: CGRect(x: x - width / 2, y: 500 - height / 2,
                                               width: width, height: height), cornerRadius: min(height, width) / 2)
            if x < 500 && !closed && !alert {
                var lid = Path()
                lid.move(to: CGPoint(x: 195, y: 414))
                lid.addLine(to: CGPoint(x: 411, y: 465))
                eye = eye.intersection(Path { mask in
                    mask.move(to: CGPoint(x: 195, y: 414))
                    mask.addLine(to: CGPoint(x: 411, y: 465))
                    mask.addLine(to: CGPoint(x: 411, y: 660))
                    mask.addLine(to: CGPoint(x: 195, y: 660))
                    mask.closeSubpath()
                })
                eye = eye.union(lid.strokedPath(.init(lineWidth: small ? 52 : 35, lineCap: .round)))
            }
            features.addPath(eye)
        }

        var mouth = Path()
        if mood == .speaking {
            let opening = 33 + 85 * abs(sin(time * 10) * cos(time * 3.8))
            mouth.move(to: CGPoint(x: 428, y: 615))
            mouth.addQuadCurve(to: CGPoint(x: 572, y: 605), control: CGPoint(x: 500, y: 635))
            mouth.addQuadCurve(to: CGPoint(x: 428, y: 615), control: CGPoint(x: 505, y: 640 + opening * 1.6))
            mouth.closeSubpath()
        } else {
            mouth.move(to: CGPoint(x: 440, y: 632))
            mouth.addQuadCurve(to: CGPoint(x: 560, y: alert || sleeping ? 632 : 596),
                               control: CGPoint(x: 512, y: sleeping ? 635 : 665))
        }
        let outline = mouth.strokedPath(.init(lineWidth: small ? 53 : 32, lineCap: .round, lineJoin: .round))
        features.addPath(mood == .speaking ? mouth.union(outline) : outline)
        context.opacity = sleeping ? 0.5 : 1
        context.addFilter(.shadow(color: color.opacity(0.65), radius: 16, x: 0, y: 0))
        context.fill(features, with: .color(color))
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
    private(set) var samples = Array(repeating: Float(0), count: 18)
    @Published var level: Float = 0 {
        didSet {
            samples.removeFirst()
            samples.append(level)
        }
    }

    func reset() {
        samples = Array(repeating: 0, count: samples.count)
        level = 0
    }
}

/// A bot's chosen icon, or its own face without one.
struct Face: View {
    var mood: BotFace.Mood
    var icon: NSImage?
    var color: Color
    var level: Double = 0
    var isStill = false

    var body: some View {
        if let icon {
            IconFace(icon: icon, color: color, mood: mood, level: level)
        } else if isStill {
            BotFace(mood: mood, color: color).face(at: 1)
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

/// `GucciBot --make-icon folder.iconset` draws the app icon, so the icon and the bot always match.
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
