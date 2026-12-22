import AppKit
import AVFoundation
import FluidAudio
import PhononTTS
import GucciBotCore

/// `GucciBot --self-test ["question" …]` runs the whole loop without a microphone or speakers: the
/// voice asks each question, speech recognition hears it, and a real T3 Code thread answers.
enum SelfTest {
    static func run() {
        Task {
            do { try await go(); exit(0) } catch { print("FAILED: \(error.localizedDescription) (\(error))"); exit(1) }
        }
        // Drawing a face needs the same kind of main loop as the app has.
        if CommandLine.arguments.contains("--shelf") { RunLoop.main.run() }
        dispatchMain()
    }

    @MainActor private static func go() async throws {
        if CommandLine.arguments.contains("--shelf") { return try await shelf() }
        let given = CommandLine.arguments.drop { $0 != "--self-test" }.dropFirst().filter { !$0.hasPrefix("--") }
        let questions = given.isEmpty ? ["Hey, are you there?", "How many projects do I have in T3 Code?"] : Array(given)
        func timed<T>(_ label: String, _ work: () async throws -> T) async rethrows -> T {
            let start = Date()
            let value = try await work()
            print(String(format: "%@: %.2f s", label, Date().timeIntervalSince(start)))
            return value
        }
        let mouth = try await timed("load voice") { try await Mouth.load(voice: Mouth.defaultVoice) }
        mouth.isMuted = true
        await timed("play a sentence, muted") { mouth.say("This sentence plays silently."); await mouth.finish() }
        await timed("change speakers mid-sentence, should take about as long") {
            mouth.say("This sentence plays silently.") { Task { @MainActor in mouth.simulateSpeakerChange() } }
            await mouth.finish()
        }
        await timed("interrupt a long sentence") {
            mouth.say("This is a much longer sentence, and it should be cut off well before it gets to the end of everything it has to say.")
            mouth.say("This one should never start.")
            try? await Task.sleep(for: .milliseconds(500))
            mouth.stop()
            await mouth.finish()
        }
        if CommandLine.arguments.contains("--line") { return try await line(mouth) }
        let ears = try await timed("load speech recognition") { try await Ears.load { _ in } }
        try await tooShort(ears, mouth)
        try await handsFree(ears, mouth)
        if CommandLine.arguments.contains("--no-brain") { return }
        let models = BrainModel.available()
        print("brains:", models.filter { !$0.isLegacy }.map(\.id).joined(separator: ", "))
        let wanted = ProcessInfo.processInfo.environment["GUCCIBOT_MODEL"]
        guard let model = BrainModel.preferred(from: models, saved: wanted) else { throw T3Error("no provider is ready") }
        var client = try T3Client()
        let connection = T3Credential.load(from: AppPaths.credential)?.connection()
        client.connection = connection
        // The bots scenario uses its own roster. It doesn't need the user's thread list.
        let overview = CommandLine.arguments.contains("--bots") ? nil : connection.map { Overview(connection: $0) }
        print("direct connection:", connection != nil)
        try LeanWorkspace.prepare(AppPaths.brain)
        let brain = Brain(client: client, model: model, threadId: nil, folder: AppPaths.brain)
        print("thread:", try await timed("wake brain (\(model.id))") { try await brain.prepare() })

        if CommandLine.arguments.contains("--call") { return try await call(ears, mouth, brain, overview, client) }

        var contact: Overview.Contact?
        var waitingFor: ThreadRef?
        var name: String?
        for (index, question) in questions.enumerated() {
            if let nap = ProcessInfo.processInfo.environment["GUCCIBOT_NAP"].flatMap(Double.init) { try await Task.sleep(for: .seconds(nap)) }
            let audio = try await mouth.render(question)
            // The app gets ready while someone talks, so allow for the time the question takes to say.
            Task { await overview?.refresh() }
            Task { await brain.wakeIfAsleep() }
            try await Task.sleep(for: .seconds(Double(audio.count) / Phonon.sampleRate))
            let start = Date()
            func since() -> String { String(format: "%.2f s", Date().timeIntervalSince(start)) }
            let heard = try await ears.words(in: ears.resample(audio, from: Phonon.sampleRate))
            print("\nasked: \(question)\nheard: \(heard) [\(since())]")
            let (events, feed) = AsyncStream.makeStream(of: Brain.Event.self)
            let asking = Task { [contact, name] in
                defer { feed.finish() }
                return try await brain.ask(heard, overview: await overview?.report(), talkingTo: contact, named: name) { feed.yield($0) }
            }
            var spoken: [Float] = []
            for await event in events {
                guard case .sentence(let sentence) = event else { print("passing on [\(since())]"); continue }
                let written = since()
                let audio = try await mouth.render(sentence)
                print("says: \(sentence) [written \(written), audio ready \(since())]")
                spoken += audio
            }
            let outcome = try await asking.value
            print("status: \(outcome.status) [\(since())]")
            for order in outcome.orders {
                print("order: \(order)")
                switch order {
                case .back: contact = nil
                case .name(let new): name = Look.tidy(new)
                case .icon(Look.originalIcon), .voice, .create, .switch, .job, .delete, .send: break
                case .icon(let place):
                    let icon = try await Look.icon(from: place)
                    try icon.representation(using: .png, properties: [:])?
                        .write(to: URL(fileURLWithPath: "guccibot-icon-\(index + 1).png"))
                    print("made an icon [\(since())]")
                case .watch(let thread):
                    waitingFor = thread
                    print("it is now \(try await brain.look(at: thread).thread.status) [\(since())]")
                case .tell(let thread, let message):
                    contact = await overview?.contacts().first { $0.thread == thread }
                    waitingFor = thread
                    // Only a thread made for testing gets a real message.
                    guard contact?.name.hasPrefix("GucciBot test") == true else { print("not sent, this isn't a test thread"); continue }
                    try await brain.tell(thread, message)
                    print("sent to \(contact!.name) [\(since())]")
                }
            }
            try save(spoken, to: "guccibot-reply-\(index + 1).wav")
        }
        guard let waitingFor, CommandLine.arguments.contains("--wait") else { return }
        let (news, feed) = AsyncStream.makeStream(of: Watcher.News.self)
        let watcher = Watcher(saved: nil, look: { try await brain.look(at: $0) }, save: { _ in }, tell: { feed.yield($0) })
        await watcher.add(waitingFor)
        for await item in news {
            _ = try await brain.announce(item) { if case .sentence(let sentence) = $0 { print("news: \(sentence)") } }
            break
        }
    }

