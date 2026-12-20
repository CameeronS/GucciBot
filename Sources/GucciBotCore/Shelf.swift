import Foundation

/// Puts the bots' chats where the user finds them in T3 Code: together in one group, each under the
/// bot's own name and face. T3 Code shows a project's icon next to a thread, so every bot has a project.
public struct Shelf: Sendable {
    private struct Projects: Decodable, Sendable {
        struct Project: Decodable, Sendable { let id: String; let workspaceRoot: String; let title: String?; let faviconPath: String? }
        let projects: [Project]
        let nextCursor: Int?
    }
    private struct Made: Decodable, Sendable { let id: String }
    private struct Found: Decodable, Sendable {
        struct Thread: Decodable, Sendable {
            struct Group: Decodable, Sendable { let id: String }
            let title: String?, projectId: String?, archived: Bool?, snoozed: Bool?, group: Group?
        }
        let thread: Thread
    }
    struct Group: Codable, Equatable, Sendable {
        struct Icon: Codable, Equatable, Sendable {
            var kind: String
            var name: String?, color: String?, emoji: String?, text: String?
        }
        let id: String, name: String
        var icon: Icon?

        var asInput: [String: any Sendable] {
            var all: [String: any Sendable] = ["id": id, "name": name]
            if let icon {
                let parts = [("kind", icon.kind), ("name", icon.name), ("color", icon.color), ("emoji", icon.emoji), ("text", icon.text)]
                all["icon"] = parts.reduce(into: [String: any Sendable]()) { if let value = $1.1 { $0[$1.0] = value } }
            }
            return all
        }
    }
    struct Started: Decodable, Sendable {
        let threadId: String, projectId: String, createdBy: String?, createdAt: String
        var group: Group?
    }
    private struct Threads: Decodable, Sendable { let threads: [Started] }
    private struct Done: Decodable, Sendable {}

    private let connection: T3Connection
    /// The group's id, made once for this Mac.
    private let group: String
    private let name: String
    public init(_ connection: T3Connection, group: String, name: String = "Bots") {
        (self.connection, self.group, self.name) = (connection, group, name)
    }

    /// Gives the bot's project its name and face. `icon` is a file name in `folder`.
    public func label(_ folder: URL, name: String, icon: String) async throws {
        var project = try await find(folder)
        if project == nil {
            let made: Made = try await connection.call("t3_project_create", ["title": name, "workspaceRoot": folder.path])
            project = made.id
        }
        _ = try await connection.call(
            "t3_project_update", ["projectId": project!, "title": name, "faviconPath": folder.appending(path: icon).path], as: Done.self)
    }

    /// Takes a deleted bot's project out of the list. Its conversation stays in the archive.
    public func putAway(_ folder: URL) async throws {
        guard let project = try await find(folder) else { return }
        _ = try await connection.call("t3_project_update", ["projectId": project, "archived": true], as: Done.self)
    }

    /// What T3 Code shows next to a chat: its project's folder, name and icon, and whether it's in the group.
    public func look(at thread: String) async throws -> (folder: String, name: String?, icon: String?, isGrouped: Bool)? {
        let found: Found = try await connection.call("t3_thread_read", ["threadId": thread, "limit": 1])
        guard let project = try await first(where: { $0.id == found.thread.projectId }) else { return nil }
        return (project.workspaceRoot, project.title, project.faviconPath, found.thread.group?.id == group)
    }

    private func find(_ folder: URL) async throws -> String? {
        try await first { $0.workspaceRoot == folder.path }?.id
    }

    private func first(where fits: (Projects.Project) -> Bool) async throws -> Projects.Project? {
        var cursor: Int? = 0
        while let from = cursor {
            let page: Projects = try await connection.call("t3_project_list", ["limit": 100, "cursor": from])
            if let found = page.projects.first(where: fits) { return found }
            cursor = page.nextCursor
        }
        return nil
    }

    public func rename(_ thread: String, _ name: String) async throws {
        let found: Found = try await connection.call("t3_thread_read", ["threadId": thread, "limit": 1])
        if found.thread.title == name { return }
        _ = try await connection.call(
            "t3_thread_update", ["action": "rename", "threadId": thread, "title": name], as: Done.self)
    }

    /// Puts a chat in the Bots group, in plain sight. Only do this once, so the user can move it later.
    public func place(_ thread: String) async throws {
        let found: Found = try await connection.call("t3_thread_read", ["threadId": thread, "limit": 1])
        if found.thread.archived == true { try await connection.organize(thread, "unarchive") }
        if found.thread.snoozed == true { try await connection.organize(thread, "unsnooze") }
        if found.thread.group?.id == group { return }
        if found.thread.group != nil {
            _ = try await connection.call("t3_thread_group", ["action": "ungroup", "threadId": thread], as: Done.self)
        }
        try await join(Group(id: group, name: name, icon: .init(kind: "lucide", name: "bot", color: "violet")), thread)
    }

    private func join(_ group: Group, _ thread: String) async throws {
        _ = try await connection.call(
            "t3_thread_group", ["action": "group", "threadId": thread, "group": group.asInput], as: Done.self)
    }

    /// T3 Code puts a thread in the group of the chat that started it, or makes a group named after that chat.
    /// For work a bot started, that's the wrong place: it belongs with the other threads of its project.
    public func fileWork(startedAfter date: Date, by bots: [String]) async throws {
        let recent: Threads = try await connection.call("t3_thread_list", ["allProjects": true, "limit": 30])
        let strays = Self.strays(recent.threads, group: group, bots: bots, after: date)
        if strays.isEmpty { return }
        for thread in strays {
            guard let project = try await first(where: { $0.id == thread.projectId }),
                  !project.workspaceRoot.contains("/Application Support/GucciBot/") else { continue }
            let others: Threads = try await connection.call("t3_thread_list", ["projectId": thread.projectId, "limit": 100])
            let home = Self.home(others.threads, group: group, bots: bots)
            _ = try await connection.call("t3_thread_group", ["action": "ungroup", "threadId": thread.threadId], as: Done.self)
            if let home { try await join(home, thread.threadId) }
        }
    }

    /// New threads made by an agent that are in the bots' group, or in one named after a bot.
    static func strays(_ threads: [Started], group: String, bots: [String], after date: Date) -> [Started] {
        let clock = Date.ISO8601FormatStyle(includingFractionalSeconds: true)
        return threads.filter { thread in
            guard let its = thread.group, thread.createdBy == "agent", let made = try? clock.parse(thread.createdAt) else { return false }
            return made > date && (its.id == group || bots.contains(its.name))
        }
    }

    /// The group most of the project's threads are in, if any.
    static func home(_ threads: [Started], group: String, bots: [String]) -> Group? {
        let groups = threads.compactMap(\.group).filter { $0.id != group && !bots.contains($0.name) }
        let sizes = Dictionary(groups.map { ($0.id, 1) }, uniquingKeysWith: +)
        // Newest first, so the one used last wins a tie.
        return groups.reversed().max { sizes[$0.id]! < sizes[$1.id]! }
    }
}
