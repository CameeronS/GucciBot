import Foundation
import Synchronization
import Testing
@testable import GucciBotCore

/// A private URLSession stands in for T3 Code, including the signed upload step.
private final class TestServer: URLProtocol, @unchecked Sendable {
    struct Request: Sendable {
        let url: URL
        let body: Data
        let token: String?
        let contentType: String?
        var params: [String: Any] {
            let decoded = try? JSONSerialization.jsonObject(with: body) as? [String: Any]
            return decoded?["params"] as? [String: Any] ?? [:]
        }
        var tool: String? { params["name"] as? String }
        var args: [String: Any] { params["arguments"] as? [String: Any] ?? [:] }
    }

    static let log = Mutex<[Request]>([])
    static var requests: [Request] { log.withLock { $0 } }

    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func stopLoading() {}

    private var body: Data {
        if let data = request.httpBody { return data }
        guard let stream = request.httpBodyStream else { return Data() }
        stream.open()
        defer { stream.close() }
        var buffer = [UInt8](repeating: 0, count: 4096), data = Data()
        while true {
            let count = stream.read(&buffer, maxLength: buffer.count)
            if count <= 0 { return data }
            data.append(contentsOf: buffer.prefix(count))
        }
    }

    override func startLoading() {
        let url = request.url!
        let call = Request(url: url, body: body,
                           token: request.value(forHTTPHeaderField: "Authorization"),
                           contentType: request.value(forHTTPHeaderField: "Content-Type"))
        Self.log.withLock { $0.append(call) }
        var output: [String: Any] = [:]
        var status = 200
        switch call.tool {
        case "t3_attachment_prepare_upload":
            let id = (call.args["upload"] as? [String: Any])?["name"] as? String ?? "unknown"
            output = ["attachmentId": id, "relativeUrl": "/upload/\(id)?signed=true"]
        case "t3_thread_send_attachments", "t3_thread_send":
            output = ["threadId": call.args["threadId"] ?? "chat", "runId": "turn"]
        case "t3_thread_read":
            let last = Self.requests.last { $0.tool?.hasPrefix("t3_thread_send") == true }
            var history: [[String: String]] = []
            if let message = last?.args["message"] as? String {
                history.append(["type": "user_message", "runId": "turn", "text": message])
            }
            history.append(["type": "assistant_message", "runId": "turn", "text": "Received."])
            output = [
                "thread": ["status": "completed", "latestRunId": "turn"],
                "items": history,
            ]
        default:
            if url.path == "/upload/fail.png" { status = 400 }
        }
        var result: [String: Any] = ["structuredContent": output]
        switch call.args["threadId"] as? String {
        case "unavailable":
            result = ["structuredContent": ["code": "unavailable"], "isError": true,
                      "content": [["text": "The thread is unavailable."]]]
        case let id? where id.hasPrefix("gone"):
            // What T3 Code really answers for a thread id it doesn't know.
            let failure = ["_tag": "OrchestratorMcpFailure", "code": "thread_not_found",
                           "message": "Thread \(id) is no longer available."]
            let text = String(decoding: try! JSONSerialization.data(withJSONObject: failure), as: UTF8.self)
            result = ["content": [["type": "text", "text": text]], "isError": true]
        case "offline": status = 503
        case "signed-out": status = 401
        // The sign-in runs out after the first bit of the answer.
        case "expiring" where Self.requests.filter({ $0.args["limit"] as? Int == 40 }).count > 1: status = 401
        case "expiring" where call.tool == "t3_thread_read":
            result = ["structuredContent": ["thread": ["status": "running", "latestRunId": "turn"],
                                            "items": [["type": "assistant_message", "runId": "turn", "text": "One moment. Here"]]]]
        default: break
        }
        let response = HTTPURLResponse(url: url, statusCode: status, httpVersion: nil,
                                       headerFields: ["Mcp-Session-Id": "test", "Content-Type": "application/json"])!
        let data = try! JSONSerialization.data(withJSONObject: ["result": result])
        client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: data)
        client?.urlProtocolDidFinishLoading(self)
    }
}

@Suite(.serialized)
struct ChatTests {
    private let connection: T3Connection

    init() {
        TestServer.log.withLock { $0 = [] }
        let config = URLSessionConfiguration.ephemeral
        config.protocolClasses = [TestServer.self]
        connection = T3Connection(origin: URL(string: "https://t3.invalid")!, token: "test", http: URLSession(configuration: config))
    }