    /// Makes a bot in the real T3 Code the way the app does, and checks that its chat shows the bot's own
    /// name and icon without anyone moving it, also after the icon changes. Puts everything away afterwards.
    @MainActor private static func shelf() async throws {
        guard let connection = T3Credential.load(from: AppPaths.credential)?.connection() else { throw T3Error("not connected") }
        guard let model = BrainModel.preferred(from: BrainModel.available(), saved: nil) else { throw T3Error("no provider is ready") }
        var client = try T3Client()
        client.connection = connection
        var bot = Profile(id: "test-\(UUID().uuidString)", name: "GucciBot test", voice: Mouth.defaultVoice)
        bot.color = 3
        let folder = Look.folder(of: bot.id)
        let saved = UserDefaults.standard.string(forKey: "group") ?? UserDefaults(suiteName: "dev.guccibot.app")?.string(forKey: "group")
        let shelf = Shelf(connection, group: saved ?? UUID().uuidString.lowercased())
        try LeanWorkspace.prepare(folder)
        let brain = Brain(client: client, model: model, threadId: nil, title: bot.name, folder: folder)
        let work = URL.cachesDirectory.appending(path: "guccibot-test-\(UUID().uuidString)", directoryHint: .isDirectory)
        var failed = false, started: [String] = []
        do {
            let thread = try await brain.prepare()
            try await shelf.place(thread)
            func check(_ what: String, _ icon: NSImage?) async throws {
                let face = try Look.saveFace(bot, icon)
                try await shelf.label(folder, name: bot.name, icon: face)
                let now = try await shelf.look(at: thread)
                let good = now.map { $0.folder == folder.path && $0.name == bot.name && $0.isGrouped
                    && $0.icon == folder.appending(path: face).path && NSImage(contentsOfFile: $0.icon ?? "") != nil } ?? false
                print(good ? "PASS" : "FAIL", what, good ? "" : "\(String(describing: now))")
                if !good { failed = true }
            }
            try await check("a new bot's chat is in the group, under its own name and face", nil)
            let picture = NSImage(size: NSSize(width: 256, height: 256), flipped: false) { NSColor.red.setFill(); $0.fill(); return true }
            bot.name = "GucciBot test two"
            try await check("a new icon and name show up too", picture)

            // Work it starts belongs with its project's other threads, not with the bots.
            let began = Date()
            try FileManager.default.createDirectory(at: work, withIntermediateDirectories: true)
            try await client.addProject(path: work.path, title: "GucciBot test work")
            let first = try await client.start(project: work.path, title: "GucciBot test first", model: model, message: "Reply with only: ok")
            started.append(first.threadId)
            let home = Shelf(connection, group: UUID().uuidString.lowercased(), name: "GucciBot test group")
            try await home.place(first.threadId)
            let outcome = try await brain.ask(
                "In the project GucciBot test work, start a new thread called GucciBot test second. Its whole message is: Reply with only: ok") { _ in }
            guard let second = outcome.orders.compactMap({ if case .watch(let thread) = $0 { thread.id } else { nil } }).first else {
                throw T3Error("the bot didn't start a thread: \(outcome.speech)")
            }
            started.append(second)
            print("T3 Code put it with the bots:", try await shelf.look(at: second)?.isGrouped ?? false)
            try await shelf.fileWork(startedAfter: began, by: [bot.name])
            let isHome = try await home.look(at: second)?.isGrouped == true
            print(isHome ? "PASS" : "FAIL", "a thread the bot starts joins its project's group")
            if !isHome { failed = true }
        } catch { print("FAIL", error.localizedDescription); failed = true }
        await brain.forgetConversation()
        for thread in started { await Brain(client: client, model: model, threadId: thread, folder: work).forgetConversation() }
        try await shelf.putAway(work)
        try? FileManager.default.removeItem(at: work)
        try await shelf.putAway(folder)
        try FileManager.default.removeItem(at: folder)
        if failed { throw T3Error("the bot doesn't look right in T3 Code") }
    }

