import AVFoundation
import SwiftUI
import T3BotCore

/// The whole loop: talk, and hear T3 Code answer.
@MainActor
final class Bot: ObservableObject {
    enum Phase: Equatable { case loading(String), ready, listening, thinking, speaking, broken(String) }

    /// How long a silence means "I'm done talking" in hands-free mode.
    enum Pause: Double, CaseIterable {
        case short = 0.75, normal = 1, long = 2
        /// Wait longer when they stopped mid-sentence.
        var midSentence: TimeInterval { rawValue + 1 }
    }

    @Published private(set) var phase = Phase.loading("Starting up…")
    @Published private(set) var lines: [Brain.Line] = []
    @Published private(set) var problem: String?
    @Published private(set) var models: [BrainModel] = []
    @Published private(set) var voices: [String] = []
    @Published private(set) var modelId = ""
    @Published private(set) var voice = UserDefaults.standard.string(forKey: "voice") ?? Mouth.defaultVoice
    @Published private(set) var shortcut = Shortcut.saved
    /// Never saved, so the microphone is never open just because the app started.
    @Published private(set) var isHandsFree = false
    @Published private(set) var isHearingSpeech = false
    /// Whether T3 Code has approved a direct connection, which makes everything quicker.
    @Published private(set) var isConnected = false
    @Published private(set) var isConnecting = false
    /// The thread the user's words go to, or nil when they're talking to T3Bot itself.
    @Published private(set) var contact: Overview.Contact?
    @Published private(set) var contacts: [Overview.Contact] = []
    @Published var speaksUp = UserDefaults.standard.object(forKey: "speaksUp") as? Bool ?? true {
        didSet { UserDefaults.standard.set(speaksUp, forKey: "speaksUp") }
    }
    @Published private(set) var name = Look.name
    /// Nil when the bot wears its own face.
    @Published private(set) var icon = Look.savedIcon()
    let meter = Meter()
    @Published var pause = Pause(rawValue: UserDefaults.standard.double(forKey: "replyPause")) ?? .normal {
        didSet { UserDefaults.standard.set(pause.rawValue, forKey: "replyPause") }
    }

    private static let heardSound: NSSound? = {
        let sound = NSSound(named: "Pop")
        sound?.volume = 0.35
        return sound
    }()

    private var ears: Ears?
    private var mouth: Mouth?
    private var brain: Brain?
    private var hotkey: Hotkey?
    private var overview: Overview?
    private var watcher: Watcher?
    private var news: [Watcher.News] = []
    private var lastPassedOn = Date.distantPast
    private var turn: Task<Void, Never>?
    /// The open line in hands-free mode. It runs from start to end, alongside every reply.
    private var call: Task<Void, Never>?
    private var interruption: Brain.Interruption?
    private var isRehearsal = false

    init(loading: Bool = true) { if loading { Task { await load() } } }

    #if DEBUG
    func show(_ name: String, _ icon: NSImage?) { (self.name, self.icon) = (name, icon) }

    func show(_ phase: Phase, _ lines: [Brain.Line], _ handsFree: Bool) {
        (self.phase, self.lines, isHandsFree) = (phase, lines, handsFree)
        models = BrainModel.available()
        modelId = BrainModel.preferred(from: models, saved: nil)?.id ?? ""
        voices = [voice]
        contacts = [.init(thread: .init(id: "1"), name: "Bot Builder", machine: "This Mac")]
        contact = lines.isEmpty ? nil : contacts[0]
    }
    #endif

