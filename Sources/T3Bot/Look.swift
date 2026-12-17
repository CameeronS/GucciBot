import SwiftUI
import T3BotCore

/// The name and icon the bot was given. Without them it's T3Bot, with its own animated face.
enum Look {
    static let originalName = "T3Bot"
    static let originalIcon = "original"

    static var name: String {
        get { UserDefaults.standard.string(forKey: "name") ?? originalName }
        set { UserDefaults.standard.set(newValue == originalName ? nil : newValue, forKey: "name") }
    }

    /// Brackets would end an order early, and a very long name wouldn't fit anywhere.
    static func tidy(_ name: String) -> String {
        let words = name.split { $0.isWhitespace || "()[]\"“”".contains($0) }.joined(separator: " ")
        let short = String(words.prefix(30)).trimmingCharacters(in: .whitespaces)
        return short.isEmpty ? originalName : short
    }

    static func savedIcon() -> NSImage? { NSImage(contentsOf: AppPaths.icon) }

    static func save(_ icon: NSBitmapImageRep?) throws {
        guard let icon else { try? FileManager.default.removeItem(at: AppPaths.icon); return }
        guard let png = icon.representation(using: .png, properties: [:]) else { throw unusable }
        try png.write(to: AppPaths.icon, options: .atomic)
    }

    /// Gets a picture from a web address, or from a file in the brain's folder, and makes an icon of it.
    static func icon(from place: String) async throws -> NSBitmapImageRep {
        let data: Data
        if place.contains("://") {
            guard let url = URL(string: place), url.scheme == "https" else { throw unusable }
            let (found, answer) = try await URLSession.shared.data(for: URLRequest(url: url, timeoutInterval: 15))
            guard (answer as? HTTPURLResponse)?.statusCode == 200 else { throw unusable }
            data = found
        } else {
            data = try Data(contentsOf: URL(fileURLWithPath: place, relativeTo: AppPaths.brain))
        }
        guard data.count < 20_000_000, let picture = NSImage(data: data), picture.isValid,
              picture.size.width > 0, picture.size.height > 0, let icon = draw(picture) else { throw unusable }
        return icon
    }

    private static let unusable = T3Error("I couldn't use that picture as an icon.")

    /// A picture that reaches all four edges becomes the whole icon. Anything else, such as an animal
    /// on a clear background, goes on a light tile so it shows up on any background.
    private static func draw(_ picture: NSImage) -> NSBitmapImageRep? {
        guard let probe = canvas(32, { picture.draw(in: $0) }) else { return nil }
        let edges = [(1, 16), (30, 16), (16, 1), (16, 30)]
        let isFull = edges.allSatisfy { (probe.colorAt(x: $0.0, y: $0.1)?.alphaComponent ?? 0) > 0.9 }
        return canvas(1024) { space in
            // The same proportions as the face, and as other icons in the Dock.
            let tile = space.insetBy(dx: space.width * 0.08, dy: space.height * 0.08)
            NSBezierPath(roundedRect: tile, xRadius: tile.width * 0.26, yRadius: tile.width * 0.26).addClip()
            if !isFull { NSGradient(starting: .white, ending: NSColor(white: 0.88, alpha: 1))?.draw(in: tile, angle: -90) }
            let room = isFull ? tile : tile.insetBy(dx: tile.width * 0.15, dy: tile.height * 0.15)
            let fits = [room.width / picture.size.width, room.height / picture.size.height]
            let scale = isFull ? fits.max()! : fits.min()!
            let size = CGSize(width: picture.size.width * scale, height: picture.size.height * scale)
            picture.draw(in: .init(x: room.midX - size.width / 2, y: room.midY - size.height / 2, width: size.width, height: size.height))
        }
    }

    private static func canvas(_ side: Int, _ draw: (CGRect) -> Void) -> NSBitmapImageRep? {
        guard let image = NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: side, pixelsHigh: side, bitsPerSample: 8, samplesPerPixel: 4,
            hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0),
            let context = NSGraphicsContext(bitmapImageRep: image) else { return nil }
        NSGraphicsContext.saveGraphicsState()
        defer { NSGraphicsContext.restoreGraphicsState() }
        NSGraphicsContext.current = context
        context.imageInterpolation = .high
        draw(CGRect(x: 0, y: 0, width: side, height: side))
        return image
    }
}

/// A chosen icon. A picture can't blink or talk, so it moves as a whole to show what the bot is doing.
struct IconFace: View {
    let icon: NSImage
    var mood: BotFace.Mood
    var level: Double
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Group {
            if (mood == .thinking || mood == .speaking) && !reduceMotion {
                TimelineView(.animation(minimumInterval: 1 / 30)) { picture(at: $0.date.timeIntervalSinceReferenceDate) }
            } else {
                picture(at: nil)
            }
        }
        .aspectRatio(1, contentMode: .fit)
        .accessibilityHidden(true)
    }

    private func picture(at time: Double?) -> some View {
        GeometryReader { space in
            let size = min(space.size.width, space.size.height)
            ZStack {
                RoundedRectangle(cornerRadius: size * 0.3, style: .continuous)
                    .fill(BotFace.shell.opacity(mood == .listening ? 0.4 : 0))
                    .scaleEffect(0.92 + level * 0.16)
                    .animation(.easeOut(duration: 0.12), value: level)
                Image(nsImage: icon).resizable().interpolation(.high)
                    .rotationEffect(.degrees(mood == .thinking ? sin((time ?? 0) * 2.2) * 6 : 0))
                    .scaleEffect(mood == .speaking ? 1 + abs(sin((time ?? 0) * 7)) * 0.05 : 1)
                    .saturation(mood == .asleep ? 0.2 : 1)
            }
            .frame(width: space.size.width, height: space.size.height)
        }
    }
}