    /// Opens the real microphone and speakers, tells a story out loud, and counts how often the bot would
    /// have interrupted itself. Nothing is kept, and what the microphone hears is never printed.
    @MainActor private static func line(_ mouth: Mouth) async throws {
        let ears = try await Ears.load { _ in }
        let (sound, feed) = AsyncStream.makeStream(of: [Float].self)
        let start = Date()
        try await mouth.answer { feed.yield($0) }
        let listening = Task { @MainActor in
            var detector = ears.detector(), first: Date?
            var (heard, leaks, faint, echoes, stops, loudest) = (0, 0, 0, 0, 0, Float(0))
            for await chunk in sound {
                if first == nil { first = Date() }
                heard += chunk.count
                if mouth.isTalking { loudest = max(loudest, Microphone.level(chunk)) }
                detector.push(chunk)
                while let step = try await detector.next() {
                    if step == .started, mouth.isTalking { leaks += 1 }
                    if step == .paused {
                        let words = try await ears.words(in: detector.turn)
                        if mouth.isTalking, detector.loudness < 0.15 { faint += 1 } else if mouth.isTalking, Manners.isEcho(words, of: mouth.recentWords) { echoes += 1 } else if
                            mouth.isTalking, Manners.isCuttingIn(words) { stops += 1 }
                        detector.reset()
                    }
                }
            }
            print(String(format: "microphone ready after %.2f s, heard %.1f s of %.1f s", first?.timeIntervalSince(start) ?? -1,
                         Double(heard) / Ears.rate, Date().timeIntervalSince(first ?? start)))
            print("while talking: \(leaks) sounds like a voice, \(faint) too faint to be someone, \(echoes) known as echo, \(stops) would have stopped it, loudest \(loudest)")
        }
        try await Task.sleep(for: .seconds(1.5))
        mouth.isMuted = CommandLine.arguments.contains("--quiet")
        for sentence in [
            "Hi, this is a longer sound check, so here's a little story.", "Old Marta kept the lighthouse on a rock so small that the gulls had to take turns.",
            "Every evening she climbed ninety steps, lit the lamp, and said goodnight to the sea.", "One winter a storm cracked the great lens, just as a fishing boat was coming home.",
            "She had no spare glass, only a drawer full of old spoons.", "So she polished every one of them and hung them around the flame.",
            "The light went out over the water in a hundred little pieces.", "And the boat followed them home.", "That's the end. Thanks for listening.",
        ] { mouth.say(sentence) }
        await mouth.finish()
        try await Task.sleep(for: .seconds(1))
        mouth.stop()
        mouth.hangUp()
        feed.finish()
        try await listening.value
    }

