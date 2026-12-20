import Foundation

private struct Reply<T: Decodable>: Decodable {
    struct Failure: Decodable { let message: String }
    struct Outcome: Decodable {
        struct Content: Decodable { let text: String? }
        let structuredContent: T?
        let content: [Content]?
        private enum CodingKeys: CodingKey { case structuredContent, content, isError }

        init(from decoder: Decoder) throws {
            let values = try decoder.container(keyedBy: CodingKeys.self)
            let failed = try values.decodeIfPresent(Bool.self, forKey: .isError) == true
            // An error may have structured content of its own. Show the explanation T3 Code
            // supplied instead of trying to interpret it as a successful send.
            structuredContent = failed ? nil : try values.decodeIfPresent(T.self, forKey: .structuredContent)
            content = try values.decodeIfPresent([Content].self, forKey: .content)
        }
    }
    let result: Outcome?
    let error: Failure?
}

/// A tool's failure comes as JSON in its text, with a code saying what kind it is.
private struct ToolFailure: Decodable { let code: String; let message: String }

/// A direct line to T3 Code's MCP server, for when launching the `t3` command is too slow.
public actor T3Connection {
    public struct SignedOut: Error {}

    private let endpoint: URL
    private let token: String
    private let http: URLSession
    private var session: String?
    private var opening: Task<String?, Error>?
    private var lastId = 0

    public init(origin: URL, token: String, http: URLSession = .shared) {
        endpoint = origin.appending(path: "mcp")
        self.token = token
        self.http = http
    }

    func call<T: Decodable & Sendable>(
        _ tool: String, _ arguments: [String: any Sendable], timeout: TimeInterval = 15, as type: T.Type = T.self
    ) async throws -> T {
        func attempt() async throws -> Data {
            if session == nil { session = try await open() }
            return try await post("tools/call", ["name": tool, "arguments": arguments], timeout: timeout).body
        }
        let data: Data
        do { data = try await attempt() } catch is SessionEnded {
            // T3 Code restarted, so introduce ourselves again.
            session = nil
            data = try await attempt()
        }
        let reply = try JSONDecoder().decode(Reply<T>.self, from: data)
        if let error = reply.error { throw T3Error("T3 Code said: \(error.message)") }
        guard let value = reply.result?.structuredContent else {
            let text = reply.result?.content?.first?.text
            let failure = text.flatMap { try? JSONDecoder().decode(ToolFailure.self, from: Data($0.utf8)) }
            let said = failure?.message ?? text
            throw T3Error("T3 Code said: \(said?.prefix(300) ?? "nothing useful.")", code: failure?.code)
        }
        return value
    }

    // MARK: Protocol

    private struct SessionEnded: Error {}

    /// Several calls may arrive before the first one has connected. They share one session.
    private func open() async throws -> String? {
        if let opening { return try await opening.value }
        let task = Task { () -> String? in
            let hello = try await post("initialize", [
                "protocolVersion": "2025-06-18", "capabilities": [String: String](),
                "clientInfo": ["name": "GucciBot", "version": "0.3.0"],
            ], timeout: 10)
            _ = try await post("notifications/initialized", nil, timeout: 10, session: hello.session)
            return hello.session
        }
        opening = task
        defer { opening = nil }
        return try await task.value
    }

    private func post(
        _ method: String, _ params: [String: any Sendable]?, timeout: TimeInterval, session given: String? = nil
    ) async throws -> (body: Data, session: String?) {
        var message: [String: Any] = ["jsonrpc": "2.0", "method": method]
        if let params { message["params"] = params }
        let isNotification = method.hasPrefix("notifications/")
        if !isNotification { lastId += 1; message["id"] = lastId }

        var request = URLRequest(url: endpoint, timeoutInterval: timeout)
        request.httpMethod = "POST"
        request.httpBody = try JSONSerialization.data(withJSONObject: message)
        request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.setValue("application/json, text/event-stream", forHTTPHeaderField: "Accept")
        if method != "initialize" { request.setValue("2025-06-18", forHTTPHeaderField: "MCP-Protocol-Version") }
        if let id = given ?? session { request.setValue(id, forHTTPHeaderField: "Mcp-Session-Id") }

        let (bytes, response) = try await http.bytes(for: request)
        let http = response as! HTTPURLResponse
        switch http.statusCode {
        case 200..<300: break
        case 401: throw SignedOut()
        case 400, 404: throw SessionEnded()
        default: throw T3Error("T3 Code answered with error \(http.statusCode).")
        }
        let newSession = http.value(forHTTPHeaderField: "Mcp-Session-Id")
        if isNotification { return (Data(), newSession) }

        // A reply is either plain JSON or a stream of events that may carry progress first.
        let isStream = http.value(forHTTPHeaderField: "Content-Type")?.contains("event-stream") == true
        var body = ""
        for try await line in bytes.lines {
            if !isStream { body += line; continue }
            guard line.hasPrefix("data:") else { continue }
            let event = Data(line.dropFirst(5).utf8)
            let fields = try? JSONSerialization.jsonObject(with: event) as? [String: Any]
            if fields?["result"] != nil || fields?["error"] != nil { return (event, newSession) }
        }
        return (Data(body.utf8), newSession)
    }
}