    func load() async {
        phase = .loading("Starting up…")
        NSApp.applicationIconImage = icon
        do {
            var client = try T3Client()
            let connection = T3Credential.load(from: AppPaths.credential)?.connection()
            client.connection = connection
            models = BrainModel.available()
            guard let model = BrainModel.preferred(from: models, saved: UserDefaults.standard.string(forKey: "model")) else {
                throw T3Error("I can't find a provider that's ready in T3 Code. Set one up there, then try again.")
            }
            modelId = model.id

            guard await AVCaptureDevice.requestAccess(for: .audio) else {
                throw T3Error("I need the microphone. Allow T3Bot in System Settings, Privacy & Security, Microphone.")
            }
            phase = .loading("Getting the voice ready…")
            let mouth = try await Mouth.load(voice: voice)
            self.mouth = mouth
            voices = mouth.voices
            phase = .loading("Getting speech recognition ready…")
            let ears = try await Ears.load { [weak self] fraction in
                Task { @MainActor in
                    guard let self, case .loading = self.phase, self.ears == nil, fraction < 1 else { return }
                    self.phase = .loading("Getting speech recognition ready… \(Int(fraction * 100))%")
                }
            }
            self.ears = ears
            phase = .loading("Waking up the brain…")
            let brain = Brain(
                client: client, model: model, threadId: UserDefaults.standard.string(forKey: "thread"),
                knownInstructions: UserDefaults.standard.integer(forKey: "instructions"), folder: AppPaths.brain)
            try LeanWorkspace.prepare(AppPaths.brain)
            do { try await wake(brain) } catch is T3Connection.SignedOut {
                // The approval ran out or was taken back. Carry on the slower way.
                signOut()
                await brain.use(nil)
                try await wake(brain)
            }
            if let connection, T3Credential.load(from: AppPaths.credential) != nil { watch(connection) }
            lines = (try? await brain.history()) ?? []
            self.brain = brain
            if !register(shortcut) { problem = "macOS wouldn't give me \(shortcut.label). Pick another hotkey in settings." }
            phase = .ready
            getReady()
            await watchThreads(brain)
        } catch { phase = .broken(error.localizedDescription) }
    }

    // MARK: Connection

    /// Asks the user, in the browser, to let T3Bot talk to T3 Code directly.
    func connect() {
        guard !isConnecting, let brain else { return }
        isConnecting = true
        Task {
            defer { isConnecting = false }
            do {
                let credential = try await T3SignIn.run { NSWorkspace.shared.open($0) }
                try credential.save(to: AppPaths.credential)
                guard let connection = credential.connection() else { return }
                await brain.use(connection)
                watch(connection)
                problem = nil
                NSApp.activate()
                getReady()
            } catch { problem = error.localizedDescription }
        }
    }

    private func watch(_ connection: T3Connection) {
        overview = Overview(connection: connection)
        isConnected = true
    }

    private func signOut() {
        try? FileManager.default.removeItem(at: AppPaths.credential)
        (overview, isConnected) = (nil, false)
    }

    /// Uses the time while someone is talking to wake the brain and look at every machine.
    private func getReady() {
        Task { [overview] in
            guard let overview else { return }
            await overview.refresh()
            _ = await overview.report(patience: 6)
            contacts = await overview.contacts()
            // Pick up a new nickname.
            if let now = contacts.first(where: { $0.thread == contact?.thread }) { contact = now }
        }
        Task { [brain] in await brain?.wakeIfAsleep() }
    }

    private func wake(_ brain: Brain) async throws {
        let thread = try await brain.prepare()
        if isRehearsal { return }
        UserDefaults.standard.set(thread, forKey: "thread")
        UserDefaults.standard.set(Brain.instructionsVersion, forKey: "instructions")
    }

    // MARK: Talking

    /// Starts recording until `stopListening()`. In hands-free mode it's listening already, so this only
    /// makes the bot stop talking.
    func startListening() {
        guard let ears, let mouth, brain != nil, !(phase == .listening && call == nil) else { return }
        if case .loading = phase { return }
        cutIn(mouth)
        if call != nil { return settle() }
        do {
            try ears.start { [meter] level in Task { @MainActor in meter.level = level } }
            problem = nil
            phase = .listening
            getReady()
        } catch { fail(error) }
    }

