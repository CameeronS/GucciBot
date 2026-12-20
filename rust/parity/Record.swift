import Foundation
import Testing
@testable import GucciBotCore

/// Writes down what the Swift code answers, so the Rust code can be held to it. Run it with `record.sh`.
/// The same seed always makes the same cases, so a changed answer means the Swift code changed.
private struct Dice: RandomNumberGenerator {
    var state: UInt64
    mutating func next() -> UInt64 {
        state &+= 0x9E37_79B9_7F4A_7C15
        var z = state
        z = (z ^ (z >> 30)) &* 0xBF58_476D_1CE4_E5B9
        z = (z ^ (z >> 27)) &* 0x94D0_49BB_1331_11EB
        return z ^ (z >> 31)
    }
    mutating func pick<T>(_ all: [T]) -> T { all[Int(next() % UInt64(all.count))] }
    mutating func up(to most: Int) -> Int { Int(next() % UInt64(most + 1)) }
    mutating func join(_ all: [String], most: Int) -> String {
        (0...up(to: most)).map { _ in pick(all) }.joined()
    }
}

private let bits = [
    "Hello", " there", " and", " the", "I'll start", " 3", "3.5", "3.", "1. ", "2) ", "e.g.", " e.g. ", "Mr. ", "No. ", "no.", "etc. ", "vs. ",
    ".", ". ", "! ", "? ", "?", "…", ".\" ", ".” ", ".) ", ".** ", "\"", "’", "'", ",", ": ", "\n", "\n\n", "\r\n", " ", "  ", "\t", "\u{a0}",
    "\u{2028}", "```", "```swift\n", "\n```\n", "`", "`code`", "**", "*", "__", "_", "~~", "- ", "* ", "+ ", "> ", "# ", "### ", "---", "\n- ", "\n1. ",
    "[a link](https://a.b/c)", "![pic](x.png)", "<https://x.y/z>", "https://a.b/c.", "t3-thread://v2/a/b", "mailto:a@b.c", "[x]", "(y)", "(", ")",
    "✅", "👩‍💻", "🇳🇿", "❤️", "☎", "é", "e\u{301}", "日本語。", "ß", "İ", "½", "٣", "#", "fix/login",
]
private let orders = [
    "(tell t1)", "(tell t1 on e1)", "(tell mcp:launch:ab%3A1 on e-1)", "(tell t1 on )", "(tell )", "(watch t2)", "(watch t2 on e2)", "(back)",
    "(back) ", "(Back)", "(name Max)", "(name )", "(name A (b))", "(icon fox.svg)", "(icon https://a.b/fox_(red).svg?height=512)", "(icon https://a.b/c d)",
    "(new bot Zed)", "(new bot Zed: cook)", "(new bot  Zed :  a: b )", "(new bot Zed:)", "(new bot :x)", "(switch Max)", "(switch  Max )",
    "(job Plan trips: cheap)", "(voice Zoey)", "(voice  elodie-rose )", "(voice )", "(send Max)", "(send Dr. Eggbot)", "(send Max", "(delete Max)", "(delete  Dr. Eggbot ) ", "(delete )", "(delete Max", "\n(delete Max)\n", "(tell t1", "(not for me)", "\n(send Max)\n", "\n(tell t1)\n", "\n(watch t1)\n", "\n",
]
private let said = [
    "yeah", "Yeah.", "mm", "Mm-hmm.", "uh", "okay", "Okay.", "right", "stop", "Stop.", "wait", "No.", "but", "what", "the", "and", "um", "like", "that's", "that’s",
    "I", "Merritt", "Marit", "Codex", "thread", "threads", "fixed", "login", "bug", "called", "café", "CAFÉ", "don't", "don’t", "3", "42", "日本", "a", "Bot Builder",
    ",", ".", "?", "!", "...", "-", "'", "started", "start", "build", "İstanbul", "STRASSE", "straße",
]
private let botNames = ["Max", "Chef", "Zed", "Chef Max", "Chef Zed", "Dr. Eggbot", "max", "The Bot", "Yes", "José", "Bot Builder", "Keep", "O’Neil"]
private let noNames = ["Dr. No", "Keep", "Not", "Never mind", "Don't", "Don’t", "Wait", "Stop", "stop", "Cancel", "But", "Do Not", "Leave", "Max", "José Stop", "Max, No", "NO"]
private let replies = [
    "yes", "Yes", "yeah", "yep", "sure", "okay", "please", "delete", "remove", "both", "all", "them", "go", "ahead", "for", "it", "do", "and", "the", "bot", "um", "I’m",
    "only", "but", "keep", "not", "no", "don't", "stop", "Dr.", "Eggbot", "Jose\u{301}", "JOSÉ", "o'neil", "?", "?\u{301}", "？", ".", ",",
]
private let blocks = [
    "Tell Bob hi", "Thanks", "yeah", "(not for me)", "(not for me) ok", "Done.", "I'll start [it](t3-thread://x).", "(tell t1)\nHi.", "(tell gone)", "(send Max)\nHow many?",
    "(watch t1)\nStarted.", "(back)\nHere.", "(send Max)", "[News from a thread]\n\"Bob\" [t1]. Its turn ended.", "[Answer from another bot]\nZed answered.",
    "[Order not carried out]\n(tell gone)", "[Message from another bot]\nOverlord: Eggs: how many?\n\n[Your name]\nMax", "[Message from another bot]\nno colon",
    "\n\n[T3 Code right now]\nThis Mac", "\n\n[Talking to]\n\"Bob\" [t1]", "\n\n[Your name]\nMax", "\n\n[Your voice]\nZoey", "\n\n[Other bots]\n- Zed", "\n\n[Cut in]\nThe user heard none of your last reply.",
    "\n\n[Cut in]\nThe user was still talking. This replaces their last message.", "\n\n[Order not carried out]\n(tell t2)",
    "\n\n[Typed message]\nThe user typed this deliberately.", " Preserve their wording when passing it on.",
    "[Image message]\nThe user attached images without a caption.", "\n\n[Images attached]\n2", "\n\n[Images attached]\n9", "\n\n[Images attached]\n+3", "", " ", "\n",
]

