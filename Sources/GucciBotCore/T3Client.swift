import Foundation

public struct T3Error: LocalizedError {
    public let message: String
    /// What T3 Code calls the problem, when it says.
    let code: String?
    public init(_ message: String, code: String? = nil) { (self.message, self.code) = (message, code) }
    public var errorDescription: String? { message }
    /// The thread isn't there, so trying again won't help. Anything else, such as T3 Code being closed, may pass.
    public var isMissingThread: Bool { code == "thread_not_found" }
}

/// Drives T3 Code through its `t3` command, which already knows how to reach the running app.
/// Once the user has approved a direct connection, the calls every reply needs go that way instead.
public struct T3Client: Sendable {
    let executable: String
    public var connection: T3Connection?

    public init(executable override: String? = nil) throws {
        let home = NSHomeDirectory()
        let candidates = [
            override,
            ProcessInfo.processInfo.environment["GUCCIBOT_T3"],
            "\(home)/.t3/bin/t3", "/opt/homebrew/bin/t3", "/usr/local/bin/t3",
        ].compactMap { $0 }
        guard let found = candidates.first(where: FileManager.default.isExecutableFile(atPath:)) else {
            throw T3Error("I can't find the t3 command. Install it from T3 Code, then reopen GucciBot.")
        }
        executable = found
    }

    public struct Started: Decodable, Sendable { public let threadId: String; public let runId: String? }

    public struct Snapshot: Decodable, Sendable {
        public struct Thread: Decodable, Sendable {
            struct Task: Decodable, Sendable {}
            public let status: String
            public let latestRunId: String?
            var title: String?
            var archived: Bool?
            var pendingRequestCount: Int?
            var pendingBackgroundTasks: [Task]?
        }
        public struct Message: Decodable, Sendable {
            public let role: String
            public let runId: String?
            public let text: String
        }
        public let thread: Thread
        public let messages: [Message]
    }

    public func addProject(path: String, title: String) async throws {
        _ = try await run(["project", "add", path, "--title", title])
    }

    public func start(project: String, title: String, model: BrainModel, message: String) async throws -> Started {
        try await json(["thread", "start", project, "-", "--title", title] + model.arguments, stdin: message)
    }

    /// With `cuttingIn`, whatever the agent was doing stops and it answers this instead. The `t3` command
    /// can't do that, so there the message waits its turn.
    public func send(
        _ thread: String, _ message: String, cuttingIn: Bool = false, images: [ChatImage] = []
    ) async throws -> Started {
        if let connection {
            return try await connection.send(thread, message, mode: cuttingIn ? "restart" : "queue", images: images)
        }
        guard images.isEmpty else { throw T3Error("Connect to T3 Code in Settings to send images.") }
        return try await json(["thread", "send", thread, "-"], stdin: message)
    }

    public func show(_ thread: String, messages: Int) async throws -> Snapshot {
        if let connection { return try await connection.show(thread, messages: messages) }
        return try await json(["thread", "show", thread, "--messages", "\(messages)"])
    }

    /// Delivers the user's words to one of their threads. A busy agent sees them while it works.
    func tell(_ thread: ThreadRef, _ message: String, images: [ChatImage] = []) async throws {
        if let connection {
            _ = try await connection.send(thread.id, message, on: thread.environment, mode: "auto", images: images)
        } else if thread.environment == nil {
            _ = try await send(thread.id, message, images: images)
        } else { throw Self.farAway }
    }

    func show(_ thread: ThreadRef, messages: Int) async throws -> Snapshot {
        if let connection { return try await connection.show(thread.id, messages: messages, on: thread.environment) }
        guard thread.environment == nil else { throw Self.farAway }
        return try await show(thread.id, messages: messages)
    }

    private static let farAway = T3Error("I need the direct connection to reach other machines. Press Connect in settings.")

    public func configure(_ thread: String, model: BrainModel) async throws {
        _ = try await run(["thread", "configure", thread] + model.arguments)
    }

    private func json<T: Decodable>(_ args: [String], stdin: String? = nil) async throws -> T {
        let data = try await run(args + ["--json"], stdin: stdin)
        do { return try JSONDecoder().decode(T.self, from: data) } catch {
            throw T3Error("T3 Code gave an answer I couldn't read.")
        }
    }

    func run(_ args: [String], stdin: String? = nil, timeout: TimeInterval = 30) async throws -> Data {
        try await withCheckedThrowingContinuation { done in
            DispatchQueue.global(qos: .userInitiated).async {
                done.resume(with: Result { try runSync(args, stdin: stdin, timeout: timeout) })
            }
        }
    }

    private func runSync(_ args: [String], stdin: String?, timeout: TimeInterval) throws -> Data {
        let process = Process()
        let (input, output, errors) = (Pipe(), Pipe(), Pipe())
        process.executableURL = URL(fileURLWithPath: executable)
        process.arguments = args
        process.standardInput = input
        process.standardOutput = output
        process.standardError = errors
        try process.run()
        let killer = DispatchWorkItem { process.terminate() }
        DispatchQueue.global().asyncAfter(deadline: .now() + timeout, execute: killer)
        defer { killer.cancel() }

        // Drain stderr alongside stdout, or a chatty command could fill the pipe and hang.
        var errorData = Data()
        let drained = DispatchGroup()
        DispatchQueue.global().async(group: drained) { errorData = errors.fileHandleForReading.readDataToEndOfFile() }
        if let stdin { try? input.fileHandleForWriting.write(contentsOf: Data(stdin.utf8)) }
        try? input.fileHandleForWriting.close()
        let data = output.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        drained.wait()

        guard process.terminationStatus == 0 else {
            let detail = [errorData, data].map { String(decoding: $0, as: UTF8.self) }.joined(separator: "\n")
                .trimmingCharacters(in: .whitespacesAndNewlines)
            // The command gives no code, only words.
            let isMissing = detail.hasPrefix("Thread ") && detail.contains(" is no longer available.")
            throw T3Error("T3 Code said: \(detail.suffix(300))", code: isMissing ? "thread_not_found" : nil)
        }
        return data
    }
}