extension T3Connection {
    private struct ReadResult: Decodable, Sendable {
        struct Item: Decodable, Sendable {
            let type: String
            let runId: String?
            let text: String?
        }
        let thread: T3Client.Snapshot.Thread
        let items: [Item]
    }

    func send(
        _ thread: String, _ message: String, on environment: String? = nil, mode: String = "queue",
        images: [ChatImage] = []
    ) async throws -> T3Client.Started {
        if !images.isEmpty {
            guard environment == nil else { throw T3Error("T3 Code can only send images to threads on this Mac.") }
            return try await sendImages(images, to: thread, message: message)
        }
        return try await call("t3_thread_send", place(environment).merging(
            ["threadId": thread, "message": message, "mode": mode]) { $1 })
    }

    private struct Done: Decodable, Sendable {}

    /// Upload first, then submit the whole turn in one call. The upload URL is already signed.
    private func sendImages(_ images: [ChatImage], to thread: String, message: String) async throws -> T3Client.Started {
        struct Upload: Decodable, Sendable { let attachmentId: String; let relativeUrl: String }
        guard images.count <= ChatImage.maxCount else { throw T3Error("Attach up to \(ChatImage.maxCount) images at once.") }
        var pending: [String] = []
        var attachments: [[String: any Sendable]] = []
        do {
            for image in images {
                try Task.checkCancellation()
                var item: [String: any Sendable] = [
                    "type": "image", "name": image.name, "mimeType": image.mimeType, "sizeBytes": image.data.count,
                ]
                let upload: Upload = try await call("t3_attachment_prepare_upload", ["upload": item])
                pending.append(upload.attachmentId)
                guard let url = URL(string: upload.relativeUrl, relativeTo: endpoint)?.absoluteURL,
                      url.scheme == endpoint.scheme, url.host == endpoint.host, url.port == endpoint.port
                else { throw T3Error("T3 Code returned an invalid upload address.") }
                var request = URLRequest(url: url, timeoutInterval: 30)
                request.httpMethod = "POST"
                request.setValue(image.mimeType, forHTTPHeaderField: "Content-Type")
                request.httpBody = image.data
                let (_, response) = try await http.data(for: request)
                guard let response = response as? HTTPURLResponse, (200..<300).contains(response.statusCode) else {
                    throw T3Error("T3 Code couldn’t upload \(image.name).")
                }
                item["id"] = upload.attachmentId
                attachments.append(item)
            }
            try Task.checkCancellation()
            return try await call("t3_thread_send_attachments", [
                "threadId": thread, "message": message, "attachments": attachments, "clientRequestId": UUID().uuidString,
            ])
        } catch {
            // Only pending uploads can be discarded. Cancellation must still release them.
            Task { [pending] in
                for id in pending {
                    _ = try? await call("t3_attachment_discard", ["attachmentId": id], as: Done.self)
                }
            }
            throw error
        }
    }

    /// `archive` or `unarchive`, among others.
    func organize(_ thread: String, _ action: String) async throws {
        _ = try await call("t3_thread_organize", ["threadId": thread, "action": action], as: Done.self)
    }

    private func place(_ environment: String?) -> [String: any Sendable] {
        environment.map { ["environmentId": $0] } ?? [:]
    }

    func show(_ thread: String, messages: Int, on environment: String? = nil) async throws -> T3Client.Snapshot {
        let read: ReadResult = try await call(
            "t3_thread_read", place(environment).merging(
                ["threadId": thread, "limit": messages, "runLimit": 1, "maxCharsPerItem": 20_000]) { $1 })
        return .init(thread: read.thread, messages: read.items.compactMap { item in
            let role = item.type == "user_message" ? "user" : item.type == "assistant_message" ? "assistant" : nil
            return role.map { .init(role: $0, runId: item.runId, text: item.text ?? "") }
        })
    }
}