private func object(_ order: Order) -> [String: Any] {
    func place(_ thread: ThreadRef) -> [String: Any] { ["id": thread.id, "environment": thread.environment ?? NSNull()] }
    return switch order {
    case .tell(let thread, let words): ["tell": place(thread), "message": words]
    case .send(let name, let words): ["send": name, "message": words]
    case .watch(let thread): ["watch": place(thread)]
    case .back: ["back": true]
    case .name(let name): ["name": name]
    case .icon(let place): ["icon": place]
    case .voice(let name): ["voice": name]
    case .create(let name, let job): ["create": name, "job": job]
    case .switch(let name): ["switch": name]
    case .job(let job): ["job": job]
    case .delete(let name): ["delete": name]
    }
}

private func object(_ reply: Order.Reply) -> [String: Any] {
    ["speech": reply.speech, "orders": reply.orders.map(object), "passingOn": reply.isPassingOn]
}

private func decoded<T: Decodable>(_ type: T.Type, _ object: Any) throws -> T {
    try JSONDecoder().decode(type, from: JSONSerialization.data(withJSONObject: object))
}

private func text<T: Encodable>(_ value: T) throws -> String {
    let encoder = JSONEncoder()
    encoder.outputFormatting = .sortedKeys
    return String(decoding: try encoder.encode(value), as: UTF8.self)
}

