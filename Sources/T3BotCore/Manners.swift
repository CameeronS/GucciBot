import Foundation

/// The small judgments people make without thinking on a phone call.
public enum Manners {
    /// Whether they've stopped in the middle of a thought, so it's better to wait a little longer.
    public static func soundsUnfinished(_ text: String) -> Bool {
        guard let last = words(text).last else { return true }
        return !text.hasSuffix(".") && !text.hasSuffix("?") && !text.hasSuffix("!") || trailing.contains(last)
    }

    /// Whether it's enough to stop talking for. One or two words could be a misheard scrap of noise or
    /// echo, unless they're the kind people cut in with. An "mm-hm" only means carry on.
    public static func isCuttingIn(_ text: String) -> Bool {
        let said = words(text)
        return !said.allSatisfy(nods.contains) && (said.count >= 3 || said.contains(where: cuts.contains))
    }

    /// Whether the microphone only heard the bot itself. Echo removal isn't perfect, above all in the
    /// first second or two, so this compares what was heard with what the bot just said.
    public static func isEcho(_ text: String, of spoken: String) -> Bool {
        let heard = words(text).map(sound), said = Set(words(spoken).map(sound))
        guard !heard.isEmpty, !said.isEmpty else { return false }
        // The last word is often cut short.
        let matches = heard.filter { word in said.contains { $0 == word || word.count > 2 && $0.hasPrefix(word) } }.count
        return heard.count < 3 ? matches == heard.count : Double(matches) / Double(heard.count) >= 0.6
    }

    /// Echo comes back misspelled, so "Merritt" has to match "Marit". Short words stay as they are.
    private static func sound(_ word: String) -> String {
        let hard = word.filter { !"aeiouy'".contains($0) }.reduce(into: "") { if $0.last != $1 { $0.append($1) } }
        return hard.count < 3 ? word : hard
    }

    static func words(_ text: String) -> [String] { split(text.lowercased()) }

    /// The words the way they were written.
    static func split(_ text: String) -> [String] {
        text.replacing("’", with: "'").split { !($0.isLetter || $0.isNumber || $0 == "'") }.map(String.init)
    }

    static let nods: Set = [
        "yeah", "yep", "yes", "yup", "uh", "huh", "mm", "mhm", "hm", "hmm", "um", "ah", "oh", "okay", "ok", "right", "cool", "sure",
    ]
    static let cuts: Set = [
        "stop", "wait", "no", "nope", "hey", "hold", "hang", "enough", "quiet", "shut", "actually", "sorry", "yo", "but", "pause",
        "what", "why", "who", "how", "where", "when", "next", "skip", "repeat", "louder", "slower", "faster", "never",
        "don't", "not", "cancel", "keep",
    ]
    private static let trailing: Set = [
        "um", "uh", "and", "but", "or", "so", "because", "like", "the", "a", "an", "to", "of", "for", "with", "in", "on", "at", "from",
        "if", "when", "that's", "is", "my", "your", "i", "can", "could", "just", "then", "also",
    ]
}