    func stopListening() {
        guard phase == .listening, call == nil, let ears, let mouth, let brain else { return }
        meter.level = 0
        guard let audio = ears.stop() else { return settle() }
        phase = .thinking
        let began = Timing()
        turn = Task {
            do {
                let text = try await ears.words(in: audio)
                try Task.checkCancellation()
                if text.isEmpty { return settle() }
                reply(to: text, mouth, brain, began)
            } catch {
                if !Task.isCancelled { fail(error) }
            }
        }
    }

    func stopTalking() {
        guard let mouth else { return }
        cutIn(mouth)
        // Whatever comes next is a new thought.
        if case .stillTalking = interruption { interruption = .talkedOver(heard: "") }
        settle()
    }

    /// The one big button: talk, send, or stop, whichever makes sense now.
    func primaryAction() {
        switch phase {
        case .ready: startListening()
        case .listening: call == nil ? stopListening() : setHandsFree(false)
        case .thinking, .speaking: stopTalking()
        case .loading, .broken: break
        }
    }

    /// Stops a reply part way, and remembers how far it got so the brain knows too.
    private func cutIn(_ mouth: Mouth) {
        switch phase {
        case .thinking where lines.last?.isUser == true: interruption = .stillTalking
        case .thinking, .speaking:
            let heard = mouth.heardOfReply
            interruption = .talkedOver(heard: heard)
            if let last = lines.last, !last.isUser, !heard.isEmpty, heard.count < last.text.count, last.text.hasPrefix(heard) {
                lines[lines.count - 1].text = heard + " …"
            }
        default: break
        }
        interrupt(mouth)
    }

    private func interrupt(_ mouth: Mouth) {
        turn?.cancel()
        ears?.close()
        mouth.stop()
        isHearingSpeech = false
    }

    /// Nothing is going on: wait for the hotkey, or for someone to talk in hands-free mode.
    private func settle() {
        isHearingSpeech = false
        phase = call == nil ? .ready : .listening
        if !news.isEmpty { announce() }
    }

    // MARK: Hands-free

    func setHandsFree(_ on: Bool) {
        guard let mouth, let ears, brain != nil, on != isHandsFree else { return }
        isHandsFree = on
        if on {
            getReady()
            // A hotkey recording under way makes way for the open line.
            if phase == .listening { interrupt(mouth) }
            call = Task {
                do {
                    let (sound, feed) = AsyncStream.makeStream(of: [Float].self)
                    defer { feed.finish() }
                    try await mouth.answer { feed.yield($0) }
                    if Task.isCancelled { return }
                    if phase == .ready || phase == .listening { settle() }
                    try await listen(to: sound, ears, mouth)
                } catch {
                    if !Task.isCancelled { fail(error) }
                }
            }
        } else {
            call?.cancel()
            call = nil
            mouth.lower(false)
            mouth.hangUp()
            meter.level = 0
            if phase == .listening { settle() }
        }
    }

    /// Takes a call over a pretend line, for the self-test.
    func takeCall(from sound: AsyncStream<[Float]>, _ ears: Ears, _ mouth: Mouth, _ brain: Brain, _ overview: Overview?) {
        (self.ears, self.mouth, self.brain, self.overview) = (ears, mouth, brain, overview)
        (isHandsFree, phase, isRehearsal) = (true, .listening, true)
        call = Task {
            do { try await listen(to: sound, ears, mouth) } catch { if !Task.isCancelled { fail(error) } }
        }
    }

