import Foundation

/// One of the user's bots: who it is, and the T3 Code thread it thinks in.
public struct Profile: Codable, Identifiable, Equatable, Sendable {
    public let id: String
    public var name: String
    /// What it's for, in the user's words. Empty means anything.
    public var job = ""
    public var voice: String
    public var model: String?
    public var thread: String?
    /// What its thread was last told about how to behave. See `Brain.lesson`.
    public var taught: String?
    /// The thread that was put in T3 Code's Bots group. After that, where it goes is up to the user.
    public var placed: String?
    /// The name and icon T3 Code last got for this bot.
    public var shown: String?
    /// Which color its own face has, so bots without an icon don't look alike.
    public var color = 0

    public init(id: String = UUID().uuidString, name: String, voice: String) {
        (self.id, self.name, self.voice) = (id, name, voice)
    }
}

/// All the user's bots, and the one they're talking to. There is always at least one.
public struct Roster: Codable, Equatable, Sendable {
    public static let colors = 6
    public private(set) var bots: [Profile]
    public private(set) var currentId: String

    public init(_ first: Profile) { (bots, currentId) = ([first], first.id) }

    public var current: Profile {
        get { self[currentId] ?? bots[0] }
        set { self[currentId] = newValue }
    }

    /// Setting a bot that's gone, or nil, does nothing.
    public subscript(id: String) -> Profile? {
        get { bots.first { $0.id == id } }
        set { if let newValue, let index = bots.firstIndex(where: { $0.id == id }) { bots[index] = newValue } }
    }

    public var others: [Profile] { bots.filter { $0.id != currentId } }

    public func named(_ name: String) -> Profile? {
        bots.first { $0.name.compare(name, options: [.caseInsensitive, .diacriticInsensitive]) == .orderedSame }
    }

    public mutating func choose(_ id: String) { if self[id] != nil { currentId = id } }

    /// Adds a bot that thinks with the same model as the current one, and looks and sounds like none of the others.
    @discardableResult
    public mutating func add(name: String, job: String = "", voice: String? = nil, voices: [String]) -> Profile {
        let free = voices.filter { voice in !bots.contains { $0.voice == voice } }
        var new = Profile(name: name, voice: voice ?? free.first ?? current.voice)
        new.job = job
        new.model = current.model
        new.color = (0..<Self.colors).first { color in !bots.contains { $0.color == color } } ?? bots.count % Self.colors
        bots.append(new)
        return new
    }

    /// The last bot always stays.
    public mutating func remove(_ id: String) {
        guard bots.count > 1 else { return }
        bots.removeAll { $0.id == id }
        if currentId == id { currentId = bots[0].id }
    }
}
