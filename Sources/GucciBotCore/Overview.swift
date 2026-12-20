import Foundation

/// What is going on across all the user's machines, gathered while they are still talking so the
/// brain can answer without looking anything up.
public actor Overview {
    public struct Report: Sendable {
        let text: String
        /// The same facts without the passing of time, to tell whether anything changed.
        let key: String
    }

    struct Machine: Sendable { let id: String?; let name: String }

    struct Thread: Decodable, Sendable {
        struct Task: Decodable, Sendable {}
        let threadId: String
        let projectId: String
        let title: String
        let status: String
        let providerInstanceId: String?
        let waitingForInput: Bool?
        let pendingBackgroundTasks: [Task]?
        let updatedAt: String

        var isActive: Bool {
            waitingForInput == true || pendingBackgroundTasks?.isEmpty == false
                || ["running", "waiting", "starting", "queued", "preparing"].contains(status)
        }
        var state: String {
            waitingForInput == true ? "needs the user's answer"
                : status == "waiting" ? "waiting" : isActive ? "running" : status
        }
    }

    struct Project: Decodable, Sendable {
        let id: String
        let title: String
        var workspaceRoot: String?
        /// The bots' own projects, on any machine that runs GucciBot.
        var isOwn: Bool { workspaceRoot?.contains("/Application Support/GucciBot/") == true }
    }
    struct State: Sendable { var threads: [Thread]; var projects: [Project]; var checked: Date }

    private struct Links: Decodable, Sendable {
        struct Link: Decodable, Sendable { let environmentId: String; let label: String; let status: String }
        let links: [Link]
    }
    private struct Threads: Decodable, Sendable { let threads: [Thread] }
    private struct Projects: Decodable, Sendable { let projects: [Project] }

    private let connection: T3Connection
    private var machines = [Machine(id: nil, name: "This Mac")]
    private var states: [String: State] = [:]
    private var checking: [String: Task<Void, Never>] = [:]

    public init(connection: T3Connection) { self.connection = connection }

    /// Starts checking every machine at once. Machines still being checked are left to finish.
    public func refresh() {
        machines.forEach(check)
        guard checking["links"] == nil else { return }
        checking["links"] = Task {
            if let found: Links = try? await connection.call("t3_environment_links", [:]) {
                machines = [machines[0]] + found.links.filter { $0.status == "reachable" }.map { Machine(id: $0.environmentId, name: $0.label) }
                machines.filter { states[$0.name] == nil }.forEach(check)
            }
            checking["links"] = nil
        }
    }

    /// The latest overview. Gives machines it knows nothing recent about a moment, then goes with what
    /// it has, so one slow machine doesn't hold up every answer.
    public func report(patience: TimeInterval = 0.4) async -> Report? {
        let deadline = Date().addingTimeInterval(patience)
        while !checking.isEmpty, Date() < deadline,
              machines.contains(where: { (states[$0.name]?.checked ?? .distantPast).timeIntervalSinceNow < -60 }) { try? await Task.sleep(for: .milliseconds(20)) }
        // With no facts at all yet, a little longer still beats making the brain look it up.
        while states.isEmpty, !checking.isEmpty, Date() < deadline.addingTimeInterval(2) {
            try? await Task.sleep(for: .milliseconds(20))
        }
        return states.isEmpty ? nil : Self.write(machines, states, now: Date())
    }

    private func check(_ machine: Machine) {
        guard checking[machine.name] == nil else { return }
        checking[machine.name] = Task {
            let place: [String: any Sendable] = machine.id.map { ["environmentId": $0] } ?? [:]
            @Sendable func with(_ more: [String: any Sendable]) -> [String: any Sendable] { place.merging(more) { $1 } }
            let active = ["running", "waiting", "starting", "queued", "preparing"]
            async let busy: Threads = connection.call("t3_thread_list", with(["allProjects": true, "statuses": active, "limit": 30]))
            async let recent: Threads = connection.call("t3_thread_list", with(["allProjects": true, "limit": 8]))
            async let projects: Projects = connection.call("t3_project_list", with(["limit": 50]))
            if let (busy, recent) = try? await (busy.threads, recent.threads) {
                let known = Set(busy.map(\.threadId))
                states[machine.name] = State(
                    threads: busy + recent.filter { !known.contains($0.threadId) },
                    projects: (try? await projects.projects) ?? states[machine.name]?.projects ?? [], checked: Date())
            }
            checking[machine.name] = nil
        }
    }

    /// A thread the user could talk to.
    public struct Contact: Equatable, Sendable {
        public let thread: ThreadRef
        public let name: String
        public let machine: String
        public init(thread: ThreadRef, name: String, machine: String) {
            (self.thread, self.name, self.machine) = (thread, name, machine)
        }
    }

    public func contacts() -> [Contact] {
        machines.flatMap { machine -> [Contact] in
            guard let state = states[machine.name] else { return [] }
            return Self.visible(state).map {
                Contact(thread: .init(id: $0.threadId, environment: machine.id), name: $0.title, machine: machine.name)
            }
        }
    }

    /// Leaves out GucciBot's own threads, and helpers inside other threads, which can't be messaged.
    private static func visible(_ state: State) -> [Thread] {
        let own = Set(state.projects.filter(\.isOwn).map(\.id))
        return state.threads.filter { !own.contains($0.projectId) && !$0.threadId.hasPrefix("thread:subagent:") }
    }

    static func write(_ machines: [Machine], _ states: [String: State], now: Date) -> Report {
        func ago(_ date: Date) -> String {
            let minutes = Int(now.timeIntervalSince(date) / 60)
            return minutes < 1 ? "just now" : minutes < 60 ? "\(minutes) min ago" : minutes < 2880 ? "\(minutes / 60) h ago" : "\(minutes / 1440) days ago"
        }
        let clock = Date.ISO8601FormatStyle(includingFractionalSeconds: true)
        var text: [String] = [], key: [String] = []
        for machine in machines {
            guard let state = states[machine.name] else {
                text.append("\(machine.name): still being checked.")
                key.append(machine.name)
                continue
            }
            let stale = now.timeIntervalSince(state.checked) > 60 ? ", checked \(ago(state.checked))" : ""
            text.append("\(machine.name)\(machine.id.map { " (environmentId \($0))" } ?? "")\(stale):")
            key.append(machine.name)
            let names = Dictionary(state.projects.map { ($0.id, $0.title) }) { first, _ in first }
            let threads = visible(state)
            if !threads.contains(where: \.isActive) { text.append("- nothing running") }
            for thread in threads {
                let title = thread.title.replacingOccurrences(of: "\n", with: " ").prefix(90)
                let place = names[thread.projectId].map { " in \($0)" } ?? ""
                let when = (try? clock.parse(thread.updatedAt)).map { ", " + ago($0) } ?? ""
                let fact = "- \(thread.state): \"\(title)\"\(place)"
                text.append("\(fact)\(when) [\(thread.threadId)]")
                key.append(fact)
            }
            let projects = state.projects.filter { !$0.isOwn }.map { "\($0.title) [\($0.id)]" }.joined(separator: ", ")
            if !projects.isEmpty { text.append("- projects: \(projects)"); key.append(projects) }
        }
        return Report(text: text.joined(separator: "\n"), key: key.joined(separator: "\n"))
    }
}