    /// Listens for as long as the line is open, also while the bot thinks and talks.
    private func listen(to sound: AsyncStream<[Float]>, _ ears: Ears, _ mouth: Mouth) async throws {
        var detector = ears.detector()
        var lastHeard = Date()
        var text = ""
        // How much voice it takes before the next check, and how much of it came while the bot talked.
        var checkAt = TurnDetector.enoughVoice, overlap: Float = 0
        // Whether what we're hearing is really someone talking to the bot.
        var isSure = false
        // How loud the last person to say something was. While the bot thinks or talks, only a voice about
        // that loud can cut in. A TV across the room is quieter, and what leaks through of the bot's own
        // voice is far quieter still.
        var usual: Float = 0.25
        var isFaint: Bool { (mouth.isTalking || phase == .thinking) && detector.loudness < max(0.08, usual * 0.7) }
        func forget() {
            detector.reset()
            (text, isSure, isHearingSpeech) = ("", false, false)
            mouth.lower(false)
        }
        /// Words from someone other than the bot. While it talks, they also have to be worth stopping for.
        func words() async throws -> String {
            if isFaint { return "" }
            let heard = try await ears.words(in: detector.turn)
            // Once the bot is quiet, a voice is a person, even if they repeat what it just said.
            let isItself = detector.voice - overlap < TurnDetector.enoughVoice && Manners.isEcho(heard, of: mouth.recentWords)
            return isItself || mouth.isTalking && !Manners.isCuttingIn(heard) ? "" : heard
        }
        for await chunk in sound {
            meter.level = Microphone.level(chunk)
            detector.push(chunk)
            while let step = try await detector.next() {
                try Task.checkCancellation()
                if step == .started { (checkAt, overlap) = (TurnDetector.enoughVoice, 0) }
                if mouth.isTalking { overlap = detector.voice }
                switch step {
                case .silence: break
                case .started, .talking:
                    if !isFaint { mouth.lower(true) }
                    // Keep checking, until it's clear that they mean it.
                    if !isSure, detector.silence == 0, detector.voice >= checkAt {
                        checkAt = detector.voice + 0.9
                        isSure = try await !words().isEmpty
                    }
                case .paused:
                    text = try await words()
                    if text.isEmpty { forget() } else { isSure = true }
                }
                if isSure, !isHearingSpeech {
                    lastHeard = Date()
                    if case .loading = phase { forget(); continue }
                    cutIn(mouth)
                    problem = nil
                    isHearingSpeech = true
                    phase = .listening
                    getReady()
                }
                let wait = Manners.soundsUnfinished(text) ? pause.midSentence : pause.rawValue
                // Two minutes is plenty for one turn, and stops a noisy room from going on forever.
                let isTooLong = Double(detector.turn.count) > Ears.rate * 120
                if isSure, detector.isTalking, detector.silence >= wait || isTooLong {
                    if isTooLong { text = try await words() }
                    let said = text
                    if !said.isEmpty { usual = detector.loudness }
                    forget()
                    if let brain, !said.isEmpty { reply(to: said, mouth, brain, Timing()) } else { settle() }
                }
            }
            if phase == .listening, !detector.isTalking, Date().timeIntervalSince(lastHeard) > 300 {
                problem = "I turned hands-free off after five quiet minutes."
                return setHandsFree(false)
            }
        }
    }

    // MARK: Threads

    /// Sends what the user says next to this thread, or back to T3Bot when it's nil.
    func talk(to new: Overview.Contact?) {
        contact = new
        lastPassedOn = Date()
    }

    private func watchThreads(_ brain: Brain) async {
        guard watcher == nil else { return }
        let watcher = Watcher(
            saved: UserDefaults.standard.data(forKey: "watches"), look: { try await brain.look(at: $0) },
            save: { UserDefaults.standard.set($0, forKey: "watches") },
            tell: { [weak self] in await self?.heard($0) })
        self.watcher = watcher
        await watcher.start()
    }

    private func heard(_ item: Watcher.News) {
        news.append(item)
        // Never talk over someone. It waits until they and T3Bot are done.
        if phase == .ready || phase == .listening && call != nil && !isHearingSpeech { settle() }
    }

    private func announce() {
        guard let mouth, let brain, let item = news.first else { return }
        phase = .thinking
        turn = Task {
            do {
                try await say(mouth, isNews: true) { try await brain.announce(item, onEvent: $0) }
                await mouth.finish()
                try Task.checkCancellation()
                settle()
            } catch {
                if !Task.isCancelled { news = []; fail(error) }
            }
        }
    }