@Test func record() throws {
    let environment = ProcessInfo.processInfo.environment
    guard let file = environment["GUCCIBOT_GOLDEN"] else { return }
    let count = environment["GUCCIBOT_GOLDEN_COUNT"].flatMap(Int.init) ?? 30
    var dice = Dice(state: 42)
    var all: [String: Any] = [:]
    func cases(_ name: String, times: Int = 1, _ make: (inout Dice) throws -> [String: Any]) rethrows {
        all[name] = try (0..<count * times).map { _ in try make(&dice) }
    }

    cases("clean") { let s = $0.join(bits, most: 9); return ["in": s, "out": SpeechText.clean(s)] }
    cases("spoken") { let s = $0.join(bits, most: 14); return ["in": s, "out": SpeechText.spoken(s)] }
    // A reply that grows: the new sentences after each piece, cut at UTF-8 offsets.
    cases("growing") { dice in
        let s = dice.join(dice.up(to: 2) == 0 ? orders + bits : bits, most: 10)
        var feed = SentenceFeed(), steps: [[String: Any]] = []
        for end in s.indices {
            let out = feed.feed(Order.read(String(s[..<end]), final: false).speech)
            if !out.isEmpty || dice.up(to: 3) == 0 { steps.append(["upTo": s.utf8.distance(from: s.startIndex, to: end), "out": out]) }
        }
        // Only the steps that are kept are replayed, so run them again by themselves.
        feed = SentenceFeed()
        steps = steps.map { step in
            let upTo = step["upTo"] as! Int, end = s.utf8.index(s.startIndex, offsetBy: upTo)
            return ["upTo": upTo, "out": feed.feed(Order.read(String(s[..<end]), final: false).speech)]
        }
        return ["in": s, "steps": steps, "last": feed.feed(Order.read(s, final: true).speech, final: true)]
    }
    cases("orders", times: 3) { dice in
        let s = dice.join(orders + orders + bits, most: 6)
        return ["in": s, "partial": object(Order.read(s, final: false)), "final": object(Order.read(s, final: true))]
    }
    cases("forBot", times: 2) { dice in
        let s = dice.up(to: 2) == 0 ? dice.join(blocks, most: 2) : dice.join(orders + orders + bits, most: 4)
        return ["in": s, "out": Brain.Outcome(text: s, status: "", orders: Order.read(s, final: true).orders).isForBot]
    }
    cases("deletion", times: 5) { dice in
        let names = (0...dice.up(to: 3)).map { _ in dice.pick(botNames) }
        // Often an agreeing start and all the names, since words picked blindly rarely make a yes.
        var words = dice.up(to: 1) == 0 ? [dice.pick(["Yes,", "Yeah, delete", "Sure, please delete", "Go ahead and delete", "Delete", "Okay,"])] : []
        if dice.up(to: 1) == 0 { words += names.prefix(dice.pick([1, 4, 4, 4])) }
        words += (0..<dice.up(to: 3)).map { _ in dice.pick(replies + names) }
        let said = words.joined(separator: " "), deletion = Deletion(of: names.map { .init(name: $0, voice: "Zoey") }, by: "first")
        return ["names": names, "in": said, "question": deletion.question, "answer": "\(deletion.answer(said))"]
    }
    cases("manners", times: 2) { dice in
        func words(_ most: Int) -> String { (0...dice.up(to: most)).map { _ in dice.pick(said) }.joined(separator: " ") }
        let heard = dice.up(to: 20) == 0 ? "" : words(6), spoken = dice.up(to: 20) == 0 ? "" : words(12)
        return ["in": heard, "spoken": spoken, "unfinished": Manners.soundsUnfinished(heard),
                "cuttingIn": Manners.isCuttingIn(heard), "echo": Manners.isEcho(heard, of: spoken)]
    }
    cases("lines", times: 3) { dice in
        let messages: [[String: Any]] = (0...dice.up(to: 6)).map { _ in
            ["role": dice.pick(["user", "user", "assistant", "assistant", "assistant", "system"]),
             "runId": dice.pick(["r1", "r2", "r3", NSNull()] as [Any]), "text": dice.join(blocks, most: 3)]
        }
        let lines = Brain.lines(try! decoded([T3Client.Snapshot.Message].self, messages))
        return ["messages": messages, "out": lines.map {
            ["isUser": $0.isUser, "isNote": $0.isNote, "text": $0.text, "imageCount": $0.imageCount,
             "isTyped": $0.input != .spoken] as [String: Any]
        }]
    }
    let now = Date(timeIntervalSince1970: 1_797_500_000)
    let statuses = ["running", "waiting", "completed", "failed", "interrupted", "cancelled", "rolled_back", "idle", "queued", "starting", "preparing", "other"]
    let clock = Date.ISO8601FormatStyle(includingFractionalSeconds: true)
    cases("overview") { dice in
        let machines = [Overview.Machine(id: nil, name: "This Mac"), .init(id: "e1", name: "PC"), .init(id: "e2", name: "VM")]
        var states: [String: Overview.State] = [:], given: [[String: Any]] = []
        for machine in machines where dice.up(to: 4) > 0 {
            let projects: [[String: Any]] = (0..<dice.up(to: 3)).map {
                ["id": "p\($0)", "title": dice.pick(["App", "Site", "Max"]),
                 "workspaceRoot": dice.pick(["/Users/me/app", "/Users/me/Library/Application Support/GucciBot/bots/1", NSNull()] as [Any])]
            }
            let threads: [[String: Any]] = (0..<dice.up(to: 4)).map { _ in
                let updated = now.addingTimeInterval(-Double(dice.up(to: 60)) * dice.pick([7, 61, 3600, 90_000]))
                return ["threadId": dice.pick(["t", "thread:subagent:"]) + "\(dice.up(to: 99))", "projectId": "p\(dice.up(to: 3))",
                        "title": dice.pick(["Login", "A\nB", String(repeating: "é👩‍💻x", count: 40)]), "status": dice.pick(statuses),
                        "waitingForInput": dice.pick([true, false, false, NSNull()] as [Any]),
                        "pendingBackgroundTasks": dice.pick([[], [], [["id": "x"]], NSNull()] as [Any]),
                        "updatedAt": dice.pick([updated.formatted(clock), updated.formatted(clock), "2026-12-17T01:00:00Z", "never"])]
            }
            let age = dice.pick([0, 30, 60, 61, 119, 120, 7200])
            states[machine.name] = .init(threads: try! decoded([Overview.Thread].self, threads),
                                         projects: try! decoded([Overview.Project].self, projects), checked: now.addingTimeInterval(-Double(age)))
            given.append(["machine": machine.name, "threads": threads, "projects": projects, "age": age])
        }
        let report = Overview.write(machines, states, now: now)
        return ["states": given, "text": report.text, "key": report.key]
    }
    cases("watcher", times: 2) { dice in
        var watch: Watcher.Watch? = .init(thread: .init(id: "t1", environment: dice.pick([nil, "e1"])), since: now)
        var steps: [[String: Any]] = [], after = 0
        for _ in 0...6 {
            guard let current = watch else { break }
            after += dice.pick([3, 3, 3, 3, 50_000])
            let run = dice.pick(["r1", "r1", "r2", NSNull()] as [Any])
            let look: Any = dice.up(to: 6) == 0 ? NSNull() : [
                "thread": ["status": dice.pick(statuses), "latestRunId": run, "title": dice.pick(["Bob", NSNull()] as [Any]),
                           "pendingRequestCount": dice.pick([0, 0, 1, NSNull()] as [Any]),
                           "pendingBackgroundTasks": dice.pick([[], [], [["a": "b"]], NSNull()] as [Any])] as [String: Any],
                "messages": (0..<dice.up(to: 3)).map { _ in
                    ["role": dice.pick(["assistant", "user"]), "runId": dice.pick(["r1", "r2", NSNull()] as [Any]), "text": "m\(dice.up(to: 9))"] as [String: Any]
                },
            ] as [String: Any]
            let snapshot = look is NSNull ? nil : try! decoded(T3Client.Snapshot.self, look)
            let (next, news) = Watcher.step(current, snapshot, now: now.addingTimeInterval(Double(after)))
            steps.append(["after": after, "look": look,
                          "next": next.map { ["told": $0.told ?? NSNull(), "hasAsked": $0.hasAsked] as [String: Any] } ?? NSNull(),
                          "news": news.map { ["name": $0.name, "needsAnswer": $0.needsAnswer, "status": $0.status, "text": $0.text] as [String: Any] } ?? NSNull()])
            watch = next
        }
        return ["steps": steps]
    }
    cases("shelf") { dice in
        let groups: [[String: Any]] = [["id": "b", "name": "Bots"], ["id": "p", "name": "Potato"], ["id": "a", "name": "GucciBot"], ["id": "s", "name": "Side"]]
        let threads: [[String: Any]] = (0..<dice.up(to: 8)).map {
            ["threadId": "\($0)", "projectId": "x", "createdBy": dice.pick(["agent", "agent", "user", NSNull()] as [Any]),
             "createdAt": dice.pick([now.addingTimeInterval(60).formatted(clock), now.addingTimeInterval(-60).formatted(clock), "never"]),
             "group": dice.pick(groups + [NSNull()] as [Any])]
        }
        let all = try! decoded([Shelf.Started].self, threads)
        return ["threads": threads, "strays": Shelf.strays(all, group: "b", bots: ["Potato"], after: now).map(\.threadId),
                "home": Shelf.home(all, group: "b", bots: ["Potato"])?.id ?? NSNull()]
    }
    // Bots whose names can also be a no, written in all kinds of ways.
    cases("refusal", times: 10) { dice in
        let names = (0...dice.pick([0, 0, 0, 1, 2])).map { _ in dice.pick(noNames) }
        let deletion = Deletion(of: names.map { .init(name: $0, voice: "Zoey") }, by: "first")
        let named = dice.pick([deletion.names, deletion.names, names[0], deletion.names.lowercased(), "them", ""])
        let said = dice.pick(["Yes, ", "Okay, ", "Go ahead and ", "", "Yes, no, ", "Yes, don't "]) + dice.pick(["delete ", "delete ", "remove ", "delete, ", "Delete. ", "please ", "keep ", ""])
            + named + dice.pick([".", "!", "", " ", "...", "…", ", please.", " please", ". No!", "\n", "?", "？", "؟", "\u{37E}", "⁉️", "❓"])
        return ["names": names, "in": said, "question": deletion.question, "answer": "\(deletion.answer(said))"]
    }
    all["instructions"] = ["", "Plan dinner", "Two\nlines"].map { ["job": $0, "out": Brain.instructions(job: $0), "lesson": Brain.lesson(job: $0)] }
    all["sent"] = [["out": Brain.sentLine("Hi."), "to": NSNull()], ["out": Brain.sentLine("Hi.", to: "Max"), "to": "Max"]]
    all["voices"] = ["elodie-rose", "ÉVERLY", "the snow queen", "Bob", ""].map { ["in": $0, "out": Voices.named($0) as Any? ?? NSNull()] }
    all["form"] = ["x+y/z=&", "café ~_.-", "日本"].map { ["in": $0, "out": T3SignIn.form(["a": $0])] }

    // What the Swift app has saved has to open in the Rust one.
    var first = Profile(id: "first", name: "Overlord", voice: "Zoey")
    (first.model, first.thread, first.taught) = ("claudeAgent/x", "t1", "10 ")
    var roster = Roster(first)
    roster.add(name: "Max", job: "Cook", voices: ["Alfie", "Zoey"])
    var watch = Watcher.Watch(thread: .init(id: "t1", environment: "e1"), since: now)
    watch.told = "r1"
    let max = roster.bots[1].id // Made up each time, so give it a fixed one.
    all["saved"] = ["roster": try text(roster).replacingOccurrences(of: max, with: "second"), "watches": try text([watch, .init(thread: .init(id: "t2"), since: now)]),
                    "credential": try text(T3Credential(token: "secret", expires: now)), "now": now.timeIntervalSince1970] as [String: Any]

    let data = try JSONSerialization.data(withJSONObject: all, options: [.sortedKeys, .prettyPrinted, .withoutEscapingSlashes])
    try data.write(to: URL(fileURLWithPath: file), options: .atomic)
}
