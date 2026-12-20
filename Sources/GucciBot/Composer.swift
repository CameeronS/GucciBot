import SwiftUI
import GucciBotCore

struct Composer: View {
    @ObservedObject var bot: Bot
    @ObservedObject var draft: ChatDraft
    var isDropping: Bool
    @Environment(\.colorScheme) private var scheme
    @State private var choosing = false

    private var needsConnection: Bool { !draft.images.isEmpty && !bot.isConnected }
    private var isRemote: Bool { !draft.images.isEmpty && bot.contact?.thread.environment != nil }
    private var canSend: Bool { draft.canSend && bot.canSubmit && !needsConnection && !isRemote }

    var body: some View {
        VStack(spacing: 10) {
            if let problem = draft.problem {
                Notice(text: problem) { draft.problem = nil }
            } else if needsConnection {
                HStack {
                    Text("Connect to T3 Code to send images.").foregroundStyle(.secondary)
                    Spacer()
                    SettingsLink { Text("Settings…") }
                }
            } else if isRemote {
                Text("Choose a thread on this Mac to send images.").foregroundStyle(.secondary)
            }
            VStack(alignment: .leading, spacing: 12) {
                if !draft.images.isEmpty {
                    ImageStrip(images: draft.images) { id in draft.images.removeAll { $0.id == id } }
                        .disabled(draft.isSending)
                }
                MessageField(draft: draft) {
                    if canSend { bot.submit() }
                }
                .overlay(alignment: .topLeading) {
                    if draft.displayText.isEmpty {
                        Text(bot.isDictating ? bot.status : "Message \(bot.contact?.name ?? bot.name)…")
                            .font(.system(size: 15)).foregroundStyle(.secondary).lineLimit(1)
                            .allowsHitTesting(false)
                    }
                }
                .padding(.horizontal, 7).padding(.top, 5)
                HStack(spacing: 6) {
                    if draft.isImporting {
                        ProgressView().controlSize(.small).frame(width: 32, height: 32)
                    } else {
                        Button { choosing = true } label: {
                            Label("Attach Images", systemImage: "paperclip")
                        }
                        .buttonStyle(RoundControl()).disabled(!draft.canAttach)
                        .help("Attach Images").keyboardShortcut("o")
                    }
                    if !bot.contacts.isEmpty || bot.contact != nil {
                        ContactPicker(bot: bot)
                            .disabled(!bot.isUsable || draft.isSending)
                    }
                    Spacer(minLength: 0)
                    controls
                }
            }
            .padding(11)
            .background {
                RoundedRectangle(cornerRadius: 22)
                    .fill(scheme == .dark ? Color(white: 0.155) : Color.white)
                    .shadow(color: .black.opacity(scheme == .dark ? 0.16 : 0.06), radius: 8, y: 3)
            }
            .overlay {
                RoundedRectangle(cornerRadius: 22)
                    .strokeBorder(isDropping ? Color.accentColor : Color.primary.opacity(0.16), lineWidth: isDropping ? 2 : 1)
                    .allowsHitTesting(false)
            }
        }
        .fileImporter(isPresented: $choosing, allowedContentTypes: [.image], allowsMultipleSelection: true) { result in
            do { draft.attach(try result.get()) } catch { draft.problem = error.localizedDescription }
        }
    }

    @ViewBuilder private var controls: some View {
        if bot.isDictating {
            DictationControls(bot: bot)
        } else if bot.phase == .thinking || bot.phase == .speaking {
            Button(action: bot.stopTalking) {
                Label("Stop", systemImage: "stop.fill")
            }
            .buttonStyle(RoundControl(prominent: true))
            .help("Stop reply")
        } else {
            if bot.canDictate {
                Button(action: bot.startDictation) { Label("Dictate", systemImage: "mic") }
                    .buttonStyle(RoundControl())
                    .help("Dictate into this message")
            }
            Button(action: bot.submit) { Label("Send Message", systemImage: "arrow.up") }
                .buttonStyle(RoundControl(prominent: canSend)).disabled(!canSend)
                .help("Send Message (Return)")
        }
    }
}

struct DictationControls: View {
    @ObservedObject var bot: Bot
    var diameter: CGFloat = 34

