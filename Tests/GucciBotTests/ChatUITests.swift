import AppKit
import SwiftUI
import Testing
import GucciBotCore
@testable import GucciBot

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
    /// Two different buffers let us tell the interim transcript from the final one.
    private struct Dictation: DictationInput {
        func nextPreview() -> [Float]? { [1] }
        var result: [Float]? = [2]
        var transcript: @Sendable ([Float]) async throws -> String = { $0 == [1] ? "check" : "check the layout." }
        func start(onLevel: @escaping @Sendable (Float) -> Void) throws { onLevel(0.75) }
        func stop() -> [Float]? { result }
        func words(in audio: [Float]) async throws -> String { try await transcript(audio) }
    }

    private func waitUntil(_ condition: () -> Bool) async throws {
        for _ in 0..<150 {
            if condition() { return }
            try await Task.sleep(for: .milliseconds(20))
        }
        try #require(condition())
    }

    @Test func dictationPreviewsInTheEditorAndWaitsForSend() async throws {
        let bot = Bot(demo: .ready)
        bot.talk(to: bot.contacts.first)
        let draft = bot.draft
        let image = try ChatImage(data: imageData(), name: "Layout.png")
        draft.images = [image]
        draft.text = "Please"
        let win = chatWindow(bot)
        defer { win.close() }
        let view = try #require(win.contentView)
        view.layoutSubtreeIfNeeded()
        let editor = try #require(find(MessageField.Editor.self, in: view))
        bot.beginDictation(Dictation())
        defer { bot.cancelDictation() }
        bot.stopListening() // A hotkey release must never submit a dictation.
        #expect(bot.phase == .dictating && !bot.isHandsFree)
        #expect(!bot.canSubmit && !draft.canSend)
        try await waitUntil { editor.string == "Please check" }
        #expect(bot.meter.level == 0.75 && !editor.isEditable && draft.text == "Please")
        bot.finishDictation()
        #expect(bot.phase == .transcribing && !bot.canSubmit && bot.meter.level == 0)
        try await waitUntil { editor.string == "Please check the layout." && editor.isEditable }
        #expect(bot.phase == .ready && bot.lines.isEmpty && !bot.isHandsFree)
        #expect(draft.text == editor.string && draft.canSend)
        #expect(bot.contact?.thread == bot.contacts.first?.thread)
        #expect(draft.images.map(\.id) == [image.id])
        #expect(editor.selectedRange().location == editor.string.utf16.count)
        editor.undoManager?.undo()
        try await Task.sleep(for: .milliseconds(50))
        #expect(editor.string == "Please")
        #expect(draft.text == "Please")
        editor.undoManager?.redo()
        try await Task.sleep(for: .milliseconds(50))
        #expect(editor.string == "Please check the layout.")
        #expect(draft.text == "Please check the layout.")
    }

    @Test func cancellingDictationDiscardsLateWordsAndKeepsTheDraft() async throws {
        let bot = Bot(demo: .ready)
        let draft = bot.draft
        draft.text = "Caption\n"
        // Hold the final pass until a second recording has started. A running recognizer
        // can still return a result after the user has cancelled it.
        let (calls, started) = AsyncStream<CheckedContinuation<String, Never>>.makeStream()
        defer { started.finish() }
        bot.beginDictation(Dictation(transcript: { _ in
            await withCheckedContinuation { started.yield($0) }
        }))
        bot.finishDictation()
        var iterator = calls.makeAsyncIterator()
        let result = await iterator.next()
        bot.cancelDictation()
        #expect(bot.phase == .ready && draft.dictation == nil && draft.text == "Caption\n")
        bot.beginDictation(Dictation())
        result?.resume(returning: "stale words")
        bot.finishDictation()
        try await waitUntil { bot.phase == .ready }
        #expect(draft.text == "Caption\ncheck the layout." && bot.lines.isEmpty)
        bot.beginDictation(Dictation())
        bot.cancelDictation()
        #expect(bot.canDictate && draft.canSend && bot.meter.level == 0)
        #expect(draft.text == "Caption\ncheck the layout.")
    }

    @Test func silentOrFailedDictationLeavesTheCaptionAlone() async throws {
        let bot = Bot(demo: .ready)
        let draft = bot.draft
        draft.text = "Keep this"
        for input in [Dictation(result: nil), Dictation(transcript: { _ in "" }),
                      Dictation(transcript: { _ in throw T3Error("Recognition failed") })] {
            bot.beginDictation(input)
            bot.finishDictation()
            try await waitUntil { bot.phase == .ready }
            #expect(draft.problem != nil && draft.dictation == nil && draft.text == "Keep this")
            #expect(bot.canDictate && draft.canSend && bot.lines.isEmpty)
        }
    }

    @Test func finishKeepsThePreviewIfTheLastPassFails() async throws {
        let bot = Bot(demo: .ready)
        bot.beginDictation(Dictation(transcript: { buffer in
            if buffer == [1] { return "Check the layout" }
            throw T3Error("Recognition failed")
        }))
        defer { bot.cancelDictation() }
        try await waitUntil { bot.draft.displayText == "Check the layout" }
        bot.finishDictation()
        try await waitUntil { bot.phase == .ready }
        #expect(bot.draft.text == "Check the layout" && bot.draft.problem != nil)
        #expect(bot.draft.canSend && bot.lines.isEmpty)
    }

    @Test func dictationDoesNotCompeteForTheMicrophone() {
        for bot in [Bot(demo: .listening, handsFree: true), Bot(demo: .listening, handsFree: true, muted: true),
                    Bot(demo: .listening), Bot(demo: .speaking), Bot(demo: .thinking)] {
            let phase = bot.phase
            bot.beginDictation(Dictation())
            #expect(!bot.canDictate && bot.phase == phase && bot.draft.dictation == nil)
        }
        let bot = Bot(demo: .ready)
        bot.show(.ready, [], false, microphone: false)
        bot.beginDictation(Dictation())
        #expect(!bot.canDictate && bot.canSubmit && bot.phase == .ready)
    }

    private func find<T: NSView>(_ type: T.Type, in view: NSView) -> T? {
        if let match = view as? T { return match }
        for child in view.subviews {
            if let match = find(type, in: child) { return match }
        }
        return nil
    }

    private func chatWindow(_ bot: Bot, panel: CallPanel? = nil) -> NSWindow {
        _ = NSApplication.shared
        let win = NSWindow(contentRect: .init(x: -4000, y: -4000, width: 640, height: 600),
                           styleMask: [.titled, .miniaturizable, .resizable, .fullSizeContentView],
                           backing: .buffered, defer: false)
        win.isReleasedWhenClosed = false
        win.alphaValue = 0
        win.ignoresMouseEvents = true
        win.titleVisibility = .hidden
        win.toolbarStyle = .unified
        let host = NSHostingController(rootView: MainWindow(bot: bot, panel: panel))
        host.sceneBridgingOptions = .all
        win.contentViewController = host
        win.orderFrontRegardless()
        return win
    }

    private func waitForSidebar(in split: NSSplitView, visible: Bool) async throws {
        let sidebar = try #require(split.arrangedSubviews.first)
        for _ in 0..<80 {
            split.layoutSubtreeIfNeeded()
            if split.isSubviewCollapsed(sidebar) != visible { return }
            try await Task.sleep(for: .milliseconds(20))
        }
        Issue.record("Expected sidebar visibility \(visible)")
    }

    @Test(arguments: [true, false])
    func voiceControlsFitBesideTheBotName(sidebar: Bool) async throws {
        let bot = Bot(demo: .ready, lines: [.init(isUser: true, text: "Hello")])
        bot.show("Another bot with a much longer name", nil, others: sidebar ? ["Chef"] : [])
        let win = chatWindow(bot)
        defer { win.close() }
        let view = try #require(win.contentView)
        view.layoutSubtreeIfNeeded()
        let split = try #require(find(NSSplitView.self, in: view))
        try await waitForSidebar(in: split, visible: sidebar)
        let toolbar = try #require(win.toolbar)
        try await waitUntil { toolbar.visibleItems?.contains(where: { $0.view != nil }) == true }
        let buttonCount = try #require(toolbar.visibleItems).compactMap(\.view).count
        win.setContentSize(.init(width: sidebar ? 556 : 400, height: 420))
        for (phase, muted) in [(Bot.Phase.ready, false), (.listening, false), (.listening, true),
                               (.dictating, false), (.ready, false)] {
            bot.show(phase, bot.lines, phase == .listening, muted: muted)
            try await Task.sleep(for: .milliseconds(120))
            view.layoutSubtreeIfNeeded()
            let visible = try #require(toolbar.visibleItems).compactMap(\.view)
            #expect(visible.count >= buttonCount, "Toolbar items overflowed in \(phase)")
            let frames = visible.map { $0.convert($0.bounds, to: nil) }.filter { !$0.isEmpty }.sorted { $0.minX < $1.minX }
            for (a, b) in zip(frames, frames.dropFirst()) {
                #expect(!a.intersects(b), "Toolbar items overlapped in \(phase)")
            }
        }
    }

    @Test func minimizingKeepsDictationAvailableAndClosingStopsTheMic() async throws {
        let bot = Bot(demo: .ready), panel = CallPanel()
        let win = chatWindow(bot, panel: panel)
        defer { panel.window?.close(); win.close() }
        win.contentView?.layoutSubtreeIfNeeded()
        let bar = try #require(panel.window)
        bar.alphaValue = 0
        bar.ignoresMouseEvents = true
        bot.beginDictation(Dictation())
        defer { bot.cancelDictation() }
        NotificationCenter.default.post(name: NSWindow.didMiniaturizeNotification, object: win)
        #expect(bar.isVisible && bot.phase == .dictating && !bot.isHandsFree)
        NotificationCenter.default.post(name: NSWindow.willCloseNotification, object: win)
        #expect(!bar.isVisible && bot.phase == .transcribing)
        try await waitUntil { bot.phase == .ready }
        #expect(bot.lines.isEmpty && bot.draft.text == "check the layout.")
    }

    @Test(arguments: [false, true], [false, true])
    func messagesStopBelowTheHeader(sidebar: Bool, dark: Bool) async throws {
        let bot = Bot(demo: .ready, lines: (0..<40).map {
            .init(isUser: $0.isMultiple(of: 2), text: "Message \($0) in a long conversation.")
        })
        if sidebar { bot.show("GucciBot", nil, others: ["Chef"]) }
        let win = chatWindow(bot)
        defer { win.close() }
        win.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        let view = try #require(win.contentView)
        view.layoutSubtreeIfNeeded()
        let split = try #require(find(NSSplitView.self, in: view))
        let detail = try #require(split.arrangedSubviews.last)
        let chat = try #require(find(NSScrollView.self, in: detail))
        let document = try #require(chat.documentView)
        for size in [CGSize(width: 640, height: 600), CGSize(width: sidebar ? 560 : 400, height: 420)] {
            win.setContentSize(size)
            try await waitForSidebar(in: split, visible: sidebar)
            view.layoutSubtreeIfNeeded()
            document.scroll(.init(x: 0, y: document.bounds.midY))
            #expect(chat.documentVisibleRect.minY > 0)
            #expect(win.toolbar?.isVisible == true)
            #expect(win.contentLayoutRect.maxY < win.frame.height)
            #expect(chat.convert(chat.bounds, to: nil).maxY <= win.contentLayoutRect.maxY)
        }
    }

    @Test func sidebarTracksTheRosterAndPreservesTheDraft() async throws {
        let bot = Bot(demo: .ready)
        bot.draft.text = "Still writing"
        let win = chatWindow(bot)
        defer { win.close() }
        let view = try #require(win.contentView)
        view.layoutSubtreeIfNeeded()
        let split = try #require(find(NSSplitView.self, in: view))
        let sidebar = try #require(split.arrangedSubviews.first)
        let editor = try #require(find(MessageField.Editor.self, in: view))
        try await waitForSidebar(in: split, visible: false)
        let chef = try #require(bot.make("Chef", job: "Suggest recipes"))
        try await waitForSidebar(in: split, visible: true)
        let table = try #require(find(NSTableView.self, in: sidebar))
        #expect(table.numberOfRows >= 2)
        #expect(table.selectedRow >= 0)
        let controller = try #require(split.delegate as? NSSplitViewController)
        controller.toggleSidebar(nil)
        try await waitForSidebar(in: split, visible: false)
        win.setContentSize(.init(width: 400, height: 420))
        view.layoutSubtreeIfNeeded()
        #expect(editor.string == "Still writing")
        #expect(editor === find(MessageField.Editor.self, in: view))
        win.setContentSize(.init(width: 640, height: 600))
        controller.toggleSidebar(nil)
        try await waitForSidebar(in: split, visible: true)
        #expect(bot.draft.text == "Still writing")
        bot.delete(chef)
        #expect(bot.roster.bots.count == 1)
    }

    /// Drives the bar with the events macOS would send. `pointer` stands in for the real mouse.
    @Test func theCallBarMovesWhenDraggedByAnyPart() async throws {
        _ = NSApplication.shared
        let key = "callBarPosition", before = UserDefaults.standard.string(forKey: key)
        defer { UserDefaults.standard.set(before, forKey: key) }
        UserDefaults.standard.removeObject(forKey: key)
        let bar = CallPanel.makePanel()
        defer { bar.close() }
        var opened = 0
        bar.alphaValue = 0
        bar.contentView = NSHostingView(rootView: CallBar(
            bot: Bot(demo: .listening, handsFree: true), settings: {}, chat: { opened += 1 }))
        bar.place(on: nil)
        bar.orderFrontRegardless()
        try await Task.sleep(for: .milliseconds(100))
        let start = bar.frame.origin
        func mouse(_ type: NSEvent.EventType, _ spot: CGPoint, movedBy move: CGVector = .zero) throws {
            let origin = bar.frame.origin
            bar.pointer = { .init(x: start.x + spot.x + move.dx, y: start.y + spot.y + move.dy) }
            let there = bar.pointer()
            bar.sendEvent(try #require(NSEvent.mouseEvent(
                with: type, location: .init(x: there.x - origin.x, y: there.y - origin.y), modifierFlags: [],
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: bar.windowNumber, context: nil,
                eventNumber: 1, clickCount: 1, pressure: type == .leftMouseUp ? 0 : 1)))
        }
        // The chat button is the third from the right.
        let wave = CGPoint(x: 110, y: 31), chat = CGPoint(x: 227, y: 31)
        try mouse(.leftMouseDown, chat)
        try mouse(.leftMouseUp, chat)
        try await Task.sleep(for: .milliseconds(50))
        #expect(opened == 1 && bar.frame.origin == start)
        for spot in [wave, chat] {
            bar.setFrameOrigin(start)
            try mouse(.leftMouseDown, spot)
            for step in stride(from: 10.0, through: 120, by: 10) { try mouse(.leftMouseDragged, spot, movedBy: .init(dx: -step, dy: -step)) }
            try mouse(.leftMouseUp, spot, movedBy: .init(dx: -120, dy: -120))
            try await Task.sleep(for: .milliseconds(50))
            #expect(bar.frame.origin == CGPoint(x: start.x - 120, y: start.y - 120))
        }
        #expect(opened == 1)
        let left = bar.frame.origin
        bar.setFrameOrigin(.zero)
        bar.place(on: nil)
        #expect(bar.frame.origin == left)
        // Far off every screen, it comes back to where it can be reached.
        UserDefaults.standard.set(NSStringFromPoint(.init(x: 90_000, y: 90_000)), forKey: key)
        bar.place(on: nil)
        #expect(NSScreen.screens.contains { $0.visibleFrame.contains(bar.frame) })
    }

    @Test func hostedChatKeepsTheEditorWhenABotStartsTalking() async throws {
        let bot = Bot(demo: .ready), panel = CallPanel()
        let win = chatWindow(bot, panel: panel)
        defer { panel.window?.close(); win.close() }
        let view = try #require(win.contentView)
        view.layoutSubtreeIfNeeded()
        let editor = try #require(find(MessageField.Editor.self, in: view))
        #expect(panel.window != nil && panel.window?.isVisible == false)
        editor.insertText("Keep this", replacementRange: NSRange(location: 0, length: 0))
        bot.show(.speaking, [.init(isUser: false, text: "Chef replied.")], false)
        try await Task.sleep(for: .milliseconds(50))
        view.layoutSubtreeIfNeeded()
        #expect(find(MessageField.Editor.self, in: view) === editor)
        #expect(editor.string == "Keep this" && bot.draft.text == "Keep this")
        #expect(editor.isEditable && !bot.canSubmit)
        bot.show(.ready, bot.lines, false)
        bot.draft.clear()
        try await Task.sleep(for: .milliseconds(50))
        view.layoutSubtreeIfNeeded()
        #expect(editor.string.isEmpty)
    }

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
        #expect(bar.styleMask.contains(.nonactivatingPanel))
        #expect(bar.collectionBehavior.contains(.canJoinAllSpaces))
        #expect(!bot.isHandsFree && bot.phase == .ready)
        center.post(name: NSWindow.didDeminiaturizeNotification, object: main)
        #expect(!bar.isVisible)
        bot.show(.listening, [], true, muted: true)
        center.post(name: NSWindow.didMiniaturizeNotification, object: main)
        #expect(bar.isVisible && bot.isHandsFree && bot.isMicrophoneMuted)
        center.post(name: NSWindow.didBecomeKeyNotification, object: main)
        #expect(!bar.isVisible && bot.isHandsFree && bot.isMicrophoneMuted)
        center.post(name: NSWindow.willCloseNotification, object: main)
        #expect(bar.isVisible)
        bot.show(.ready, [], false)
        center.post(name: NSWindow.willCloseNotification, object: main)
        #expect(!bar.isVisible)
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