    private func carryOut(_ orders: [Order], _ mouth: Mouth, _ brain: Brain) async {
        for order in orders {
            switch order {
            case .back: contact = nil
            case .watch(let thread): await watcher?.add(thread)
            case .name(let new): rename(new)
            case .icon(Look.originalIcon): useOriginalIcon()
            case .icon(let place):
                do {
                    let new = try await Look.icon(from: place)
                    try Look.save(new)
                    show(Look.savedIcon())
                } catch {
                    problem = error.localizedDescription
                    mouth.say("Sorry, that picture didn't work.")
                }
            case .tell(let thread, let message):
                let isSame = contact?.thread == thread
                var to = isSame ? contact : contacts.first { $0.thread == thread }
                if to == nil { to = await overview?.contacts().first { $0.thread == thread } }
                let name = to?.name ?? "that thread"
                do {
                    try await brain.tell(thread, message)
                    talk(to: to ?? .init(thread: thread, name: name, machine: ""))
                    lines.append(.init(isUser: false, text: Brain.sentLine(message, to: name)))
                    phase = .speaking
                    mouth.say(isSame ? "Sent." : "Sent to \(name).")
                    await watcher?.add(thread)
                } catch {
                    problem = error.localizedDescription
                    mouth.say("Sorry, I couldn't send that to \(name).")
                }
            }
        }
    }

    // MARK: Answering

    private func reply(to text: String, _ mouth: Mouth, _ brain: Brain, _ began: Timing) {
        phase = .thinking
        problem = nil
        var timing = began
        // Tell them straight away that they were heard.
        Self.heardSound?.play()
        timing.mark("heard")
        turn = Task { [timing] in
            do {
                try await converse(text, mouth, brain, timing)
                try await wake(brain)
                await mouth.finish()
                try Task.checkCancellation()
                settle()
            } catch {
                // When someone interrupted, they own the state now.
                if !Task.isCancelled { fail(error) }
            }
        }
    }

    /// Asks the brain and speaks each sentence as soon as it is written.
    private func converse(_ text: String, _ mouth: Mouth, _ brain: Brain, _ started: Timing) async throws {
        var text = text
        let interruption = interruption
        self.interruption = nil
        if case .stillTalking = interruption, let before = lines.popLast() { text = before.text + " " + text }
        lines.append(.init(isUser: true, text: text))
        // After a long break they've likely forgotten who they were talking to.
        if Date().timeIntervalSince(lastPassedOn) > 15 * 60 { contact = nil }
        let outcome = try await say(mouth, started) { [overview, contact, name, text] onEvent in
            let name = name == Look.originalName ? nil : name
            let report = await overview?.report()
            do {
                return try await brain.ask(text, overview: report, talkingTo: contact, named: name, after: interruption, onEvent: onEvent)
            } catch is T3Connection.SignedOut {
                self.signOut()
                await brain.use(nil)
                return try await brain.ask(text, talkingTo: contact, named: name, after: interruption, onEvent: onEvent)
            }
        }
        // Talking over the bot now must not stop a message half way.
        await Task { await carryOut(outcome.orders, mouth, brain) }.value
    }