    var body: some View {
        Button(action: bot.cancelDictation) { Label("Cancel Dictation", systemImage: "xmark") }
            .buttonStyle(RoundControl(diameter: diameter)).help("Cancel Dictation")
            .keyboardShortcut(.cancelAction)
        if bot.phase == .dictating {
            Button(action: bot.finishDictation) { Label("Finish Dictation", systemImage: "checkmark") }
                .buttonStyle(RoundControl(diameter: diameter, prominent: true))
                .help("Finish dictation and edit the text")
        } else {
            ProgressView().controlSize(.small).frame(width: diameter, height: diameter)
                .accessibilityLabel("Transcribing")
        }
    }
}

struct ContactPicker: View {
    @ObservedObject var bot: Bot

    var body: some View {
        Menu {
            ContactOptions(bot: bot)
        } label: {
            HStack(spacing: 5) {
                Image(systemName: bot.contact == nil ? "bubble.left.and.bubble.right" : "arrow.turn.up.right")
                Text(bot.contact?.name ?? "Threads").lineLimit(1).truncationMode(.middle)
                Image(systemName: "chevron.down").font(.system(size: 9, weight: .semibold))
            }
            .font(.system(size: 13, weight: .medium))
            .foregroundStyle(bot.contact == nil ? AnyShapeStyle(.secondary) : AnyShapeStyle(.primary))
            .padding(.horizontal, 7).frame(height: 32)
            .contentShape(Capsule())
        }
        .menuIndicator(.hidden).menuStyle(.button).buttonStyle(.plain)
        .help(bot.contact.map { "Talking to \($0.name) · \($0.machine)" } ?? "Talk to a thread by name")
        .accessibilityLabel("Talking to \(bot.contact?.name ?? bot.name). Choose thread.")
    }
}

struct ContactOptions: View {
    @ObservedObject var bot: Bot
    var body: some View {
        Button { bot.talk(to: nil) } label: {
            if bot.contact == nil { Label(bot.name, systemImage: "checkmark") } else { Text("Back to \(bot.name)") }
        }
        ForEach(machines, id: \.self) { machine in
            Section(machine) {
                ForEach(bot.contacts.filter { $0.machine == machine }, id: \.thread) { contact in
                    Button { bot.talk(to: contact) } label: {
                        if bot.contact?.thread == contact.thread { Label(contact.name, systemImage: "checkmark") }
                        else { Text(contact.name) }
                    }
                }
            }
        }
    }

    private var machines: [String] {
        bot.contacts.map(\.machine).reduce(into: []) { if !$0.contains($1) { $0.append($1) } }
    }
}

/// A plain AppKit text view lets Return, input methods, paste and text selection work together.
struct MessageField: NSViewRepresentable {
    @ObservedObject var draft: ChatDraft
    var submit: () -> Void
    private static let font = NSFont.systemFont(ofSize: 15)

    func makeNSView(context: Context) -> NSScrollView {
        let scroll = NSScrollView()
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        let text = Editor()
        text.isRichText = false
        text.isAutomaticQuoteSubstitutionEnabled = false
        text.isAutomaticDashSubstitutionEnabled = false
        text.allowsUndo = true
        text.font = Self.font
        text.drawsBackground = false
        text.textColor = .labelColor
        text.insertionPointColor = .labelColor
        text.autoresizingMask = .width
        text.isVerticallyResizable = true
        text.isHorizontallyResizable = false
        text.textContainerInset = .zero
        text.textContainer?.lineFragmentPadding = 0
        text.textContainer?.widthTracksTextView = true
        text.setAccessibilityLabel("Message")
        scroll.documentView = text
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        guard let editor = scroll.documentView as? Editor else { return }
        editor.draft = draft
        editor.submit = submit
        editor.display(draft)
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSScrollView, context: Context) -> CGSize? {
        guard let width = proposal.width, width > 0 else { return nil }
        let bounds = (draft.displayText + " ").boundingRect(
            with: .init(width: width, height: 120), options: [.usesLineFragmentOrigin, .usesFontLeading],
            attributes: [.font: Self.font])
        return CGSize(width: width, height: min(112, max(20, ceil(bounds.height))))
    }

    final class Editor: NSTextView, NSTextStorageDelegate {
        weak var draft: ChatDraft? {
            didSet { if oldValue !== draft { textStorage?.delegate = self } }
        }
        var submit: (() -> Void)?
        private var beforeDictation: String?
        private var updating = false

