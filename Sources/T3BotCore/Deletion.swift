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
        let isQuestion = text.unicodeScalars.contains(where: Self.questionMarks.contains)
        guard !said.isEmpty, !isQuestion, named.isSubset(of: names.reduce([]) { $0.union($1) }) else { return .other }
        if said.contains("both"), bots.count != 2 { return .other }
        if !said.isDisjoint(with: Self.refusing) {
            // It's part of a name, or that word wouldn't have come this far. But it may still be a no.
            if !isNaming(text) { return .other }
            if !isWrittenOut(text) { return .unclear }
        }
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

    /// Whether the words that could be a no are only in "delete" with all the names right after it.
    private func isNaming(_ text: String) -> Bool {
        let said = Manners.words(text), all = Manners.words(names)
        guard let delete = said.indices.first(where: {
            ["delete", "remove"].contains(said[$0]) && said[($0 + 1)...].starts(with: all)
        }) else { return false }
        return (said[...delete] + said[(delete + 1 + all.count)...]).allSatisfy { !Self.refusing.contains($0) }
    }

    /// Whether it ends with the names just like the question has them. "Yes, delete Stop." does, but "Yes,
    /// delete, stop." may be someone who changed their mind. So may any name written like an ordinary word.
    private func isWrittenOut(_ text: String) -> Bool {
        let end = CharacterSet.whitespacesAndNewlines.union(.init(charactersIn: ".!"))
        let text = text.replacing("’", with: "'").trimmingCharacters(in: end), names = names.replacing("’", with: "'")
        return !Manners.split(names).contains(where: Self.refusing.contains)
            && (text.hasSuffix("delete \(names)") || text.hasSuffix("remove \(names)"))
    }

    /// Also those of other scripts, and the ones that are pictures.
    private static let questionMarks = Set("?？؟\u{37E}¿⸮՞፧﹖⁇⁈⁉‽❓❔".unicodeScalars)
    /// Words that could mean no, or not all of it, when they aren't a name.
    private static let refusing = Manners.cuts.union([
        "nah", "can't", "won't", "dont", "leave", "save", "spare", "abort", "quit", "undo", "except", "only", "just", "without",
        "instead", "later", "maybe", "if", "unless", "until", "nothing", "none", "forget",
    ])
    private static let asking: Set = ["delete", "remove", "please", "definitely", "absolutely"]
    private static let agreeing = Manners.nods.union(asking).union([
        "go", "ahead", "do", "for", "it", "that", "them", "both", "all", "of", "the", "bot", "bots", "and", "now", "i'm", "correct", "thanks", "thank", "you",
    ])
}
