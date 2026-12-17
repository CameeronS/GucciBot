import AppKit
import SwiftUI
import Testing
import T3BotCore
@testable import T3Bot

/// Exercise the real controls without changing the general clipboard, user defaults or audio devices.
@Suite(.serialized) @MainActor
struct ChatUITests {
    private func imageData(_ type: NSBitmapImageRep.FileType = .png) throws -> Data {
        let rep = try #require(NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 8, pixelsHigh: 4, bitsPerSample: 8,
            samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0))
        return try #require(rep.representation(using: type, properties: [:]))
    }

    private func waitForImport(_ draft: ChatDraft) async throws {
        for _ in 0..<200 where draft.isImporting { try await Task.sleep(for: .milliseconds(10)) }
        try #require(!draft.isImporting)
    }

    @Test func pasteAnImageAndKeepTheCaption() async throws {
        let board = NSPasteboard.withUniqueName()
        defer { board.releaseGlobally() }
        let draft = ChatDraft()
        draft.text = "   \n"
        #expect(!draft.canSend)
        board.setString("normal paste", forType: .string)
        #expect(!draft.pasteImages(from: board))
        board.clearContents()
        board.setData(try imageData(.tiff), forType: .tiff)
        #expect(draft.pasteImages(from: board))
        #expect(!draft.canSend)
        try await waitForImport(draft)
        #expect(draft.problem == nil)
        #expect(draft.canSend)
        #expect(draft.images.first?.mimeType == "image/png")
        draft.text = "Look at this"
        draft.isSending = true
        #expect(!draft.canSend && !draft.canAttach)
        draft.isSending = false
        #expect(draft.text == "Look at this" && draft.images.count == 1)
        draft.clear()
        #expect(draft.isEmpty)
    }

    @Test func attachmentIsASnapshotAndBadFilesDoNotClearIt() async throws {
        let draft = ChatDraft()
        let url = FileManager.default.temporaryDirectory.appending(path: "\(UUID()) screenshot.png")
        defer { try? FileManager.default.removeItem(at: url) }
        let original = try imageData()
        try original.write(to: url)
        draft.attach([url])
        try await waitForImport(draft)
        #expect(draft.problem == nil)
        try Data("invalid".utf8).write(to: url)
        draft.attach([url])
        try await waitForImport(draft)
        #expect(draft.images.map(\.data) == [original])
        #expect(draft.images.first?.name == url.lastPathComponent)
        #expect(draft.problem != nil)
        draft.attach(Array(repeating: url, count: ChatImage.maxCount))
        #expect(!draft.isImporting)
        #expect(draft.images.count == 1)
    }

    @Test func editorSendsOnceAndPreservesNewlines() throws {
        _ = NSApplication.shared
        let draft = ChatDraft()
        var sent: [String] = []
        let editor = MessageField.Editor()
        editor.draft = draft
        editor.submit = { sent.append(draft.text) }
        editor.insertText("First line", replacementRange: NSRange(location: 0, length: 0))
        editor.insertLineBreak(nil)
        editor.insertText("Next", replacementRange: editor.selectedRange())
        editor.insertNewline(nil)
        #expect(sent == ["First line\nNext"])
    }

    @Test func editorAcceptsTextScreenshotsAndFinderFiles() async throws {
        _ = NSApplication.shared
        let board = NSPasteboard.withUniqueName()
        defer { board.releaseGlobally() }
        let draft = ChatDraft(), editor = MessageField.Editor()
        editor.isRichText = false
        editor.draft = draft
        board.setString("Caption", forType: .string)
        #expect(editor.readSelection(from: board))
        #expect(draft.text == "Caption")
        board.clearContents()
        let data = try imageData()
        board.setData(data, forType: .png)
        #expect(editor.readSelection(from: board))
        try await waitForImport(draft)
        #expect(draft.images.map(\.data) == [data])
        board.clearContents()
        let url = FileManager.default.temporaryDirectory.appending(path: "\(UUID()).png")
        defer { try? FileManager.default.removeItem(at: url) }
        try data.write(to: url)
        board.setString(url.absoluteString, forType: .fileURL)
        #expect(editor.acceptableDragTypes.contains(.fileURL))
        #expect(editor.readSelection(from: board))
        try await waitForImport(draft)
        #expect(draft.images.map(\.data) == [data, data])
        #expect(draft.text == "Caption")
    }

    #if DEBUG
    @Test func onlyMinimizingTheChatShowsTheCallBar() throws {
        _ = NSApplication.shared
        let bot = Bot(demo: .ready)
        let main = NSWindow(contentRect: .zero, styleMask: [.titled, .miniaturizable], backing: .buffered, defer: false)
        main.isReleasedWhenClosed = false
        let panel = CallPanel()
        panel.attach(to: main, bot: bot, openChat: {}, settings: {})
        let bar = try #require(panel.window)
        bar.alphaValue = 0
        bar.ignoresMouseEvents = true
        defer { bar.close(); main.close() }
        let center = NotificationCenter.default
        center.post(name: NSWindow.didMiniaturizeNotification, object: bar)
        #expect(!bar.isVisible)
        center.post(name: NSWindow.didMiniaturizeNotification, object: main)
        #expect(bar.isVisible && bar.level == .floating && !bar.hidesOnDeactivate)
        #expect(!bot.isHandsFree && bot.phase == .ready)
        center.post(name: NSWindow.didDeminiaturizeNotification, object: main)
        #expect(!bar.isVisible)
        bot.show(.listening, [], true, muted: true)
        center.post(name: NSWindow.didMiniaturizeNotification, object: main)
        #expect(bar.isVisible && bot.isHandsFree && bot.isMicrophoneMuted)
        center.post(name: NSWindow.didBecomeKeyNotification, object: main)
        #expect(!bar.isVisible && bot.isHandsFree && bot.isMicrophoneMuted)
    }

    @Test func draftWaitsThroughBotUpdatesAndManualRecording() {
        let bot = Bot(demo: .ready)
        bot.draft.text = "New question"
        #expect(bot.canSubmit)
        for phase in [Bot.Phase.thinking, .speaking, .listening, .loading("Starting…"), .broken("Oops")] {
            bot.show(phase, [], false)
            #expect(!bot.canSubmit)
            #expect(bot.draft.text == "New question")
        }
        bot.show(.listening, [], true, muted: true)
        #expect(bot.canSubmit)
        #expect(bot.status == "Microphone muted")
        bot.show(.ready, [], false, microphone: false)
        #expect(bot.canSubmit && !bot.isHandsFree)
        #expect(bot.status == "Ready to chat")
    }
    #endif
}
