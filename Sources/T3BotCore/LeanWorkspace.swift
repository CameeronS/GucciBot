import Foundation

/// The folder the brain lives in, set up so it wakes quickly. Claude loads every plugin and connector
/// each time it wakes, which more than doubled the wait, and a voice bot only needs T3 Code's own tools.
public enum LeanWorkspace {
    public static func prepare(_ folder: URL, home: URL = URL(fileURLWithPath: NSHomeDirectory())) throws {
        struct Settings: Decodable { let enabledPlugins: [String: Anything]? }
        struct Servers: Decodable { let mcpServers: [String: Anything]? }
        func read<T: Decodable>(_ path: String, _ type: T.Type) -> T? {
            (try? Data(contentsOf: home.appending(path: path))).flatMap { try? JSONDecoder().decode(type, from: $0) }
        }
        // Only the names are read. Both files may hold secrets.
        let plugins = read(".claude/settings.json", Settings.self)?.enabledPlugins?.keys.sorted() ?? []
        let servers = read(".claude.json", Servers.self)?.mcpServers?.keys.sorted() ?? []
        let settings: [String: Any] = [
            "disableClaudeAiConnectors": true,
            "env": ["ENABLE_CLAUDEAI_MCP_SERVERS": "false"],
            "enabledPlugins": Dictionary(uniqueKeysWithValues: plugins.map { ($0, false) }),
            "deniedMcpServers": servers.map { ["serverName": $0] },
        ]
        let data = try JSONSerialization.data(withJSONObject: settings, options: [.prettyPrinted, .sortedKeys])
        let file = folder.appending(path: ".claude/settings.json")
        guard (try? Data(contentsOf: file)) != data else { return }
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try data.write(to: file, options: .atomic)
    }

    private struct Anything: Decodable { init(from decoder: Decoder) {} }
}
