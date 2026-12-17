import Foundation
import Testing
@testable import T3BotCore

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
        "This Mac": Overview.State(threads: [try thread("Old", "completed")], projects: [.init(id: "p", title: "App")], checked: now),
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
