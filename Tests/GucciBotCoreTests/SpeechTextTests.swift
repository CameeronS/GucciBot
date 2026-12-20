import Foundation
import Testing
@testable import GucciBotCore

@Test func linksAndFormattingAreNotSpoken() {
    #expect(SpeechText.clean("Started [bench one](t3-thread://v2/abc/mcp:123).") == "Started bench one.")
    #expect(SpeechText.clean("- **Try** `fix/login` at https://a.b/c now ✅") == "Try fix/login at a link now")
    #expect(SpeechText.clean("---").isEmpty)
}

@Test func sentencesArriveOnceAsTheReplyGrows() {
    var feed = SentenceFeed()
    #expect(feed.feed("I'll start").isEmpty)
    #expect(feed.feed("I'll start that. Version 3.") == ["I'll start that."])
    #expect(feed.feed("I'll start that. Version 3.5 is out, e.g. today.") == [])
    #expect(feed.feed("I'll start that. Version 3.5 is out, e.g. today.", final: true) == ["Version 3.5 is out, e.g. today."])
    #expect(feed.feed("I'll start that. Version 3.5 is out, e.g. today.", final: true).isEmpty)
}

@Test func codeBlocksBecomeANotice() {
    var feed = SentenceFeed()
    #expect(feed.feed("Here it is.\n```swift\nlet a = 1. \n") == ["Here it is."])
    #expect(feed.feed("Here it is.\n```swift\nlet a = 1. \n```\nDone.", final: true) == [SpeechText.codeNotice, "Done."])
}

@Test func onlyReadyProvidersAreOffered() throws {
    let dir = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: dir) }
    func provider(_ id: String, _ enabled: Bool) -> String {
        """
        {"instanceId":"\(id)","displayName":"X","enabled":\(enabled),"installed":true,"status":"ready","models":[{"slug":"m",
        "capabilities":{"optionDescriptors":[{"id":"thinking","type":"boolean"},{"id":"effort","options":[{"id":"low"}]}]}}]}
        """
    }
    try provider("on", true).write(to: dir.appending(path: "on.json"), atomically: true, encoding: .utf8)
    try provider("off", false).write(to: dir.appending(path: "off.json"), atomically: true, encoding: .utf8)
    try "{}".write(to: dir.appending(path: "other.json"), atomically: true, encoding: .utf8)
    let models = BrainModel.available(in: dir)
    #expect(models.map(\.id) == ["on/m"])
    #expect(models[0].arguments == ["--provider", "on", "--model", "m", "--option", "effort=low"])
}

@Test func historyReadsAsOneLinePerTurn() throws {
    func message(_ role: String, _ text: String) throws -> T3Client.Snapshot.Message {
        let data = try JSONSerialization.data(withJSONObject: ["role": role, "text": text, "runId": "r"])
        return try JSONDecoder().decode(T3Client.Snapshot.Message.self, from: data)
    }
    let lines = Brain.lines([
        try message("user", "Start it"), try message("assistant", "I'll start [it](t3-thread://x)."),
        try message("assistant", "Done."), try message("user", "Thanks"),
        try message("user", "And now the weather"), try message("assistant", Brain.notForMe),
    ])
    #expect(lines.map(\.text) == ["Start it", "I'll start it. Done.", "Thanks"])
    #expect(lines.map(\.isUser) == [true, false, true])
}