    /// A whole phone call over a pretend line, in real time and without sound: what happens when someone
    /// talks over the bot, hums along, or the microphone picks up the bot or a noise.
    @MainActor private static func call(_ ears: Ears, _ mouth: Mouth, _ brain: Brain, _ overview: Overview?, _ client: T3Client) async throws {
        let bot = Bot(loading: false)
        let (sound, feed) = AsyncStream.makeStream(of: [Float].self)
        var toSay: [Float] = []
        var tv: [Float] = [], tvAt = 0
        if CommandLine.arguments.contains("--tv") {
            let presenter = try await Mouth.load(voice: "Zoey")
            for line in ["Welcome back to the show, tonight we're looking at houses by the sea.", "This one has four bedrooms and a lovely garden.",
                         "But wait until you see the kitchen, because it's really something else.", "What do you think it costs?"] {
                tv += try await ears.resample(presenter.render(line), from: Phonon.sampleRate)
            }
        }
        let began = Date()
        func note(_ text: String) { print(String(format: "%6.2f  ", Date().timeIntervalSince(began)) + text) }
        let line = Task {
            while !Task.isCancelled {
                let now = toSay.prefix(800)
                toSay.removeFirst(now.count)
                // `--tv` has someone else talking non-stop in the background, about 12 dB quieter.
                var sound = Array(now) + (now.count..<800).map { _ in .random(in: -0.001...0.001) }
                if !tv.isEmpty { for i in sound.indices { sound[i] += tv[(tvAt + i) % tv.count] * 0.25 }; tvAt += 800 }
                feed.yield(sound)
                try? await Task.sleep(for: .milliseconds(50))
            }
        }
        defer { line.cancel(); mouth.stop() }
        bot.takeCall(from: sound, ears, mouth, brain, overview, client)
        var seen = (phase: bot.phase, lines: 0, last: "")
        let watching = Task {
            while !Task.isCancelled {
                if bot.phase != seen.phase { seen.phase = bot.phase; note("· \(bot.phase) \(bot.problem ?? "")") }
                let last = bot.lines.last.map { ($0.isUser ? "you: " : "bot: ") + $0.text } ?? ""
                if last != seen.last { seen.last = last; note(last) }
                try? await Task.sleep(for: .milliseconds(20))
            }
        }
        defer { watching.cancel() }
        let speaker = try await Mouth.load(voice: "Alfie")
        @Sendable @MainActor func say(_ words: String, volume: Float = 1) async throws {
            let audio = try await ears.resample(speaker.render(words), from: Phonon.sampleRate).map { $0 * volume }
            note("> saying “\(words)”")
            toSay += audio
            while !toSay.isEmpty { try await Task.sleep(for: .milliseconds(20)) }
            note("> said it")
        }
        func until(_ what: String, _ limit: Double = 40, _ isTrue: () -> Bool) async throws {
            let start = Date()
            while !isTrue() {
                if Date().timeIntervalSince(start) > limit { throw T3Error("waited too long for: \(what)") }
                try await Task.sleep(for: .milliseconds(20))
            }
        }
        func check(_ what: String, _ isTrue: Bool) { print((isTrue ? "PASS  " : "FAIL  ") + what) }

        func quiet() async throws { try await until("quiet", 60) { bot.phase == .listening && !mouth.isTalking } }
        /// Says something and waits until the bot has finished answering.
        func ask(_ words: String) async throws -> String {
            let before = bot.lines.count
            try await say(words)
            try await until("an answer", 60) { bot.lines.count > before + 1 && bot.lines.last?.isUser == false }
            try await quiet()
            return bot.lines.last?.text ?? ""
        }

        if CommandLine.arguments.contains("--delete") {
            // These bots only exist in this test. None has a thread, so nothing in T3 Code goes with them.
            for name in ["Waffle", "Zebra", "Pumpkin"] { _ = bot.make(name) }
            func has(_ names: String...) -> Bool { bot.roster.others.map(\.name) == names }
            var answer = try await ask("Please delete Waffle and Zebra.")
            check("it asks before deleting two bots: \(answer)", answer.contains("Should I delete Waffle and Zebra?") && has("Waffle", "Zebra", "Pumpkin"))
            _ = try await ask("No, keep them both.")
            check("a no keeps them", has("Waffle", "Zebra", "Pumpkin"))
            // The bot may take this for a stray word and say nothing.
            try await say("Yes.")
            try await Task.sleep(for: .seconds(1))
            try await quiet()
            check("a yes after that deletes nothing", has("Waffle", "Zebra", "Pumpkin"))
            _ = try await ask("Delete all three of them.")
            try await say("Yes, please.")
            try await until("a goodbye") { mouth.isTalking }
            try await say("Wait, stop. Keep them.")
            try await quiet()
            check("they can still stop it after a yes", has("Waffle", "Zebra", "Pumpkin"))
            _ = try await ask("Actually, do delete Waffle and Zebra.")
            try await say("Yes.", volume: 0.2)
            try await Task.sleep(for: .seconds(3))
            check("a quiet yes, as from a TV, deletes nothing", has("Waffle", "Zebra", "Pumpkin") && bot.lines.last?.isUser == false)
            answer = try await ask("Yes.")
            check("a yes deletes them, and only them: \(answer)", has("Pumpkin"))
            answer = try await ask("Now delete Gregory.")
            check("it doesn't delete a bot that isn't there: \(answer)", has("Pumpkin") && !answer.contains("Should I delete"))
            answer = try await ask("I meant bumpkin. Delete bumpkin.")
            check("it knows which bot a misheard name is: \(answer)", answer.contains("Should I delete Pumpkin?") && has("Pumpkin"))
            try await Task.sleep(for: .seconds(32))
            _ = try await ask("Yes, go ahead.")
            check("a yes that comes too late only brings the question back", has("Pumpkin"))
            if bot.lines.last?.text.contains("Should I delete Pumpkin?") != true { _ = try await ask("Delete Pumpkin.") }
            _ = try await ask("Yes, go ahead.")
            check("and then it does delete it", has())
            bot.hangUp()
            return await brain.forgetConversation()
        }

        if CommandLine.arguments.contains("--bots") {
            check("the bots know every voice", Set(Voices.all) == Set(mouth.voices))
            try await say("Why is your voice a woman? Change it to a man.")
            try await until("a man's voice", 60) { (Voices.americanMen + Voices.britishMen).contains(bot.voice) }
            try await quiet()
            check("it speaks with a man's voice now: \(mouth.voice)", mouth.voice == bot.voice)
            let voice = bot.voice
            try await say("Please make me a new bot called Max that helps me cook.")
            try await until("Max", 60) { bot.name == "Max" }
            try await quiet()
            check("made Max, with a voice and color of its own: “\(bot.roster.current.job)”",
                  bot.roster.bots.count == 2 && bot.voice != voice && bot.roster.current.color == 1)
            try await say("Hey, who are you, and what do you do?")
            try await until("an answer", 60) { bot.lines.last?.isUser == false }
            try await quiet()
            let answer = bot.lines.map(\.text).joined(separator: " ").lowercased()
            check("Max knows who it is", answer.contains("max") && answer.contains("cook"))
            try await say("Okay, can I talk to GucciBot again?")
            try await until("GucciBot", 60) { bot.name == "GucciBot" }
            try await quiet()
            func told() -> Bool { bot.lines.last.map { !$0.isUser && !$0.text.hasPrefix("Sent") } ?? false }
            try await say("Ask Max what I can make with eggs, rice and spinach.")
            try await until("a message to Max", 60) { bot.lines.last?.text.hasPrefix("Sent to Max") == true }
            let before = bot.lines.count
            try await until("Max's answer", 90) { bot.lines.count > before && told() }
            try await quiet()
            check("GucciBot passes on Max's answer", bot.lines.last!.text.contains("Max"))
            let unsent = "Remember the recipe"
            bot.draft.text = unsent
            try await say("Let me talk to Max.")
            try await until("Max", 60) { bot.name == "Max" }
            try await quiet()
            check("Max starts with an empty draft", bot.draft.isEmpty)
            check("Max's conversation shows the message", bot.lines.contains { $0.isNote && $0.text.contains("GucciBot sent") && $0.text.lowercased().contains("spinach") })
            bot.lines.forEach { note("\($0.isUser ? "you" : "bot"): \($0.text)") }
            try await say("Put me back to GucciBot, please.")
            try await until("GucciBot", 60) { bot.name == "GucciBot" }
            try await quiet()
            check("back with GucciBot, and its conversation", bot.lines.contains { $0.text.contains("cook") && $0.isUser })
            check("the unsent draft stayed with GucciBot", bot.draft.text == unsent)
            bot.toggleMute()
            check("muting keeps the call open", bot.isHandsFree && bot.isMicrophoneMuted && bot.meter.level == 0)
            let question = "What is three plus two?"
            bot.draft.text = question
            bot.submit()
            try await quiet()
            check("typing works while muted", bot.isMicrophoneMuted && bot.draft.isEmpty
                  && bot.lines.last(where: \.isUser)?.text == question && bot.lines.last?.isUser == false)
            bot.hangUp()
            check("hanging up resets the call", !bot.isHandsFree && !bot.isMicrophoneMuted && bot.phase == .ready)
            return
        }
        try await say("Tell me a story about a lighthouse, in about ten sentences.")
        try await until("a reply") { mouth.isTalking }
        try await Task.sleep(for: .seconds(2))
        try await say("Okay. Yeah.")
        try await Task.sleep(for: .seconds(1.5))
        check("a nod doesn't stop it", bot.phase == .speaking && mouth.isTalking)
        let echo = try await ears.resample(mouth.render(String(mouth.heardOfReply.suffix(60))), from: Phonon.sampleRate).map { $0 * 0.15 }
        // The real microphone lets through a scrap like this now and then. `--line` shows how much.
        for _ in 0..<3 {
            let from = Int.random(in: 0..<max(1, echo.count - 9600))
            toSay += echo[from..<min(echo.count, from + 9600)] + [Float](repeating: 0, count: 12_000)
        }
        note("> scraps of its own voice come back")
        while !toSay.isEmpty { try await Task.sleep(for: .milliseconds(20)) }
        try await Task.sleep(for: .seconds(1))
        check("its own echo doesn't stop it", bot.phase == .speaking && mouth.isTalking)
        let asked = Date()
        async let cut: Void = say("Wait, stop. What is two plus two?")
        try await until("it to stop") { !mouth.isTalking }
        check(String(format: "talking over it stops it, after %.2f s", Date().timeIntervalSince(asked)), bot.phase == .listening)
        try await cut
        let done = Date()
        try await until("the next reply") { mouth.isTalking }
        check(String(format: "it answers the new question, %.2f s after the last word", Date().timeIntervalSince(done)),
              bot.lines.last?.text.localizedCaseInsensitiveContains("four") == true)
        try await until("quiet") { bot.phase == .listening }
        let count = bot.lines.count
        toSay += (0..<4000).map { .random(in: -0.4...0.4) * exp(-Float($0) / 900) }
        try await Task.sleep(for: .seconds(3))
        check("a thump says nothing", bot.lines.count == count)
        try await say("How many projects do I have on")
        try await Task.sleep(for: .seconds(1.2))
        try await say("this Mac?")
        try await until("a reply") { mouth.isTalking }
        check("a pause mid-sentence stays one question: \(bot.lines.last { $0.isUser }?.text ?? "")",
              bot.lines.last { $0.isUser }?.text.localizedCaseInsensitiveContains("mac") == true)
        try await until("quiet") { bot.phase == .listening }
        try await say("Ask me if you should count my projects. Don't count them yet.")
        try await until("a question") { mouth.isTalking }
        try await until("the end of it") { !mouth.isTalking }
        try await say("Yes, you should count my projects.")
        try await until("a reply") { mouth.isTalking }
        check("repeating its words back is an answer, not echo", bot.lines.last { $0.isUser }?.text.contains("Yes") == true)
        try await until("quiet") { bot.phase == .listening }
        try await say("What's the capital of France?")
        try await until("thinking") { bot.phase == .thinking }
        try await say("And of Spain too?")
        try await until("a reply", 40) { bot.phase == .speaking && bot.lines.last?.isUser == false }
        try await until("quiet") { bot.phase == .listening }
        let last = bot.lines.last?.text ?? ""
        check("adding something while it thinks counts", last.contains("Madrid"))
    }

