import Foundation

/// Bots the user wants deleted. The app asks them itself, and only their own yes to that question counts,
/// so neither a bot nor a message between bots can delete anything.
public struct Deletion: Sendable {
    public enum Answer { case yes, unclear, other }

    /// The bot that was asked to do it.
    public let speaker: String
    public let bots: [Profile]

    public init(of bots: [Profile], by speaker: String) { (self.bots, self.speaker) = (bots, speaker) }

    public var names: String {
        bots.map(\.name).formatted(.list(type: .and).locale(Locale(identifier: "en_US")))
    }

    /// The question comes last, so a quick yes doesn't come while the bot is still talking.
    public var question: [String] { ["That can't be undone.", "Should I delete \(names)?"] }

    /// What the user's next words mean. Only words known to agree make a yes, so "yes, but keep Max" doesn't.
    public func answer(_ text: String) -> Answer {
        let said = Set(Manners.words(text)), names = bots.map { Set(Manners.words($0.name)).subtracting(Self.agreeing) }
        let named = said.subtracting(Self.agreeing)
        guard !said.isEmpty, !text.contains("?"), named.isSubset(of: names.reduce([]) { $0.union($1) }) else { return .other }
        if said.contains("both"), bots.count != 2 { return .other }
        if !named.isEmpty, bots.count > 1 {
            // "Yes, delete Max" says nothing about the others, and may not mean Max's namesake Chef Max.
            let areAllNamed = names.allSatisfy { !$0.isEmpty && $0.isSubset(of: named) }
            let areAlike = names.indices.contains { one in names.indices.contains { $0 != one && names[one].isSubset(of: names[$0]) } }
            if !areAllNamed || areAlike { return .other }
        }
        let isAgreeing = !said.isDisjoint(with: ["yeah", "yep", "yup", "sure", "okay", "ok"]), isAsking = !said.isDisjoint(with: Self.asking)
        let isGoAhead = [["go", "ahead"], ["go", "for", "it"], ["do", "it"]].contains { said.isSuperset(of: $0) }
        // Noise often comes through as "yeah", so that alone isn't enough.
        return said.contains("yes") || isGoAhead || isAgreeing && isAsking ? .yes : .unclear
    }

    private static let asking: Set = ["delete", "remove", "please", "definitely", "absolutely"]
    private static let agreeing = Manners.nods.union(asking).union([
        "go", "ahead", "do", "for", "it", "that", "them", "both", "all", "of", "the", "bot", "bots", "and", "now", "i'm", "correct", "thanks", "thank", "you",
    ])
}
