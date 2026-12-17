import Foundation

/// Keeps an eye on threads the user is waiting for, and says when one finishes or needs an answer.
public actor Watcher {
    public struct News: Equatable, Sendable {
        public let thread: ThreadRef
        public let name: String
        public let needsAnswer: Bool
        let status: String
        let text: String
    }

    struct Watch: Codable, Equatable, Sendable {
        let thread: ThreadRef
        let since: Date
        var told: String?
        var hasAsked = false
    }

    private let look: @Sendable (ThreadRef) async throws -> T3Client.Snapshot
    private let save: @Sendable (Data) -> Void
    private let tell: @Sendable (News) async -> Void
    private var watches: [Watch]
    private var watching: Task<Void, Never>?

    /// `saved` is what `save` was last given, so a wait survives restarting the app.
    public init(
        saved: Data?, look: @escaping @Sendable (ThreadRef) async throws -> T3Client.Snapshot,
        save: @escaping @Sendable (Data) -> Void, tell: @escaping @Sendable (News) async -> Void
    ) {
        watches = saved.flatMap { try? JSONDecoder().decode([Watch].self, from: $0) } ?? []
        (self.look, self.save, self.tell) = (look, save, tell)
    }

    public func add(_ thread: ThreadRef) {
        watches.removeAll { $0.thread == thread }
        watches.append(Watch(thread: thread, since: Date()))
        store()
        start()
    }

    public func start() {
        guard watching == nil, !watches.isEmpty else { return }
        watching = Task {
            // Otherwise macOS slows the app right down while its window is closed.
            let activity = ProcessInfo.processInfo.beginActivity(
                options: .userInitiatedAllowingIdleSystemSleep, reason: "Waiting for a T3 Code thread")
            defer { ProcessInfo.processInfo.endActivity(activity) }
            while !watches.isEmpty {
                try? await Task.sleep(for: .seconds(3))
                await check()
            }
            watching = nil
        }
    }

    private func check() async {
        for watch in watches {
            let snapshot = try? await look(watch.thread)
            // It may have been replaced or dropped while we were looking.
            guard let index = watches.firstIndex(of: watch) else { continue }
            let (next, news) = Self.step(watch, snapshot, now: Date())
            if next == watch { continue }
            if let next { watches[index] = next } else { watches.remove(at: index) }
            store()
            if let news { await tell(news) }
        }
    }

    private func store() { if let data = try? JSONEncoder().encode(watches) { save(data) } }

    /// What one look means: the watch to carry on with, if any, and anything worth saying.
    static func step(_ watch: Watch, _ snapshot: T3Client.Snapshot?, now: Date) -> (Watch?, News?) {
        if now.timeIntervalSince(watch.since) > 24 * 3600 { return (nil, nil) }
        guard let snapshot else { return (watch, nil) }
        let thread = snapshot.thread
        var next = watch
        func news(needsAnswer: Bool) -> News {
            let text = snapshot.messages.last { $0.role == "assistant" && $0.runId == thread.latestRunId }?.text ?? ""
            return News(thread: watch.thread, name: thread.title ?? "That thread", needsAnswer: needsAnswer,
                        status: thread.status, text: text)
        }
        if (thread.pendingRequestCount ?? 0) > 0 {
            next.hasAsked = true
            return (next, watch.hasAsked ? nil : news(needsAnswer: true))
        }
        next.hasAsked = false
        let hasEnded = ["completed", "failed", "interrupted", "cancelled", "rolled_back", "idle"].contains(thread.status)
        guard hasEnded else { return (next, nil) }
        // Work left running in the background will wake the thread again, so stay for that.
        let isDone = thread.pendingBackgroundTasks?.isEmpty != false
        if let run = thread.latestRunId, run == watch.told { return (isDone ? nil : next, nil) }
        next.told = thread.latestRunId
        return (isDone ? nil : next, news(needsAnswer: false))
    }
}
