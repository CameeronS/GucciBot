import Foundation
import ImageIO
import UniformTypeIdentifiers

/// A snapshot of an image at the time it was attached. No paths or pasteboard contents
/// need to be read again when the user presses Send.
public struct ChatImage: Identifiable, Equatable, Sendable {
    public static let maxCount = 8
    private static let maxBytes = 10 * 1024 * 1024
    public let id = UUID()
    public let name: String
    public let mimeType: String
    public let data: Data

    public init(data: Data, name: String) throws {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              let identifier = CGImageSourceGetType(source),
              let type = UTType(identifier as String), type.conforms(to: .image),
              CGImageSourceGetStatus(source) == .statusComplete,
              CGImageSourceGetCount(source) > 0 else {
            throw T3Error("I couldn’t open \(name) as an image.")
        }
        let stem = ((name as NSString).lastPathComponent as NSString).deletingPathExtension
        let base = String((stem.isEmpty ? "Image" : stem).prefix(120))
        // Keep supported images intact. Clipboard TIFFs, HEIC photos and large screenshots
        // need a format and size the T3 Code attachment API accepts.
        if [.png, .jpeg, .gif, .webP].contains(type), data.count <= Self.maxBytes,
           let mime = type.preferredMIMEType, let suffix = type.preferredFilenameExtension {
            (self.data, self.name, mimeType) = (data, "\(base).\(suffix)", mime)
        } else {
            guard let picture = Self.thumbnail(source, size: 3200) else {
                throw T3Error("I couldn’t read \(name).")
            }
            if let png = Self.encode(picture, as: .png), png.count <= Self.maxBytes {
                (self.data, self.name, mimeType) = (png, "\(base).png", "image/png")
            } else if let jpeg = Self.encode(picture, as: .jpeg), jpeg.count <= Self.maxBytes {
                (self.data, self.name, mimeType) = (jpeg, "\(base).jpg", "image/jpeg")
            } else {
                throw T3Error("Try a smaller image. T3 Code accepts up to 10 MB per image.")
            }
        }
    }

    public func thumbnail(size: Int) -> CGImage? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
        return Self.thumbnail(source, size: size)
    }

    private static func thumbnail(_ source: CGImageSource, size: Int) -> CGImage? {
        CGImageSourceCreateThumbnailAtIndex(source, 0, [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: size,
        ] as CFDictionary)
    }

    private static func encode(_ image: CGImage, as type: UTType) -> Data? {
        let data = NSMutableData()
        guard let writer = CGImageDestinationCreateWithData(data, type.identifier as CFString, 1, nil) else { return nil }
        CGImageDestinationAddImage(writer, image, nil)
        return CGImageDestinationFinalize(writer) ? data as Data : nil
    }
}