    private func image(_ name: String = "one") throws -> ChatImage {
        let data = Data(base64Encoded: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=")!
        return try ChatImage(data: data, name: name)
    }

    private func brain() throws -> Brain {
        var client = try T3Client(executable: "/usr/bin/false")
        client.connection = connection
        let model = BrainModel(provider: "local", providerName: "Local", slug: "test", name: "Test", isLegacy: false, fastOption: nil)
        return Brain(client: client, model: model, threadId: "chat", taught: Brain.lesson(job: ""),
                     folder: FileManager.default.temporaryDirectory)
    }

    @Test func typedTextAndImagesAreOneTurn() async throws {
        let first = try image("one.jpeg"), second = try image("two")
        let events = Mutex<[String]>([])
        let answer = try await brain().ask("Compare these", input: .typed([first, second])) { event in
            switch event {
            case .submitted: events.withLock { $0.append("sent") }
            case .sentence(let words): events.withLock { $0.append(words) }
            case .passingOn: break
            }
        }
        #expect(events.withLock { $0 } == ["sent", "Received."])
        #expect(answer.status == "completed")
        let uploads = TestServer.requests.filter { $0.url.path.hasPrefix("/upload") }
        #expect(uploads.map(\.body) == [first.data, second.data])
        #expect(uploads.allSatisfy { $0.contentType == "image/png" && $0.token == nil && $0.url.query == "signed=true" })
        let sends = TestServer.requests.filter { $0.tool?.hasPrefix("t3_thread_send") == true }
        try #require(sends.count == 1)
        let send = sends[0]
        #expect(send.tool == "t3_thread_send_attachments")
        #expect(send.token == "Bearer test")
        let attachments = try #require(send.args["attachments"] as? [[String: Any]])
        #expect(attachments.compactMap { $0["id"] as? String } == ["one.png", "two.png"])
        #expect(attachments.allSatisfy { $0["sizeBytes"] as? Int == first.data.count && $0["type"] as? String == "image" })
        let message = try #require(send.args["message"] as? String)
        #expect(message.hasPrefix("Compare these\n\n[Typed message]"))
        #expect(Brain.lines([.init(role: "user", runId: "turn", text: message)]).map(\.text) == ["Compare these"])
    }

    @Test func failedUploadDiscardsTheBatchWithoutSendingTheCaption() async throws {
        await #expect(throws: T3Error.self) {
            _ = try await connection.send("chat", "My caption", images: [image(), image("fail")])
        }
        for _ in 0..<100 {
            if TestServer.requests.filter({ $0.tool == "t3_attachment_discard" }).count == 2 { break }
            try await Task.sleep(for: .milliseconds(10))
        }
        let discarded = TestServer.requests.filter { $0.tool == "t3_attachment_discard" }
        #expect(discarded.compactMap { $0.args["attachmentId"] as? String } == ["one.png", "fail.png"])
        #expect(!TestServer.requests.contains { $0.tool?.hasPrefix("t3_thread_send") == true })
    }

    @Test func historyKeepsImagesWithTheirCaptionAndBot() async throws {
        let bot = try brain(), photo = try image()
        let pasted = "[Message from another bot]\nA: literal\n\n[Your name]\nExample"
        _ = try await bot.ask(pasted, input: .typed([photo])) { _ in }
        let line = try #require(try await bot.history().first)
        #expect(line.isUser && !line.isNote)
        #expect(line.text == pasted)
        #expect(line.input.images == [photo])
        // After a restart T3 returns the transcript, without the original image bytes.
        let restored = try #require(try await brain().history().first)
        #expect(restored.imageCount == 1 && restored.input.images.isEmpty)
        #expect(restored.text == pasted)
        _ = try await bot.ask("", input: .typed([photo])) { _ in }
        let only = try #require(try await bot.history().first)
        #expect(only.text.isEmpty && only.input.images == [photo])
        _ = try await bot.receive("Take a look", from: "Chef", named: "Coach", images: [photo])
        let note = try #require(try await bot.history().first)
        #expect(note.isNote && note.text == "Chef sent: “Take a look”")
        #expect(note.input.images == [photo])
    }

    @Test func typedMessagesForwardWithoutTranscriptionWarning() async throws {
        let brain = try brain()
        let thread = ThreadRef(id: "target")
        try await brain.tell(thread, "First\nsecond", input: .typed([]))
        try await brain.tell(thread, "Voice")
        try await brain.tell(thread, "Image", input: .typed([image()]))
        let sent = TestServer.requests.filter { $0.tool?.hasPrefix("t3_thread_send") == true }
        let texts = sent.compactMap { $0.args["message"] as? String }
        try #require(texts.count == 3)
        #expect(texts[0] == "First\nsecond")
        #expect(texts[1].hasPrefix("Voice\n\n(Spoken by the user."))
        #expect(texts[2] == "Image")
        #expect(sent[2].tool == "t3_thread_send_attachments")
        #expect(sent.allSatisfy { $0.args["threadId"] as? String == "target" })
    }

