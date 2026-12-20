import CryptoKit
import SwiftUI
import GucciBotCore

/// How the bots look and what they're called. The first one starts out as GucciBot, with its own animated face.
enum Look {
    static let originalName = "GucciBot"
    static let originalIcon = "original"

    /// The saved bots. Before there could be several, the only one was saved under separate keys.
    @MainActor static func savedRoster() -> Roster {
        let saved = UserDefaults.standard
        if let roster = saved.data(forKey: "bots").flatMap({ try? JSONDecoder().decode(Roster.self, from: $0) }) { return roster }
        var first = Profile(
            id: firstId, name: saved.string(forKey: "name") ?? originalName, voice: saved.string(forKey: "voice") ?? Mouth.defaultVoice)
        first.model = saved.string(forKey: "model")
        first.thread = saved.string(forKey: "thread")
        return Roster(first)
    }

    static func save(_ roster: Roster) {
        if let data = try? JSONEncoder().encode(roster) { UserDefaults.standard.set(data, forKey: "bots") }
    }

    private static let firstId = "first"

    /// Where a bot thinks and keeps its files. The first one keeps the folder it had when it was the only one.
    static func folder(of bot: String) -> URL {
        bot == firstId ? AppPaths.brain : AppPaths.bots.appending(path: bot, directoryHint: .isDirectory)
    }

    /// A small picture of the bot for T3 Code, saved in its folder. The file name depends on the picture,
    /// because T3 Code holds on to one it has seen.
    @MainActor static func saveFace(_ bot: Profile, _ icon: NSImage?) throws -> String {
        let side = 128.0
        let face = Face(mood: .awake, icon: icon, color: bot.faceColor, isStill: true).frame(width: side, height: side)
        guard let image = ImageRenderer(content: face).cgImage,
              let png = NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:]) else { throw unusable }
        let folder = folder(of: bot.id)
        let name = "face-\(SHA256.hash(data: png).prefix(4).map { String(format: "%02x", $0) }.joined()).png"
        let files = FileManager.default
        try files.createDirectory(at: folder, withIntermediateDirectories: true)
        for old in try files.contentsOfDirectory(atPath: folder.path) where old.hasPrefix("face-") && old.hasSuffix(".png") && old != name {
            try? files.removeItem(at: folder.appending(path: old))
        }
        try png.write(to: folder.appending(path: name), options: .atomic)
        return name
    }

    /// Brackets would end an order early, and a very long name wouldn't fit anywhere. Empty when nothing is left.
    static func tidy(_ name: String) -> String {
        let words = name.split { $0.isWhitespace || "()[]:\"“”".contains($0) }.joined(separator: " ")
        return String(words.prefix(30)).trimmingCharacters(in: .whitespaces)
    }

    private static func place(_ bot: String) -> URL {
        AppPaths.support.appending(path: bot == firstId ? "icon.png" : "icon-\(bot).png")
    }

    static func savedIcon(of bot: String) -> NSImage? { NSImage(contentsOf: place(bot)) }

    static func save(_ icon: NSBitmapImageRep?, for bot: String) throws {
        guard let icon else { try? FileManager.default.removeItem(at: place(bot)); return }
        guard let png = icon.representation(using: .png, properties: [:]) else { throw unusable }
        try png.write(to: place(bot), options: .atomic)
    }

    /// Gets a picture from a web address, or from a file in the bot's folder, and makes an icon of it.
    static func icon(from place: String, in folder: URL = AppPaths.brain) async throws -> NSBitmapImageRep {
        let data: Data
        if place.contains("://") {
            guard let url = URL(string: place), url.scheme == "https" else { throw unusable }
            let (found, answer) = try await URLSession.shared.data(for: URLRequest(url: url, timeoutInterval: 15))
            guard (answer as? HTTPURLResponse)?.statusCode == 200 else { throw unusable }
            data = found
        } else {
            // A bot from before they each had a folder may still be working in the first one's.
            let files = [folder, AppPaths.brain].map { URL(fileURLWithPath: place, relativeTo: $0) }
            data = try Data(contentsOf: files.first { FileManager.default.fileExists(atPath: $0.path) } ?? files[0])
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
    var color = BotFace.shell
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
                    .fill(color.opacity(mood == .listening ? 0.4 : 0))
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
