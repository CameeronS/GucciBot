import SwiftUI
import GucciBotCore
import UniformTypeIdentifiers

/// A bot's draft survives minimizing, opening settings, switching bots and failed uploads.
@MainActor final class ChatDraft: ObservableObject {
    @Published var text = "" { didSet { if oldValue.isEmpty, !text.isEmpty { onStart?() } } }
    /// Runs when the user starts a message, whether they type, paste or dictate it.
    var onStart: (() -> Void)?
    /// Keep the microphone's provisional words separate until the user accepts them.
    @Published var dictation: String?
    @Published var images: [ChatImage] = []
    @Published var problem: String?
    @Published var isSending = false
    @Published private(set) var isImporting = false
    /// Remember a draft's thread while a different bot is on screen.
    var destination: Overview.Contact?

    var isEmpty: Bool { images.isEmpty && text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
    var canSend: Bool { !isEmpty && !isSending && !isImporting && dictation == nil }
    var canAttach: Bool { !isImporting && !isSending && images.count < ChatImage.maxCount }

    var displayText: String {
        guard let words = dictation, !words.isEmpty else { return text }
        let space = text.last.map { !$0.isWhitespace } == true ? " " : ""
        return text + space + words
    }

    func clear() {
        dictation = nil
        (text, images, problem, isSending, destination) = ("", [], nil, false, nil)
    }

    func attach(_ files: [URL]) {
        attach(files.map { NSItemProvider(object: $0 as NSURL) })
    }

    static let imageTypes = [UTType.png, .jpeg, .gif, .webP, .heic, .tiff]
        .map { NSPasteboard.PasteboardType($0.identifier) }
    static let attachmentTypes = [NSPasteboard.PasteboardType.fileURL] + imageTypes

    /// Keep plain text on the native paste path, including pastes with formatting.
    func pasteImages(from board: NSPasteboard) -> Bool {
        if board.types?.contains(.fileURL) == true,
           let files = board.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL],
           !files.isEmpty {
            attach(files)
            return true
        }
        for type in Self.imageTypes {
            if let data = board.data(forType: type) {
                attach([NSItemProvider(item: data as NSData, typeIdentifier: type.rawValue)])
                return true
            }
        }
        return false
    }

    func attach(_ items: [NSItemProvider]) {
        guard !isSending, !isImporting, !items.isEmpty else { return }
        guard items.count + images.count <= ChatImage.maxCount else {
            problem = "Attach up to \(ChatImage.maxCount) images per message."
            return
        }
        isImporting = true
        problem = nil
        Task {
            defer { isImporting = false }
            for item in items {
                do { images.append(try await Self.read(item)) }
                catch { problem = error.localizedDescription }
            }
        }
    }

    /// File dialogs, Finder drops, dragged pictures and clipboard screenshots all go through here.
    nonisolated private static func read(_ item: NSItemProvider) async throws -> ChatImage {
        let isFile = item.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier)
        let type = isFile ? UTType.fileURL : .image
        let data: Data = try await withCheckedThrowingContinuation { continuation in
            item.loadDataRepresentation(forTypeIdentifier: type.identifier) { data, error in
                if let data { continuation.resume(returning: data) }
                else { continuation.resume(throwing: error ?? T3Error("I couldn’t read that image.")) }
            }
        }
        if isFile {
            guard let url = URL(dataRepresentation: data, relativeTo: nil), url.isFileURL else {
                throw T3Error("Choose an image file.")
            }
            let reading = url.startAccessingSecurityScopedResource()
            defer { if reading { url.stopAccessingSecurityScopedResource() } }
            guard try url.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile == true else {
                throw T3Error("Choose an image file.")
            }
            return try ChatImage(data: Data(contentsOf: url), name: url.lastPathComponent)
        }
        return try ChatImage(data: data, name: item.suggestedName ?? "Image")
    }
}