    /// Speaks each sentence of the brain's reply as soon as it is written.
    @discardableResult
    private func say(
        _ mouth: Mouth, _ started: Timing = Timing(), isNews: Bool = false,
        _ ask: @escaping (@escaping @Sendable (Brain.Event) -> Void) async throws -> Brain.Outcome
    ) async throws -> Brain.Outcome {
        var timing = started
        mouth.startReply()
        let question = lines.count - 1
        let isSilent = isNews && !speaksUp
        var isAnswering = false
        let (events, feed) = AsyncStream.makeStream(of: Brain.Event.self)
        let asking = Task {
            defer { feed.finish() }
            return try await ask { feed.yield($0) }
        }
        // The sound already told them they were heard, so only speak up about a wait that's truly long.
        let filler = Task {
            if isNews { return }
            try await Task.sleep(for: .seconds(6))
            mouth.say("Still on it.")
        }
        defer {
            filler.cancel()
            asking.cancel()
        }
        // Ends early when this turn is cancelled, because the stream then finishes.
        for await event in events {
            try Task.checkCancellation()
            filler.cancel()
            guard case .sentence(let sentence) = event else { continue }
            if !isNews, sentence.hasPrefix(Brain.notForMe) {
                lines.remove(at: question)
                break
            }
            phase = .speaking
            if isAnswering {
                lines[lines.count - 1].text += " " + sentence
            } else {
                isAnswering = true
                lines.append(.init(isUser: false, text: sentence))
                // It's out now, so being interrupted doesn't bring it up again.
                if isNews { news.removeFirst() }
                if isSilent { continue }
                timing.mark("answer written")
                mouth.say(sentence) { [timing] in
                    var timing = timing
                    timing.mark("speaking")
                    timing.save()
                }
                continue
            }
            if !isSilent { mouth.say(sentence) }
        }
        try Task.checkCancellation()
        let outcome = try await asking.value
        switch outcome.status {
        case "completed": break
        case "waiting": mouth.say("I need your answer in T3 Code before I can carry on.")
        default: throw T3Error("The brain stopped before it finished. Its thread in T3 Code says why.")
        }
        if isNews, !isAnswering { news.removeFirst() }
        return outcome
    }

    private func fail(_ error: Error) {
        problem = error.localizedDescription
        mouth?.say("Sorry, something went wrong.")
        // Stay out of hands-free, or a lasting fault would repeat itself out loud.
        phase = .thinking
        setHandsFree(false)
        settle()
    }

    // MARK: Settings

    func choose(model id: String) {
        guard let model = models.first(where: { $0.id == id }), let brain, id != modelId else { return }
        let previous = modelId
        modelId = id
        Task {
            do {
                try await brain.use(model)
                UserDefaults.standard.set(id, forKey: "model")
                problem = nil
            } catch {
                modelId = previous
                problem = "I couldn't switch brains. If it's busy, try again when it's done."
            }
        }
    }

    func rename(_ new: String) {
        name = Look.tidy(new)
        Look.name = name
    }

    func useOriginalIcon() {
        try? Look.save(nil)
        show(nil)
    }

    /// The Dock shows the new icon while the app is open. The one in Finder is part of the app's
    /// signature, so it stays.
    private func show(_ new: NSImage?) {
        icon = new
        NSApp.applicationIconImage = new
    }

    func choose(voice name: String) {
        guard let mouth, name != voice else { return }
        voice = name
        UserDefaults.standard.set(name, forKey: "voice")
        interrupt(mouth)
        phase = .speaking
        turn = Task {
            try? await mouth.setVoice(name)
            if Task.isCancelled { return }
            mouth.say("Hi, I'm \(name).")
            await mouth.finish()
            if !Task.isCancelled { settle() }
        }
    }

    /// Let go of the hotkey while a new one is being recorded, so pressing it doesn't start a turn.
    func pauseHotkey() { hotkey = nil }

    func choose(shortcut new: Shortcut?) {
        guard let new, new != shortcut else { _ = register(shortcut); return }
        if register(new) {
            shortcut = new
            Shortcut.saved = new
            problem = nil
        } else {
            _ = register(shortcut)
            problem = "macOS wouldn't give me \(new.label), so I kept \(shortcut.label)."
        }
    }

    private func register(_ shortcut: Shortcut) -> Bool {
        hotkey = nil
        hotkey = Hotkey(
            shortcut,
            onPress: { [weak self] in MainActor.assumeIsolated { self?.startListening() } },
            onRelease: { [weak self] in MainActor.assumeIsolated { self?.stopListening() } })
        return hotkey != nil
    }

    func newConversation() {
        guard let brain, let mouth else { return }
        interrupt(mouth)
        contact = nil
        lines = []
        problem = nil
        phase = .loading("Starting a new conversation…")
        turn = Task {
            await brain.forgetConversation()
            do {
                try await wake(brain)
                settle()
            } catch { fail(error) }
        }
    }
}