        func display(_ draft: ChatDraft) {
            updating = true
            defer { updating = false }
            isEditable = !draft.isSending && draft.dictation == nil
            guard !hasMarkedText() else { return }
            if draft.dictation != nil {
                if beforeDictation == nil { beforeDictation = draft.text }
                if string != draft.displayText { string = draft.displayText }
                scrollRangeToVisible(NSRange(location: string.utf16.count, length: 0))
            } else if let original = beforeDictation {
                beforeDictation = nil
                string = draft.text.hasPrefix(original) ? original : draft.text
                let end = NSRange(location: string.utf16.count, length: 0)
                setSelectedRange(end)
                // Insert the final words once, so Undo removes the dictation in one step.
                if draft.text != string {
                    breakUndoCoalescing()
                    insertText(String(draft.text.dropFirst(original.count)), replacementRange: end)
                    breakUndoCoalescing()
                }
                window?.makeFirstResponder(self)
            } else if string != draft.text {
                string = draft.text
                undoManager?.removeAllActions(withTarget: self)
            }
        }

        // AppKit also edits the storage directly for Undo and Redo.
        func textStorage(_ storage: NSTextStorage, didProcessEditing actions: NSTextStorageEditActions,
                         range: NSRange, changeInLength: Int) {
            guard !updating, actions.contains(.editedCharacters), let draft, draft.dictation == nil,
                  draft.text != storage.string else { return }
            draft.text = storage.string
        }

        override func insertNewline(_ sender: Any?) {
            if NSApp.currentEvent?.modifierFlags.contains(.shift) == true { super.insertNewline(sender) }
            else { submit?() }
        }

        // NSTextView normally inserts U+2028 for this command. Send a plain newline to T3 Code.
        override func insertLineBreak(_ sender: Any?) { super.insertNewline(sender) }

        // Advertise images to AppKit so the Paste command works even with no text on the
        // clipboard, and a Finder drop over the editor adds the picture instead of its path.
        override var readablePasteboardTypes: [NSPasteboard.PasteboardType] {
            ChatDraft.attachmentTypes + super.readablePasteboardTypes
        }

        override var acceptableDragTypes: [NSPasteboard.PasteboardType] {
            ChatDraft.attachmentTypes + super.acceptableDragTypes
        }

        override func readSelection(from board: NSPasteboard, type: NSPasteboard.PasteboardType) -> Bool {
            if ChatDraft.attachmentTypes.contains(type), let draft {
                return isEditable && draft.pasteImages(from: board)
            }
            return super.readSelection(from: board, type: type)
        }
    }
}

struct ImageStrip: View {
    let images: [ChatImage]
    var alignment: UnitPoint = .leading
    var remove: ((UUID) -> Void)?
    @State private var preview: ChatImage?

    var body: some View {
        let size: CGFloat = remove == nil ? (images.count == 1 ? 190 : 100) : 64
        ScrollView(.horizontal) {
            HStack(spacing: 8) {
                ForEach(images) { image in
                    Button { preview = image } label: {
                        Thumbnail(image: image, size: size)
                            .frame(minHeight: remove == nil ? nil : size)
                            .background(.primary.opacity(0.05), in: .rect(cornerRadius: 10))
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Preview \(image.name)")
                    .overlay(alignment: .topTrailing) {
                        if let remove {
                            Button { remove(image.id) } label: {
                                Image(systemName: "xmark.circle.fill")
                                    .font(.system(size: 18)).symbolRenderingMode(.palette)
                                    .foregroundStyle(.white, .black.opacity(0.78))
                                    .padding(3).contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel("Remove \(image.name)")
                        }
                    }
                }
            }
        }
        .scrollIndicators(.hidden)
        .defaultScrollAnchor(alignment, for: .alignment)
        .fixedSize(horizontal: false, vertical: true)
        .popover(item: $preview) { image in
            if let picture = NSImage(data: image.data) {
                Image(nsImage: picture).resizable().scaledToFit().frame(width: 480, height: 360).padding(10)
            }
        }
    }
}

private struct Thumbnail: View {
    let image: ChatImage
    let size: CGFloat
    @State private var picture: CGImage?

    var body: some View {
        Group {
            if let picture {
                Image(decorative: picture, scale: 2)
                    .resizable().scaledToFit().frame(maxWidth: size * 1.4, maxHeight: size)
            } else {
                ProgressView().controlSize(.small).frame(width: size, height: size)
            }
        }
        .clipShape(.rect(cornerRadius: 10))
        .overlay(RoundedRectangle(cornerRadius: 10).stroke(.primary.opacity(0.1), lineWidth: 0.7))
        .task(id: image.id) {
            picture = await Task.detached { [image, size] in image.thumbnail(size: Int(size * 3)) }.value
        }
    }
}