    /// Tapping the hotkey in a quiet room must give nothing, and a real one-word answer must get through.
    @MainActor private static func tooShort(_ ears: Ears, _ mouth: Mouth) async throws {
        func noise(_ count: Int, _ level: Float) -> [Float] {
            var last: Float = 0
            return (0..<count).map { _ in last = last * 0.9 + .random(in: -level...level); return last }
        }
        var made = 0
        for level: Float in [0.0005, 0.002, 0.01, 0.04] {
            for _ in 0..<25 {
                let heard = try await ears.words(in: noise(.random(in: 5000...24_000), level))
                if !heard.isEmpty { made += 1; print("made up “\(heard)”") }
            }
        }
        var missed = 0
        let answers = ["Yeah.", "No.", "Yes.", "Stop.", "Okay."]
        for answer in answers {
            let audio = try await ears.resample(mouth.render(answer), from: Phonon.sampleRate)
            for _ in 0..<5 {
                let around = noise(.random(in: 1000...9000), 0.002) + audio + noise(3000, 0.002)
                if try await ears.words(in: around).isEmpty { missed += 1; print("missed “\(answer)”") }
            }
        }
        print("hotkey: \(made) of 100 quiet taps made up words, \(missed) of \(answers.count * 5) short answers were missed")
    }