@Test func overviewSaysWhatIsRunningWhere() throws {
    func thread(_ title: String, _ status: String, waiting: Bool = false) throws -> Overview.Thread {
        let data = try JSONSerialization.data(withJSONObject: [
            "threadId": "t-\(title)", "projectId": "p", "title": title, "status": status, "waitingForInput": waiting,
            "pendingBackgroundTasks": [], "updatedAt": "2026-12-17T01:00:00.000Z",
        ])
        return try JSONDecoder().decode(Overview.Thread.self, from: data)
    }
    let now = try Date("2026-12-17T01:05:00Z", strategy: .iso8601)
    let machines = [Overview.Machine(id: nil, name: "This Mac"), .init(id: "e1", name: "PC"), .init(id: "e2", name: "VM")]
    let states = [
        "This Mac": Overview.State(threads: [try thread("Old", "completed")], projects: [.init(id: "p", title: "App"), .init(id: "b", title: "Max", workspaceRoot: "/Users/me/Library/Application Support/GucciBot/bots/1")], checked: now),
        "PC": Overview.State(
            threads: [try thread("Login", "running"), try thread("Tests", "completed", waiting: true)],
            projects: [], checked: now.addingTimeInterval(-180)),
    ]
    let report = Overview.write(machines, states, now: now)
    #expect(report.text == """
        This Mac:
        - nothing running
        - completed: "Old" in App, 5 min ago [t-Old]
        - projects: App [p]
        PC (environmentId e1), checked 3 min ago:
        - running: "Login", 5 min ago [t-Login]
        - needs the user's answer: "Tests", 5 min ago [t-Tests]
        VM: still being checked.
        """)
    // Time passing alone isn't news.
    #expect(Overview.write(machines, states, now: now.addingTimeInterval(600)).key == report.key)
}

@Test func brainFolderTurnsOffWhatTheUserHasInstalled() throws {
    let home = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: home) }
    try FileManager.default.createDirectory(at: home.appending(path: ".claude"), withIntermediateDirectories: true)
    try Data(#"{"enabledPlugins":{"a@b":true}}"#.utf8).write(to: home.appending(path: ".claude/settings.json"))
    try Data(#"{"mcpServers":{"slow":{"env":{"KEY":"hidden"}}}}"#.utf8).write(to: home.appending(path: ".claude.json"))
    try LeanWorkspace.prepare(home.appending(path: "brain"), home: home)
    let written = try String(contentsOf: home.appending(path: "brain/.claude/settings.json"), encoding: .utf8)
    #expect(written.contains(#""a@b" : false"#) && written.contains(#""serverName" : "slow""#) && !written.contains("hidden"))
}

@Test func signInFormsEscapeEverythingUnsafe() {
    #expect(T3SignIn.form(["a": "x+y/z=&"]) == "a=x%2By%2Fz%3D%26")
}

@Test func ordersAreSplitFromWhatIsSaid() {
    let far = ThreadRef(id: "mcp:launch:ab%3A1", environment: "e-1")
    #expect(Order.read("(tell mcp:launch:ab%3A1 on e-1)\nMake it louder.\nAnd bluer.", final: true)
        == .init(orders: [.tell(far, "Make it louder.\nAnd bluer.")], isPassingOn: true))
    #expect(Order.read("On it.\n(watch t1)\nStarted.", final: true) == .init(speech: "On it.\nStarted.", orders: [.watch(.init(id: "t1"))]))
    #expect(Order.read("(back)\nI'm here.", final: true).orders == [.back])
    #expect(Order.read("(back) I'm here.", final: true) == .init(speech: "I'm here.", orders: [.back]))
    #expect(Order.read("(tell t1) Hi.\nBye.", final: true).orders == [.tell(.init(id: "t1"), "Hi.\nBye.")])
    #expect(Order.read("(name Captain Max)\n(icon https://a.b/fox_(red).svg?height=512)\nBetter?", final: true)
        == .init(speech: "Better?", orders: [.name("Captain Max"), .icon("https://a.b/fox_(red).svg?height=512")]))
    #expect(Order.read("(icon fox.svg) Better (I think)?", final: true) == .init(speech: "Better (I think)?", orders: [.icon("fox.svg")]))
    #expect(Order.read("(not for me)", final: true) == .init(speech: "(not for me)"))
}

/// The bot used to answer that it can't change its voice.
@Test func aBotKnowsHowToChangeItsVoice() {
    #expect(Brain.instructions(job: "").contains("(voice NAME)"))
    #expect(Order.read("(voice elodie-rose) Sure.", final: true) == .init(speech: "Sure.", orders: [.voice("elodie-rose")]))
    #expect(Voices.named("elodie-rose") == "Elodie-Rose" && Voices.named("the snow queen") == "The Snow Queen")
    #expect(Voices.named("Bob") == nil)
}

/// An order with nothing to pass on still reaches the app, which says it couldn't be carried out.
@Test func ordersWithoutAMessageAreKept() {
    #expect(Order.read("(tell mcp:launch:b21de45c-placeholder)", final: true)
        == .init(orders: [.tell(.init(id: "mcp:launch:b21de45c-placeholder"), "")], isPassingOn: true))
    #expect(Order.read("(send Max)\n", final: true) == .init(orders: [.send(to: "Max", "")], isPassingOn: true))
    #expect(Order.read("(send Max)\nHi.\n(send Chef)", final: true).orders == [.send(to: "Max", "Hi."), .send(to: "Chef", "")])
    // While the reply is still being written, the message may yet come.
    #expect(Order.read("(tell t1)\n", final: false).orders.isEmpty)
}

/// However the reply arrives, no part of an order or its message may be read aloud.
@Test func ordersAreNeverSpokenWhileTheyArrive() {
    for text in ["(tell t1 on e1)\nFix it. Now.", "(watch t1)\nStarted it. I'll tell you.", "Hm (maybe). Yes."] {
        var feed = SentenceFeed(), spoken: [String] = []
        for end in text.indices { spoken += feed.feed(Order.read(String(text[..<end]), final: false).speech) }
        spoken += feed.feed(Order.read(text, final: true).speech, final: true)
        #expect(spoken == (text.hasPrefix("(tell") ? [] : text.hasPrefix("(watch") ? ["Started it.", "I'll tell you."] : ["Hm (maybe).", "Yes."]))
    }
}

@Test func watcherSpeaksUpOnceWhenItMatters() throws {
    func look(_ status: String, run: String = "r1", requests: Int = 0, background: Int = 0) throws -> T3Client.Snapshot {
        try JSONDecoder().decode(T3Client.Snapshot.self, from: JSONSerialization.data(withJSONObject: [
            "thread": ["status": status, "latestRunId": run, "title": "Bob", "pendingRequestCount": requests,
                       "pendingBackgroundTasks": Array(repeating: [String: String](), count: background)],
            "messages": [["role": "assistant", "runId": run, "text": "Done \(run)"]],
        ]))
    }
    let now = Date()
    let start = Watcher.Watch(thread: .init(id: "t1"), since: now)
    #expect(Watcher.step(start, nil, now: now).0 == start)
    #expect(Watcher.step(start, try look("running"), now: now) == (start, nil))

    let asked = Watcher.step(start, try look("waiting", requests: 1), now: now)
    #expect(asked.1?.needsAnswer == true && asked.1?.name == "Bob")
    #expect(Watcher.step(asked.0!, try look("waiting", requests: 1), now: now).1 == nil)

    let done = Watcher.step(asked.0!, try look("completed"), now: now)
    #expect(done.0 == nil && done.1?.text == "Done r1" && done.1?.needsAnswer == false)

    // It left something running, so there is more to come.
    let pausing = Watcher.step(start, try look("completed", background: 1), now: now)
    #expect(pausing.0 != nil && pausing.1 != nil)
    #expect(Watcher.step(pausing.0!, try look("completed", background: 1), now: now).1 == nil)
    let later = Watcher.step(pausing.0!, try look("completed", run: "r2"), now: now)
    #expect(later.0 == nil && later.1?.text == "Done r2")
    #expect(Watcher.step(start, try look("running"), now: now.addingTimeInterval(90_000)).0 == nil)
}

@Test func conversationShowsWhatWasPassedOnButNotTheNewsItself() {
    let lines = Brain.lines([
        .init(role: "user", runId: "1", text: "Tell Bob hi\n\n[T3 Code right now]\nThis Mac\n\n[Talking to]\n\"Bob\" [t1]"),
        .init(role: "assistant", runId: "1", text: "(tell t1)\nHi."),
        .init(role: "user", runId: "2", text: "[News from a thread]\n\"Bob\" [t1]. Its turn ended."),
        .init(role: "assistant", runId: "2", text: "Bob says hi back."),
    ])
    #expect(lines.map(\.text) == ["Tell Bob hi", "Sent: “Hi.” Bob says hi back."])
}

@Test func conversationShowsTheRetryButNotTheReport() {
    let lines = Brain.lines([
        .init(role: "user", runId: "1", text: "Tell Bob hi"),
        .init(role: "assistant", runId: "1", text: "(tell gone)"),
        .init(role: "user", runId: "2", text: "[Order not carried out]\n(tell gone) had no message after it."),
        .init(role: "assistant", runId: "2", text: "(tell t1)\nHi."),
        .init(role: "user", runId: "3", text: "Did it work?\n\n[Order not carried out]\n(tell t2): T3 Code said: no."),
    ])
    #expect(lines.map(\.text) == ["Tell Bob hi", "Sent: “Hi.”", "Did it work?"])
}
