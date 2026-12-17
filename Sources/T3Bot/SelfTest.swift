import AVFoundation
import FluidAudio
import PhononTTS
import T3BotCore

/// `T3Bot --self-test ["question" …]` runs the whole loop without a microphone or speakers: the
/// voice asks each question, speech recognition hears it, and a real T3 Code thread answers.
enum SelfTest {
    static func run() {
        Task {
            do { try await go(); exit(0) } catch { print("FAILED: \(error.localizedDescription) (\(error))"); exit(1) }
        }
        dispatchMain()
    }

    @MainActor private static func go() async throws {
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
        let ears = try await timed("load speech recognition") { try await Ears.load { _ in } }
        try await handsFree(ears, mouth)
        if CommandLine.arguments.contains("--no-brain") { return }
        let models = BrainModel.available()
        print("brains:", models.filter { !$0.isLegacy }.map(\.id).joined(separator: ", "))
        let wanted = ProcessInfo.processInfo.environment["T3BOT_MODEL"]
        guard let model = BrainModel.preferred(from: models, saved: wanted) else { throw T3Error("no provider is ready") }
        var client = try T3Client()
        let connection = T3Credential.load(from: AppPaths.credential)?.connection()
        client.connection = connection
        let overview = connection.map { Overview(connection: $0) }
        print("direct connection:", connection != nil)
        try LeanWorkspace.prepare(AppPaths.brain)
        let brain = Brain(client: client, model: model, threadId: nil, folder: AppPaths.brain)
        print("thread:", try await timed("wake brain (\(model.id))") { try await brain.prepare() })

        var contact: Overview.Contact?
        var waitingFor: ThreadRef?
        for (index, question) in questions.enumerated() {
            if let nap = ProcessInfo.processInfo.environment["T3BOT_NAP"].flatMap(Double.init) { try await Task.sleep(for: .seconds(nap)) }
            let audio = try await mouth.render(question)
            // The app gets ready while someone talks, so allow for the time the question takes to say.
            Task { await overview?.refresh() }
            Task { await brain.wakeIfAsleep() }
            try await Task.sleep(for: .seconds(Double(audio.count) / Phonon.sampleRate))
            let start = Date()
            func since() -> String { String(format: "%.2f s", Date().timeIntervalSince(start)) }
            let heard = try await ears.transcribe(audio, rate: Phonon.sampleRate)
            print("\nasked: \(question)\nheard: \(heard) [\(since())]")
            let (events, feed) = AsyncStream.makeStream(of: Brain.Event.self)
            let asking = Task { [contact] in
                defer { feed.finish() }
                return try await brain.ask(heard, overview: await overview?.report(), talkingTo: contact) { feed.yield($0) }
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
                case .watch(let thread):
                    waitingFor = thread
                    print("it is now \(try await brain.look(at: thread).thread.status) [\(since())]")
                case .tell(let thread, let message):
                    contact = await overview?.contacts().first { $0.thread == thread }
                    waitingFor = thread
                    // Only a thread made for testing gets a real message.
                    guard contact?.name.hasPrefix("T3Bot test") == true else { print("not sent, this isn't a test thread"); continue }
                    try await brain.tell(thread, message)
                    print("sent to \(contact!.name) [\(since())]")
                }
            }
            try save(spoken, to: "t3bot-reply-\(index + 1).wav")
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

    /// Two turns in one recording, the first with a pause for thought that shouldn't split it.
    @MainActor private static func handsFree(_ ears: Ears, _ mouth: Mouth) async throws {
        func quiet(_ seconds: Double) -> [Float] { (0..<Int(seconds * Phonon.sampleRate)).map { _ in .random(in: -0.002...0.002) } }
        let sound = try await quiet(1.5) + mouth.render("Start a new thread in my app project,") + quiet(0.6)
            + mouth.render("and call it login fix.") + quiet(2) + mouth.render("What's running right now?") + quiet(2)
        var detector = ears.detector(rate: Phonon.sampleRate, pause: Bot.Pause.normal.rawValue)
        var turns: [String] = []
        for start in stride(from: 0, to: sound.count, by: 1024) {
            if case .finished(let audio) = try await detector.add(Array(sound[start..<min(start + 1024, sound.count)])) {
                turns.append(try await ears.transcribe(audio, rate: Phonon.sampleRate))
                print(String(format: "hands-free turn, closed at %.1f s of %.1f s: ", Double(start) / Phonon.sampleRate,
                             Double(sound.count) / Phonon.sampleRate) + turns.last!)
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
