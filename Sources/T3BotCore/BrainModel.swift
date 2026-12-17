import Foundation

/// One model from a provider that is set up in T3 Code.
public struct BrainModel: Identifiable, Hashable, Sendable {
    public let provider: String
    public let providerName: String
    public let slug: String
    public let name: String
    public let isLegacy: Bool
    /// The setting that makes it think least, so it answers fastest.
    public let fastOption: String?

    public var id: String { "\(provider)/\(slug)" }

    var arguments: [String] {
        ["--provider", provider, "--model", slug] + (fastOption.map { ["--option", $0] } ?? [])
    }

    /// Reads the provider list T3 Code keeps on disk. The t3 command has no way to list providers
    /// yet, and these files are T3 Code's own, so anything unexpected in them is skipped.
    public static func available(
        in folder: URL = URL(fileURLWithPath: ProcessInfo.processInfo.environment["T3CODE_HOME"]
            ?? NSHomeDirectory() + "/.t3").appending(path: "caches")
    ) -> [BrainModel] {
        let files = (try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)) ?? []
        return files.filter { $0.pathExtension == "json" }
            .sorted { $0.lastPathComponent < $1.lastPathComponent }
            .compactMap { try? JSONDecoder().decode(Provider.self, from: Data(contentsOf: $0)) }
            .filter { $0.enabled && $0.installed && $0.status == "ready" }
            .flatMap { provider in
                provider.models.map { model in
                    BrainModel(
                        provider: provider.instanceId, providerName: provider.displayName ?? provider.instanceId,
                        slug: model.slug, name: model.name ?? model.slug, isLegacy: model.isLegacy ?? false,
                        fastOption: model.fastOption)
                }
            }
    }

    /// Sonnet was the quickest in testing. Otherwise take the first current model.
    public static func preferred(from models: [BrainModel], saved: String?) -> BrainModel? {
        models.first { $0.id == saved }
            ?? models.first { $0.slug == "claude-sonnet-5-5" && $0.provider == "claudeAgent" }
            ?? models.first { !$0.isLegacy } ?? models.first
    }

    private struct Provider: Decodable {
        let instanceId: String
        let displayName: String?
        let enabled: Bool
        let installed: Bool
        let status: String
        let models: [Model]
    }

    private struct Model: Decodable {
        struct Capabilities: Decodable { let optionDescriptors: [Descriptor]? }
        struct Descriptor: Decodable {
            struct Choice: Decodable { let id: String }
            let id: String
            let options: [Choice]?
        }
        let slug: String
        let name: String?
        let isLegacy: Bool?
        let capabilities: Capabilities?

        var fastOption: String? {
            capabilities?.optionDescriptors?.first { descriptor in
                ["effort", "reasoningEffort", "thought_level"].contains(descriptor.id)
                    && descriptor.options?.contains { $0.id == "low" } == true
            }.map { "\($0.id)=low" }
        }
    }
}