    @Test func unsupportedImageDestinationsFailBeforeUpload() async throws {
        let images = [try image()]
        let offline = try T3Client(executable: "/usr/bin/false")
        await #expect(throws: T3Error.self) { _ = try await offline.send("chat", "Hello", images: images) }
        await #expect(throws: T3Error.self) { _ = try await connection.send("chat", "Hello", on: "other", images: images) }
        #expect(TestServer.requests.isEmpty)
    }

    @Test func failedSendReportsTheReason() async throws {
        do {
            _ = try await connection.send("unavailable", "Test")
            Issue.record("Expected an unavailable thread")
        } catch let error as T3Error {
            #expect(error.message.contains("The thread is unavailable."))
            #expect(!error.isMissingThread)
        }
    }

    /// A thread that doesn't exist is worth telling the bot about. Anything else may pass, so it isn't.
    @Test func missingThreadIsToldApartFromATransientFailure() async throws {
        let brain = try brain()
        do {
            try await brain.tell(ThreadRef(id: "gone:placeholder"), "Hi")
            Issue.record("Expected a missing thread")
        } catch let error as T3Error {
            #expect(error.isMissingThread)
            #expect(error.message == "T3 Code said: Thread gone:placeholder is no longer available.")
        }
        do {
            _ = try await brain.look(at: ThreadRef(id: "gone"))
            Issue.record("Expected a missing thread")
        } catch let error as T3Error { #expect(error.isMissingThread) }
        do {
            _ = try await brain.look(at: ThreadRef(id: "offline"))
            Issue.record("Expected T3 Code to be unreachable")
        } catch let error as T3Error { #expect(!error.isMissingThread) }
    }

    /// Without this it could pick the voice it already has when asked for another one.
    @Test func theBotHearsWhichVoiceItHasButTheUserDoesNot() async throws {
        let bot = try brain()
        _ = try await bot.ask("Try another voice", voice: "Zoey") { _ in }
        let sent = try #require(TestServer.requests.last { $0.tool == "t3_thread_send" }?.args["message"] as? String)
        #expect(sent == "Try another voice\n\n[Your voice]\nZoey")
        #expect(try await bot.history().first?.text == "Try another voice")
    }

    /// A stand-in for the `t3` command. It starts the thread "new", and answers a look at a thread with `look`.
    private func command(look: String) throws -> URL {
        let file = FileManager.default.temporaryDirectory.appending(path: "t3-\(UUID().uuidString)")
        let script = """
            #!/bin/sh
            cat > /dev/null
            case "$2" in
            start) echo '{"threadId": "new", "runId": "turn"}' ;;
            show) [ "$3" = new ] || { echo "\(look)" >&2; exit 1; }
                echo '{"thread": {"status": "completed", "latestRunId": "turn"}, "messages": []}' ;;
            esac
            """
        try Data(script.utf8).write(to: file)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: file.path)
        return file
    }

    private func wake(_ thread: String, look: String = "", connected: Bool) async throws -> String {
        let file = try command(look: look)
        defer { try? FileManager.default.removeItem(at: file) }
        var client = try T3Client(executable: file.path)
        if connected { client.connection = connection }
        let model = BrainModel(provider: "local", providerName: "Local", slug: "test", name: "Test", isLegacy: false, fastOption: nil)
        let folder = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: folder) }
        return try await Brain(client: client, model: model, threadId: thread, taught: Brain.lesson(job: ""), folder: folder).prepare()
    }

    /// It used to start a new conversation whenever it couldn't reach the old one, such as when the sign-in ran out.
    @Test func aConversationIsOnlyGivenUpWhenItIsGone() async throws {
        await #expect(throws: T3Error.self) { try await wake("offline", connected: true) }
        await #expect(throws: T3Connection.SignedOut.self) { try await wake("signed-out", connected: true) }
        await #expect(throws: T3Error.self) { try await wake("old", look: "T3 Code isn't running.", connected: false) }
        #expect(try await wake("gone", connected: true) == "new")
        // What the command really prints for a thread that was deleted.
        let gone = "Thread old is no longer available. Thread ids belong to one environment: for a thread on a linked one, find it."
        #expect(try await wake("old", look: gone, connected: false) == "new")
    }

    /// A bot in this thread, and what its `t3` command, which can read the rest of the answer, was asked to do.
    private func bot(in thread: String, taught: String = Brain.lesson(job: "")) throws -> (Brain, commands: () -> [String]) {
        let file = FileManager.default.temporaryDirectory.appending(path: "t3-\(UUID().uuidString)")
        let script = """
            #!/bin/sh
            cat > /dev/null
            echo "$1 $2 $3" >> "$0.log"
            case "$2" in
            send) echo '{"threadId": "'$3'", "runId": "turn"}' ;;
            show) echo '{"thread": {"status": "completed", "latestRunId": "turn"},
                "messages": [{"role": "assistant", "runId": "turn", "text": "One moment. Here it is."}]}' ;;
            esac
            """
        try Data(script.utf8).write(to: file)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: file.path)
        var client = try T3Client(executable: file.path)
        client.connection = connection
        let model = BrainModel(provider: "local", providerName: "Local", slug: "test", name: "Test", isLegacy: false, fastOption: nil)
        let brain = Brain(client: client, model: model, threadId: thread, taught: taught, folder: FileManager.default.temporaryDirectory)
        return (brain, { ((try? String(contentsOfFile: file.path + ".log", encoding: .utf8)) ?? "").split(separator: "\n").map(String.init) })
    }

    private var sends: Int { TestServer.requests.filter { $0.tool?.hasPrefix("t3_thread_send") == true }.count }

    /// It used to ask again from the start, so the user and the bot saw the message twice.
    @Test func anAnswerCarriesOnWhenTheSignInRunsOut() async throws {
        let (brain, commands) = try bot(in: "expiring")
        let events = Mutex<[String]>([])
        let answer = try await brain.ask("Look", input: .typed([image()])) { event in
            switch event {
            case .submitted: events.withLock { $0.append("sent") }
            case .sentence(let words): events.withLock { $0.append(words) }
            case .passingOn: break
            }
        }
        #expect(events.withLock { $0 } == ["sent", "One moment.", "Here it is."])
        #expect(answer.text == "One moment. Here it is." && answer.status == "completed")
        #expect(sends == 1 && commands() == ["thread show expiring"])
        // The app gives up the connection, and what comes next goes the slower way.
        #expect(await brain.isSignedOut)
        await brain.use(nil)
        #expect(await !brain.isSignedOut)
        _ = try await brain.receive("Hi", from: "Max", named: "GucciBot")
        #expect(sends == 1 && commands().filter { $0 == "thread send expiring" }.count == 1)
    }

    @Test func aMessageFromAnotherBotIsNotSentAgainEither() async throws {
        let (brain, commands) = try bot(in: "expiring")
        #expect(try await brain.receive("Hi", from: "Max", named: "GucciBot").text == "One moment. Here it is.")
        #expect(sends == 1 && commands() == ["thread show expiring"])
    }

    @Test func aMessageThatWasNotAcceptedIsLeftToTheApp() async throws {
        let (brain, commands) = try bot(in: "signed-out")
        await #expect(throws: T3Connection.SignedOut.self) { _ = try await brain.ask("Hi") { _ in } }
        #expect(commands().isEmpty)
        await brain.use(nil)
        #expect(try await brain.ask("Hi") { _ in }.status == "completed")
        #expect(commands().filter { $0 == "thread send signed-out" }.count == 1)
    }

    /// The app has to hear that the sign-in ran out, without the bot being taught twice.
    @Test func newInstructionsAreNotSentAgainEither() async throws {
        let (brain, commands) = try bot(in: "expiring", taught: "old")
        await #expect(throws: T3Connection.SignedOut.self) { try await brain.prepare() }
        await brain.use(nil)
        #expect(try await brain.prepare() == "expiring")
        #expect(sends == 1 && !commands().contains("thread send expiring"))
    }

    @Test func theBotHearsWhatWasNotCarriedOutButTheUserDoesNot() async throws {
        let bot = try brain()
        _ = try await bot.report(["(tell gone) had no message after it."]) { _ in }
        let sent = try #require(TestServer.requests.last { $0.tool == "t3_thread_send" }?.args["message"] as? String)
        #expect(sent.hasPrefix("[Order not carried out]\n"))
        #expect(sent.contains("(tell gone) had no message after it."))
        // What the bot says or does about it shows, like its answer to news.
        #expect(try await bot.history().map(\.text) == ["Received."])
    }
}
