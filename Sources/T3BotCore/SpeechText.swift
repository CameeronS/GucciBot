import Foundation

/// Turns an agent's Markdown reply into sentences that sound right read aloud.
public enum SpeechText {
    static let codeNotice = "I left some code in the thread."

    /// Markdown, links and code removed from one sentence. Empty when nothing is worth saying.
    public static func clean(_ text: String) -> String {
        var s = text
        func sub(_ pattern: String, _ with: String) {
            s = s.replacingOccurrences(of: pattern, with: with, options: .regularExpression)
        }
        sub(#"!\[[^\]]*\]\([^)]*\)"#, "")
        sub(#"\[([^\]]+)\]\([^)]*\)"#, "$1")
        sub(#"<?[a-z][a-z0-9+.-]*://[^\s>)]+>?"#, "a link")
        sub(#"(?m)^\s*(#{1,6}|[-*+>]|\d+[.)])\s+"#, "")
        sub(#"[`*]+|~~|__"#, "")
        s.unicodeScalars.removeAll { $0.properties.isEmojiPresentation || $0.value == 0xFE0F }
        sub(#"\s+"#, " ")
        s = s.trimmingCharacters(in: .whitespacesAndNewlines)
        return s.contains(where: { $0.isLetter || $0.isNumber }) ? s : ""
    }

    /// A whole reply the way it was read aloud.
    static func spoken(_ reply: String) -> String {
        var feed = SentenceFeed()
        return feed.feed(reply, final: true).joined(separator: " ")
    }

    /// Replaces code blocks with a short notice. A block still being written hides the rest, so
    /// the result only ever grows as the reply does.
    static func withoutCode(_ text: String) -> String {
        let parts = text.components(separatedBy: "```")
        var out = ""
        for (i, part) in parts.enumerated() {
            if i.isMultiple(of: 2) { out += part } else if i < parts.count - 1 { out += "\n\(codeNotice)\n" }
        }
        return out
    }
}

/// Takes the whole reply so far, each time it grows, and gives back only the new full sentences.
public struct SentenceFeed {
    private var consumed = 0
    private static let abbreviations: Set<String> = ["e.g.", "i.e.", "vs.", "etc.", "mr.", "ms.", "dr.", "no."]

    public init() {}

    public mutating func feed(_ fullText: String, final: Bool = false) -> [String] {
        let chars = Array(SpeechText.withoutCode(fullText))
        guard consumed < chars.count else { return [] }
        var out: [String] = []
        var start = consumed
        var i = start
        while i < chars.count {
            let c = chars[i]
            var end: Int?
            if c.isNewline {
                end = i + 1
            } else if ".!?".contains(c) {
                var j = i + 1
                while j < chars.count, "\"')*_”’".contains(chars[j]) { j += 1 }
                // Wait for the space: "3." may still become "3.5".
                if j < chars.count, chars[j].isWhitespace, !Self.isFalseStop(chars[start...i]) { end = j }
            }
            if let end {
                out.append(String(chars[start..<end]))
                start = end
                i = end
            } else {
                i += 1
            }
        }
        if final, start < chars.count {
            out.append(String(chars[start...]))
            start = chars.count
        }
        consumed = start
        return out.map(SpeechText.clean).filter { !$0.isEmpty }
    }

    private static func isFalseStop(_ sentence: ArraySlice<Character>) -> Bool {
        let last = String(sentence).split(whereSeparator: \.isWhitespace).last.map { $0.lowercased() } ?? ""
        return abbreviations.contains(last) || last.dropLast().allSatisfy(\.isNumber) && sentence.count <= 5
    }
}
