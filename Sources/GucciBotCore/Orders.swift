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
    /// `(tell THREAD)` or `(tell THREAD on MACHINE)`. Everything after the line is the message. The brain
    /// sometimes leaves it out, and then the app says it couldn't send it.
    case tell(ThreadRef, String)
    /// `(send NAME)`: pass something on to another of the user's bots. Everything up to the next such
    /// line, or one that deletes, is the message, which may be empty like a tell's.
    case send(to: String, String)
    /// `(watch THREAD)`: say so when the thread finishes or needs an answer.
    case watch(ThreadRef)
    /// `(back)`: the user is done talking to a thread.
    case back
    /// `(name NEW NAME)`: what the bot is called from now on.
    case name(String)
    /// `(icon ADDRESS)`: the web address or file name of a picture to use as the bot's icon.
    case icon(String)
    /// `(voice NAME)`: which of the voices in `Voices` the bot speaks with from now on.
    case voice(String)
    /// `(new bot NAME: JOB)`: make another bot. The job may be left out.
    case create(name: String, job: String)
    /// `(switch NAME)`: put the user through to another of their bots.
    case `switch`(String)
    /// `(job JOB)`: what this bot is for from now on.
    case job(String)
    /// `(delete NAME)`: delete another of the user's bots, once they say yes to the app. See `Deletion`.
    case delete(String)

    struct Reply: Equatable { var speech = ""; var orders: [Order] = []; var isPassingOn = false }

    /// Separates what to say from what to do. Safe to call again as a reply grows: a line that might
    /// still become an order is held back until it's complete.
    static func read(_ text: String, final: Bool) -> Reply {
        var reply = Reply()
        var lines = text.components(separatedBy: "\n")
        if !final, let last = lines.last, last.trimmingCharacters(in: .whitespaces).hasPrefix("(") { lines.removeLast() }
        var next = 0
        for (index, line) in lines.enumerated() where index >= next {
            let trimmed = line.trimmingCharacters(in: .whitespaces)
            var said = line
            // The brain sometimes carries on speaking right after an order instead of on a new line.
            if let match = trimmed.prefixMatch(
                of: #/\((?:(back)|(tell|watch) (\S+)(?: on (\S+))?|name ([^()\n]+)|icon (https:\S+|[^()\n]+)|new bot ([^():\n]+)(?::([^()\n]*))?|switch ([^()\n]+)|job ([^()\n]+)|send ([^()\n]+)|voice ([^()\n]+)|delete ([^()\n]+))\)\s*/#) {
                said = String(trimmed[match.range.upperBound...])
                if let id = match.3 {
                    let thread = ThreadRef(id: String(id), environment: match.4.map(String.init))
                    if match.2 == "tell" {
                        reply.isPassingOn = true
                        let message = ([said] + lines[(index + 1)...]).joined(separator: "\n")
                            .trimmingCharacters(in: .whitespacesAndNewlines)
                        if final { reply.orders.append(.tell(thread, message)) }
                        break
                    }
                    reply.orders.append(.watch(thread))
                } else if let name = match.11 {
                    reply.isPassingOn = true
                    next = lines[(index + 1)...].firstIndex { line in
                        ["(send ", "(delete "].contains { line.trimmingCharacters(in: .whitespaces).hasPrefix($0) }
                    } ?? lines.count
                    let message = ([said] + lines[(index + 1)..<next]).joined(separator: "\n")
                        .trimmingCharacters(in: .whitespacesAndNewlines)
                    if final { reply.orders.append(.send(to: name.trimmingCharacters(in: .whitespaces), message)) }
                    continue
                } else if let name = match.5 {
                    reply.orders.append(.name(String(name)))
                } else if let place = match.6 {
                    reply.orders.append(.icon(String(place)))
                } else if let name = match.7 {
                    reply.orders.append(.create(
                        name: name.trimmingCharacters(in: .whitespaces),
                        job: (match.8 ?? "").trimmingCharacters(in: .whitespaces)))
                } else if let name = match.9 {
                    reply.orders.append(.switch(name.trimmingCharacters(in: .whitespaces)))
                } else if let job = match.10 {
                    reply.orders.append(.job(job.trimmingCharacters(in: .whitespaces)))
                } else if let name = match.12 {
                    reply.orders.append(.voice(name.trimmingCharacters(in: .whitespaces)))
                } else if let name = match.13 {
                    reply.orders.append(.delete(name.trimmingCharacters(in: .whitespaces)))
                } else { reply.orders.append(.back) }
                if said.isEmpty { continue }
            }
            reply.speech += (reply.speech.isEmpty ? "" : "\n") + said
        }
        return reply
    }
}
