import Foundation

/// A thread on this Mac, or on a linked machine when `environment` is set.
public struct ThreadRef: Codable, Hashable, Sendable {
    public let id: String
    public let environment: String?
    public init(id: String, environment: String? = nil) { (self.id, self.environment) = (id, environment) }
}

/// Something the brain asks the app to do, written on a line of its own that is never read aloud.
/// The app sends the user's words itself, so they reach a thread as the user's and not an agent's.
public enum Order: Equatable, Sendable {
    /// `(tell THREAD)` or `(tell THREAD on MACHINE)`. Everything after the line is the message.
    case tell(ThreadRef, String)
    /// `(watch THREAD)`: say so when the thread finishes or needs an answer.
    case watch(ThreadRef)
    /// `(back)`: the user is done talking to a thread.
    case back

    struct Reply: Equatable { var speech = ""; var orders: [Order] = []; var isPassingOn = false }

    /// Separates what to say from what to do. Safe to call again as a reply grows: a line that might
    /// still become an order is held back until it's complete.
    static func read(_ text: String, final: Bool) -> Reply {
        var reply = Reply()
        var lines = text.components(separatedBy: "\n")
        if !final, let last = lines.last, last.trimmingCharacters(in: .whitespaces).hasPrefix("(") { lines.removeLast() }
        for (index, line) in lines.enumerated() {
            let trimmed = line.trimmingCharacters(in: .whitespaces)
            var said = line
            // The brain sometimes carries on speaking right after an order instead of on a new line.
            if let match = trimmed.prefixMatch(of: #/\((?:(back)|(tell|watch) (\S+)(?: on (\S+))?)\)\s*/#) {
                said = String(trimmed[match.range.upperBound...])
                if let id = match.3 {
                    let thread = ThreadRef(id: String(id), environment: match.4.map(String.init))
                    if match.2 == "tell" {
                        reply.isPassingOn = true
                        let message = ([said] + lines[(index + 1)...]).joined(separator: "\n")
                            .trimmingCharacters(in: .whitespacesAndNewlines)
                        if final, !message.isEmpty { reply.orders.append(.tell(thread, message)) }
                        break
                    }
                    reply.orders.append(.watch(thread))
                } else { reply.orders.append(.back) }
                if said.isEmpty { continue }
            }
            reply.speech += (index == 0 ? "" : "\n") + said
        }
        return reply
    }
}
