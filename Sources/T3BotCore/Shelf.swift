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
    private struct Done: Decodable, Sendable {}

    private let connection: T3Connection
    /// The group's id, made once for this Mac.
    private let group: String
    public init(_ connection: T3Connection, group: String) { (self.connection, self.group) = (connection, group) }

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
        let look: [String: any Sendable] = ["kind": "lucide", "name": "bot", "color": "violet"]
        let bots: [String: any Sendable] = ["id": group, "name": "Bots", "icon": look]
        _ = try await connection.call(
            "t3_thread_group", ["action": "group", "threadId": thread, "group": bots], as: Done.self)
    }
}