    /// Two turns in one recording, the first with a pause for thought that shouldn't split it.
    @MainActor private static func handsFree(_ ears: Ears, _ mouth: Mouth) async throws {
        func quiet(_ seconds: Double) -> [Float] { (0..<Int(seconds * Phonon.sampleRate)).map { _ in .random(in: -0.002...0.002) } }
        let sound = try await quiet(1.5) + mouth.render("Start a new thread in my app project,") + quiet(0.3)
            + mouth.render("and call it login fix.") + quiet(2) + mouth.render("What's running right now?") + quiet(2)
        let heard = try ears.resample(sound, from: Phonon.sampleRate)
        var detector = ears.detector(), turns: [String] = [], text = ""
        for start in stride(from: 0, to: heard.count, by: 1024) {
            detector.push(Array(heard[start..<min(start + 1024, heard.count)]))
            while let step = try await detector.next() {
                if step == .paused { text = try await ears.words(in: detector.turn) }
                let wait = Manners.soundsUnfinished(text) ? Bot.Pause.normal.midSentence : Bot.Pause.normal.rawValue
                guard detector.isTalking, detector.silence >= wait else { continue }
                turns.append(text)
                detector.reset()
                print(String(format: "hands-free turn, closed at %.1f s of %.1f s: ", Double(start) / Ears.rate, Double(heard.count) / Ears.rate) + text)
            }
        }
        guard turns.count == 2 else { throw T3Error("hands-free heard \(turns.count) turns instead of 2") }
    }

    private static func save(_ samples: [Float], to name: String) throws {
        let format = AVAudioFormat(standardFormatWithSampleRate: Phonon.sampleRate, channels: 1)!
        guard let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(max(samples.count, 1))) else { return }
        buffer.frameLength = AVAudioFrameCount(samples.count)
        for (i, sample) in samples.enumerated() { buffer.floatChannelData![0][i] = sample }
        let url = URL(fileURLWithPath: FileManager.default.currentDirectoryPath).appending(path: name)
        try AVAudioFile(forWriting: url, settings: [
            AVFormatIDKey: kAudioFormatLinearPCM, AVSampleRateKey: Phonon.sampleRate, AVNumberOfChannelsKey: 1,
            AVLinearPCMBitDepthKey: 16,
        ]).write(from: buffer)
        print("saved \(url.path)")
    }
}
