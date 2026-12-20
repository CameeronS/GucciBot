import AVFoundation
import SwiftUI
import GucciBotCore

/// The whole loop: talk, and hear T3 Code answer.
@MainActor
final class Bot: ObservableObject {
    enum Phase: Equatable { case loading(String), ready, listening, dictating, transcribing, thinking, speaking, broken(String) }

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
    @Published private(set) var shortcut = Shortcut.saved
    @Published private(set) var hasMicrophoneAccess = true
    /// Never saved, so the microphone is never open just because the app started.
    @Published private(set) var isHandsFree = false
    @Published private(set) var isMicrophoneMuted = false
    @Published private(set) var isHearingSpeech = false
    /// Whether T3 Code has approved a direct connection, which makes everything quicker.
    @Published private(set) var isConnected = false
    @Published private(set) var isConnecting = false
    /// The thread the user's words go to, or nil when they're talking to GucciBot itself.
    @Published private(set) var contact: Overview.Contact?
    @Published private(set) var contacts: [Overview.Contact] = []
    @Published var speaksUp = UserDefaults.standard.object(forKey: "speaksUp") as? Bool ?? true {
        didSet { UserDefaults.standard.set(speaksUp, forKey: "speaksUp") }
    }
    /// Every bot the user has. Only the current one hears them, and the rest below is about that one.
    @Published private(set) var roster: Roster
    /// The chosen icons by bot. A bot without one wears its own face.
    @Published private(set) var icons: [String: NSImage]
    var name: String { roster.current.name }
    var voice: String { roster.current.voice }
    var icon: NSImage? { icons[roster.currentId] }
    var color: Color { roster.current.faceColor }
    let meter = Meter()
    // Keep unsent text and images with the bot the user was addressing.
    private var drafts: [String: ChatDraft] = [:]
    var draft: ChatDraft {
        if let saved = drafts[roster.currentId] { return saved }
        let new = ChatDraft()
        new.onStart = { [weak self] in self?.getReady() }
        drafts[roster.currentId] = new
        return new
    }
    @Published var pause = Pause(rawValue: UserDefaults.standard.double(forKey: "replyPause")) ?? .normal {
        didSet { UserDefaults.standard.set(pause.rawValue, forKey: "replyPause") }
    }

    private struct Answer { let to: String, from: String, text: String, aloud: Bool }
    /// An order that couldn't be carried out, until the bot that wrote it hears why.
    private struct Undelivered { let to: String, why: String, canRetry: Bool, input: Brain.Input, aloud: Bool }

    private static let heardSound: NSSound? = {
        let sound = NSSound(named: "Pop")
        sound?.volume = 0.35
        return sound
    }()

    private var ears: Ears?
    private var dictationInput: (any DictationInput)?
    private var mouth: Mouth?
    private var client: T3Client?
    /// The bots that have been talked to since the app started.
    private var brains: [String: Brain] = [:]
    private var brain: Brain?
    /// Changes to how bots look in T3 Code, one after the other.
    private var shelving: Task<Void, Never>?
    private var looks: [String: String] = [:]
    private var filedUntil = Date.distantPast
    /// The bot the user asked for, once the current one is done talking.
    private var putThrough: String?
    private var hotkey: Hotkey?
    private var overview: Overview?
    private var watcher: Watcher?
    private var news = Pending<Watcher.News>()
    /// What bots answered each other, until the one who asked can tell the user.
    private var answers = Pending<Answer>()
    /// Messages between bots since the user last spoke. Without a limit they could chat forever.
    private var exchanges = 0
    private static let mostExchanges = 6
    private var undelivered: [Undelivered] = []
    /// How often each bot started over, so what arrives late from an old conversation isn't told to the new one.
    private var restarts: [String: Int] = [:]
    /// A bot gets one go at mending an order by itself each time the user asks for something, so it can't
    /// go round in circles. After that it hears what failed along with the user's next words.
    private var hasRetried = false
    /// What the app has asked, or is asking, the user to say yes to.
    private var deletion: Deletion? { didSet { waitingForAnswer?.cancel(); waitingForAnswer = nil } }
    private var waitingForAnswer: Task<Void, Never>?
    private var lastPassedOn = Date.distantPast
    private var turn: Task<Void, Never>?
    /// The open line in hands-free mode. It runs from start to end, alongside every reply.
    private var call: Task<Void, Never>?
    private var interruption: Brain.Interruption?
    private var isRehearsal = false

    init(loading: Bool = true) {
        let saved = loading ? Look.savedRoster() : Roster(Profile(name: Look.originalName, voice: Mouth.defaultVoice))
        roster = saved
        icons = Dictionary(uniqueKeysWithValues: saved.bots.compactMap { bot in Look.savedIcon(of: bot.id).map { (bot.id, $0) } })
        isRehearsal = !loading
        if loading { Task { await load() } }
    }

    #if DEBUG
    func show(_ name: String, _ icon: NSImage?, others: [String]) {
        roster.current.name = name
        icons[roster.currentId] = icon
        for other in others {
            let job = ["Chef": "Plan meals and recipes", "Coach": "Plan weekly workouts"][other] ?? ""
            roster.add(name: other, job: job, voices: [])
        }
    }

    func show(_ phase: Phase, _ lines: [Brain.Line], _ handsFree: Bool, muted: Bool = false,
              connected: Bool = true, microphone: Bool = true) {
        (self.phase, self.lines, isHandsFree) = (phase, lines, handsFree)
        hasMicrophoneAccess = microphone
        isMicrophoneMuted = muted
        isConnected = connected
        models = BrainModel.available()
        modelId = BrainModel.preferred(from: models, saved: nil)?.id ?? ""
        voices = [voice, "Alfie", "Zoey"]
        contacts = connected ? [
            .init(thread: .init(id: "1"), name: "Dashboard", machine: "This Mac"),
            .init(thread: .init(id: "2"), name: "Login screen", machine: "This Mac"),
            .init(thread: .init(id: "3", environment: "studio"), name: "Release checklist", machine: "Studio"),
        ] : []
        meter.reset()
        if (phase == .listening || phase == .dictating) && !muted {
            for value: Float in [0, 0.1, 0.28, 0.6, 0.34, 0.95, 0.53, 0.3, 0.16, 0.32, 0.67, 0.85, 0.4, 0.16, 0.45, 0.3, 0.15, 0] {
                meter.level = value
            }
        }
    }

    /// Lets a test chat with a bot for real, without a microphone.
    func chat(with brain: Brain, _ mouth: Mouth, _ client: T3Client, _ overview: Overview) {
        (self.brain, self.mouth, self.client, self.overview) = (brain, mouth, client, overview)
        brains[roster.currentId] = brain
        phase = .ready
    }
    #endif

    func load() async {
        phase = .loading("Starting up…")
        showInDock()
        do {
            var client = try T3Client()
            let connection = T3Credential.load(from: AppPaths.credential)?.connection()
            client.connection = connection
            self.client = client
            models = BrainModel.available()
            guard let model = model(for: roster.current) else {
                throw T3Error("I can't find a provider that's ready in T3 Code. Set one up there, then try again.")
            }
            modelId = model.id

            hasMicrophoneAccess = await AVCaptureDevice.requestAccess(for: .audio)
            phase = .loading("Getting the voice ready…")
            let mouth = try await Mouth.load(voice: voice)
            self.mouth = mouth
            voices = mouth.voices
            if hasMicrophoneAccess {
                phase = .loading("Getting speech recognition ready…")
                ears = try await Ears.load { [weak self] fraction in
                    Task { @MainActor in
                        guard let self, case .loading = self.phase, self.ears == nil, fraction < 1 else { return }
                        self.phase = .loading("Getting speech recognition ready… \(Int(fraction * 100))%")
                    }
                }
            }
            phase = .loading("Waking up the brain…")
            brains = [:]
            let brain = try brain(of: roster.current)
            try await wake(brain)
            if let connection, T3Credential.load(from: AppPaths.credential) != nil { watch(connection) }
            lines = (try? await brain.history()) ?? []
            self.brain = brain
            if hasMicrophoneAccess, !register(shortcut) {
                problem = "macOS wouldn't give me \(shortcut.label). Pick another hotkey in settings."
            }
            phase = .ready
            getReady()
            roster.bots.forEach { shelve($0.id) }
            await watchThreads(brain)
        } catch { phase = .broken(error.localizedDescription) }
    }

    // MARK: Connection

    /// Asks the user, in the browser, to let GucciBot talk to T3 Code directly.
    func connect() {
        guard !isConnecting, brain != nil else { return }
        isConnecting = true
        Task {
            defer { isConnecting = false }
            do {
                let credential = try await T3SignIn.run { NSWorkspace.shared.open($0) }
                try credential.save(to: AppPaths.credential)
                guard let connection = credential.connection() else { return }
                await use(connection)
                watch(connection)
                roster.bots.forEach { shelve($0.id) }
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

    private func signOut() async {
        if !isRehearsal { try? FileManager.default.removeItem(at: AppPaths.credential) }
        (overview, isConnected) = (nil, false)
        await use(nil)
    }

    private func use(_ connection: T3Connection?) async {
        client?.connection = connection
        for brain in brains.values { await brain.use(connection) }
    }

    /// Uses the time while someone is talking or typing to wake the brain and look at every machine.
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
        let thread: String
        do { thread = try await brain.prepare() } catch is T3Connection.SignedOut {
            // The approval ran out or was taken back. Carry on the slower way.
            await signOut()
            thread = try await brain.prepare()
        }
        let taught = await brain.taught
        // The user may have moved on to another bot by now.
        guard let id = brains.first(where: { $0.value === brain })?.key else { return }
        edit(id) { ($0.thread, $0.taught) = (thread, taught) }
        shelve(id)
    }

    // MARK: Bots

    /// Shows the bot in T3 Code under its own name and face, in the group with the others. It's only for
    /// looks, so when it fails it waits until the next time.
    private func shelve(_ id: String) {
        guard !isRehearsal, let connection = client?.connection, let bot = roster[id], let thread = bot.thread else { return }
        let last = shelving
        shelving = Task {
            await last?.value
            guard let bot = roster[id] else { return }
            let group = UserDefaults.standard.string(forKey: "group") ?? UUID().uuidString.lowercased()
            UserDefaults.standard.set(group, forKey: "group")
            let shelf = Shelf(connection, group: group)
            do {
                if bot.placed != thread {
                    try await shelf.place(thread)
                    edit(id) { $0.placed = thread }
                }
                // Drawing the face is quick, but not worth doing after every reply.
                let look = "\(thread) \(bot.name) \(bot.color) \(icons[id].map { "\(ObjectIdentifier($0))" } ?? "")"
                if looks[id] == look { return }
                looks[id] = look
                let face = try Look.saveFace(bot, icons[id])
                let shown = "\(thread) \(bot.name) \(face)"
                if bot.shown == shown { return }
                try await shelf.label(Look.folder(of: id), name: bot.name, icon: face)
                try await shelf.rename(thread, bot.name)
                edit(id) { $0.shown = shown }
            } catch {
                looks[id] = nil
                NSLog("GucciBot couldn't tidy up \(bot.name) in T3 Code: \(error.localizedDescription)")
            }
        }
    }

    /// Puts threads the bots just started with the rest of their project. Only looks a little way back, so
    /// the user can put them somewhere else later.
    private func fileWork() {
        guard !isRehearsal, let connection = client?.connection, let group = UserDefaults.standard.string(forKey: "group") else { return }
        let last = shelving, names = roster.bots.map(\.name)
        shelving = Task {
            await last?.value
            let since = max(filedUntil, Date().addingTimeInterval(-900)), now = Date()
            do {
                try await Shelf(connection, group: group).fileWork(startedAfter: since, by: names)
                filedUntil = now
            } catch { NSLog("GucciBot couldn't file a new thread in T3 Code: \(error.localizedDescription)") }
        }
    }

    private func edit(_ id: String, _ change: (inout Profile) -> Void) {
        guard var bot = roster[id] else { return }
        change(&bot)
        if bot != roster[id] { roster[id] = bot; save() }
    }

    private func save() { if !isRehearsal { Look.save(roster) } }

    private func model(for bot: Profile) -> BrainModel? { BrainModel.preferred(from: models, saved: bot.model) }

    private func brain(of bot: Profile) throws -> Brain {
        if let known = brains[bot.id] { return known }
        guard let client, let model = model(for: bot) else { throw T3Error("I can't find a brain for \(bot.name).") }
        let folder = isRehearsal ? AppPaths.brain : Look.folder(of: bot.id)
        try LeanWorkspace.prepare(folder)
        let new = Brain(
            client: client, model: model, threadId: bot.thread, taught: bot.taught,
            title: bot.name, job: bot.job, folder: folder)
        brains[bot.id] = new
        return new
    }

    /// Makes a bot and returns its id, or nil when there's already one with that name.
    func make(_ name: String, job: String = "", voice: String? = nil) -> String? {
        let name = Look.tidy(name)
        guard !name.isEmpty, roster.named(name) == nil else { return nil }
        // Ogres and pirates are fun to pick, but not to get by surprise.
        let everyday = voices.filter { !$0.contains(" ") && $0 != "Azgorath" }
        let new = roster.add(name: name, job: job.trimmingCharacters(in: .whitespacesAndNewlines), voice: voice, voices: everyday)
        save()
        return new.id
    }

    /// Puts the user through to another bot. It stays quiet: the window shows who they've got, and by voice
    /// the bot they came from has just said so.
    func switchTo(_ id: String) {
        guard let mouth, brain != nil, id != roster.currentId, let next = roster[id] else { return }
        interrupt(mouth)
        phase = .loading("Getting \(next.name)…")
        turn = Task {
            do {
                _ = try await bring(id, mouth)
                try Task.checkCancellation()
                settle()
            } catch {
                if !Task.isCancelled { fail(error) }
            }
        }
    }

    /// Makes this the current bot. Finishes even when the turn that asked for it is cancelled, so
    /// the name, voice and conversation always belong together.
    private func bring(_ id: String, _ mouth: Mouth) async throws -> Brain {
        guard let next = roster[id] else { throw T3Error("That bot is gone.") }
        let new = try brain(of: next)
        callOffDeletion("The user moved on to another bot.")
        if id != roster.currentId, let old = drafts[roster.currentId] {
            old.destination = old.isEmpty && !old.isImporting ? nil : contact
        }
        (contact, interruption, putThrough, problem) = (drafts[id]?.destination, nil, nil, nil)
        roster.choose(id)
        save()
        (brain, lines) = (new, [])
        modelId = model(for: next)?.id ?? ""
        showInDock()
        await Task {
            try? await mouth.setVoice(next.voice)
            let before = (try? await new.history()) ?? []
            if roster.currentId == id { lines = before }
        }.value
        // A new bot takes a few seconds to start thinking, so begin right away.
        Task { try? await wake(new) }
        return new
    }

    func delete(_ id: String) {
        guard roster.bots.count > 1, let bot = roster[id] else { return }
        if id == roster.currentId, let other = roster.others.first { switchTo(other.id) }
        // Without a thread there's nothing to put away.
        let old = brains[id] ?? (bot.thread == nil ? nil : try? brain(of: bot))
        brains[id] = nil
        if putThrough == id { putThrough = nil }
        answers.removeAll { $0.to == id }
        undelivered.removeAll { $0.to == id }
        roster.remove(id)
        icons[id] = nil
        drafts[id] = nil
        if !isRehearsal { try? Look.save(nil, for: id) }
        save()
        Task { [shelving, isRehearsal, connection = client?.connection] in
            await old?.forgetConversation()
            await shelving?.value
            let folder = Look.folder(of: id)
            if let connection, !isRehearsal, folder != AppPaths.brain {
                try? await Shelf(connection, group: "").putAway(folder)
            }
        }
    }

    // MARK: Dictation

    var isDictating: Bool { phase == .dictating || phase == .transcribing }
    var canDictate: Bool { phase == .ready && hasMicrophoneAccess && !isHandsFree && !draft.isSending }

    func startDictation() {
        if let ears { beginDictation(ears) }
    }

    /// The chat mic only edits a draft. In particular, releasing the global hotkey must never send it.
    func beginDictation(_ input: any DictationInput) {
        guard canDictate else { return }
        do {
            try input.start { [weak self] level in
                Task { @MainActor in
                    if self?.phase == .dictating { self?.meter.level = level }
                }
            }
        } catch {
            draft.problem = error.localizedDescription
            return
        }
        dictationInput = input
        draft.problem = nil
        draft.dictation = ""
        phase = .dictating
        turn = Task { [draft] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(850))
                guard !Task.isCancelled else { return }
                guard let audio = input.nextPreview() else { continue }
                if let words = try? await input.words(in: audio), !Task.isCancelled,
                   !words.isEmpty, words != draft.dictation {
                    draft.dictation = words
                }
            }
        }
    }

    func finishDictation() {
        guard phase == .dictating, let input = dictationInput else { return }
        let preview = turn
        preview?.cancel()
        dictationInput = nil
        meter.reset()
        let audio = input.stop()
        phase = .transcribing
        turn = Task { [draft] in
            var words = ""
            do {
                await preview?.value
                try Task.checkCancellation()
                words = if let audio { try await input.words(in: audio) } else { "" }
                try Task.checkCancellation()
            } catch {
                if Task.isCancelled { return }
                draft.problem = error.localizedDescription
            }
            if !words.isEmpty {
                draft.dictation = words
            } else if draft.dictation?.isEmpty == false {
                draft.problem = "I couldn’t finish transcribing. Check the preview before sending."
            } else if draft.problem == nil {
                draft.problem = "I didn’t hear any words. Try dictating again."
            }
            draft.text = draft.displayText
            draft.dictation = nil
            settle()
        }
    }

    func cancelDictation() {
        guard isDictating else { return }
        discardDictation()
        settle()
    }

    private func discardDictation() {
        turn?.cancel()
        _ = dictationInput?.stop()
        dictationInput = nil
        meter.reset()
        draft.dictation = nil
    }

    // MARK: Talking

    /// Starts recording until `stopListening()`. In hands-free mode it's listening already, so this only
    /// makes the bot stop talking.
    func startListening() {
        guard !isDictating, let ears, let mouth, brain != nil, !(phase == .listening && call == nil) else { return }
        if case .loading = phase { return }
        if call != nil { toldEverything() }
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
        meter.reset()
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
        // They asked for quiet and can read it, so don't start over.
        toldEverything()
        cutIn(mouth)
        // Whatever comes next is a new thought.
        if case .stillTalking = interruption { interruption = .talkedOver(heard: "") }
        settle()
    }

    /// The one big button: talk, send, or stop, whichever makes sense now.
    func primaryAction() {
        switch phase {
        case .ready: startListening()
        case .dictating: finishDictation()
        case .transcribing: break
        case .listening: isHandsFree ? hangUp() : stopListening()
        case .thinking, .speaking: stopTalking()
        case .loading, .broken: break
        }
    }

    /// Stops a reply part way, and remembers how far it got so the brain knows too.
    private func cutIn(_ mouth: Mouth) {
        switch phase {
        case .thinking where lines.last?.isUser == true && lines.last?.input == .spoken: interruption = .stillTalking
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
        if isDictating { discardDictation() }
        turn?.cancel()
        // Until the bot is done talking, they may not know what they'd be saying yes to.
        if phase == .thinking || phase == .speaking || mouth.isTalking { callOffDeletion("The user cut in.") }
        // News or an answer they talked over before it made a sound comes up again later.
        let heard = !mouth.heardOfReply.isEmpty
        news.stopped(heard: heard)
        answers.stopped(heard: heard)
        draft.isSending = false
        ears?.close()
        mouth.stop()
        isHearingSpeech = false
    }

    private func toldEverything() {
        news.stopped(heard: true)
        answers.stopped(heard: true)
    }

    /// Nothing is going on: wait for the hotkey, or for someone to talk in hands-free mode.
    private func settle() {
        isHearingSpeech = false
        phase = call == nil ? .ready : .listening
        // Anything else said now could make their yes mean something else.
        if deletion != nil { return waitForAnswer() }
        if let id = putThrough {
            putThrough = nil
            if roster[id] != nil, id != roster.currentId { return switchTo(id) }
        }
        if !hasRetried, undelivered.contains(where: { $0.to == roster.currentId && $0.canRetry }) { retry() }
        else if answers.waiting.contains(where: { $0.to == roster.currentId }) { passOnAnswer() } else if !news.waiting.isEmpty { announce() }
    }

    // MARK: Deleting by voice

    /// Says something in the app's own words, such as the question whether to delete these bots.
    private func talk(about asked: Deletion, _ sentences: [String], _ mouth: Mouth, aloud: Bool) {
        deletion = asked
        lines.append(.init(isUser: false, text: sentences.joined(separator: " ")))
        if aloud {
            phase = .speaking
            sentences.forEach { mouth.say($0) }
        }
    }

    /// A yes long after the question is probably about something else.
    private func waitForAnswer() {
        if waitingForAnswer != nil { return }
        waitingForAnswer = Task {
            do {
                try await Task.sleep(for: .seconds(30))
                // They may be answering right now.
                while phase != .ready, phase != .listening || call == nil || isHearingSpeech { try await Task.sleep(for: .seconds(1)) }
            } catch { return }
            callOffDeletion("The user didn't answer.")
            settle()
        }
    }

    private func callOffDeletion(_ reason: String) {
        guard let asked = deletion else { return }
        deletion = nil
        report(asked, reason)
    }

    private func report(_ asked: Deletion, _ reason: String) {
        undelivered.append(.init(to: asked.speaker, why: "Deleting \(asked.names) wasn't carried out. \(reason)", canRetry: false, input: .spoken, aloud: false))
    }

    /// Takes the user's words when they answer the question, and returns whether they did.
    private func answer(_ text: String, _ mouth: Mouth, _ input: Brain.Input) -> Bool {
        guard let asked = deletion, asked.speaker == roster.currentId, input.images.isEmpty else { return false }
        let answer = asked.answer(text), aloud = input == .spoken || isHandsFree
        if answer == .other { return false }
        problem = nil
        phase = .thinking
        lines.append(.init(isUser: true, text: text, input: input))
        if input != .spoken { draft.clear() }
        turn = Task {
            mouth.startReply()
            let words = answer == .yes ? "Okay, deleting \(asked.names)." : "Please say yes if I should delete \(asked.names)."
            talk(about: asked, [words], mouth, aloud: aloud)
            await mouth.finish()
            // They can still stop it while the bot says so.
            if Task.isCancelled { return }
            if answer == .yes {
                deletion = nil
                asked.bots.forEach { delete($0.id) }
            }
            settle()
        }
        return true
    }

    // MARK: Hands-free

    func setHandsFree(_ on: Bool) {
        guard !isDictating, let mouth, let ears, brain != nil, on != isHandsFree else { return }
        isHandsFree = on
        if on {
            getReady()
            // A hotkey recording under way makes way for the open line.
            if phase == .listening { interrupt(mouth) }
            openMicrophone(ears, mouth)
        } else {
            isMicrophoneMuted = false
            closeMicrophone(mouth)
            if phase == .listening { settle() }
        }
    }

    func hangUp() {
        guard isHandsFree else { return }
        if phase == .thinking || phase == .speaking { stopTalking() }
        setHandsFree(false)
    }

    /// Mute releases the microphone and the current partial utterance. Playback can continue.
    func toggleMute() {
        guard isHandsFree, let ears, let mouth else { return }
        isMicrophoneMuted.toggle()
        if isMicrophoneMuted {
            closeMicrophone(mouth)
            // The call stays active, including the usual quiet timeout.
            call = Task {
                try? await Task.sleep(for: .seconds(300))
                if !Task.isCancelled { endQuietCall() }
            }
            speakUpWhenQuiet()
        } else {
            call?.cancel()
            openMicrophone(ears, mouth)
        }
    }

    private func openMicrophone(_ ears: Ears, _ mouth: Mouth) {
        call = Task {
            do {
                try Task.checkCancellation()
                let (sound, feed) = AsyncStream.makeStream(of: [Float].self)
                defer { feed.finish() }
                try await mouth.answer { feed.yield($0) }
                try Task.checkCancellation()
                if phase == .ready || phase == .listening { settle() }
                try await listen(to: sound, ears, mouth)
            } catch {
                if !Task.isCancelled { fail(error) }
            }
        }
    }

    private func closeMicrophone(_ mouth: Mouth) {
        call?.cancel()
        call = nil
        mouth.lower(false)
        mouth.hangUp()
        meter.reset()
        isHearingSpeech = false
    }

    private func endQuietCall() {
        problem = "I turned hands-free off after five quiet minutes."
        setHandsFree(false)
    }

    /// Takes a call over a pretend line, for the self-test.
    func takeCall(from sound: AsyncStream<[Float]>, _ ears: Ears, _ mouth: Mouth, _ brain: Brain, _ overview: Overview?, _ client: T3Client) {
        self.client = client
        models = BrainModel.available()
        (self.ears, self.mouth, self.brain, self.overview) = (ears, mouth, brain, overview)
        (isHandsFree, phase) = (true, .listening)
        voices = mouth.voices
        brains[roster.currentId] = brain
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
        // A yes from the TV must not delete anything either.
        var isFaint: Bool { (mouth.isTalking || phase == .thinking || deletion != nil) && detector.loudness < max(0.08, usual * 0.7) }
        func forget() {
            detector.reset()
            (text, isSure, isHearingSpeech) = ("", false, false)
            mouth.lower(false)
        }
        /// Words from someone other than the bot. While it talks, they also have to be worth stopping for.
        func words() async throws -> String {
            if isFaint { return "" }
            let heard = try await ears.words(in: detector.turn)
            try Task.checkCancellation()
            // Once the bot is quiet, a voice is a person, even if they repeat what it just said.
            let isItself = detector.voice - overlap < TurnDetector.enoughVoice && Manners.isEcho(heard, of: mouth.recentWords)
            return isItself || mouth.isTalking && !Manners.isCuttingIn(heard) ? "" : heard
        }
        for await chunk in sound {
            try Task.checkCancellation()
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
                return endQuietCall()
            }
        }
    }

    // MARK: Threads

    /// Sends what the user says next to this thread, or back to GucciBot when it's nil.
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
        news.add(item)
        speakUpWhenQuiet()
    }

    /// Never talk over someone. News waits until they and the bot are done.
    private func speakUpWhenQuiet() {
        if phase == .ready || phase == .listening && call != nil && !isHearingSpeech { settle() }
    }

    private func announce() {
        guard let mouth, let brain, let item = news.waiting.first else { return }
        phase = .thinking
        turn = Task {
            do {
                try await say(mouth, aloud: speaksUp, unasked: { self.news.written(aloud: self.speaksUp) }) { try await brain.announce(item, onEvent: $0) }
                await mouth.finish()
                try Task.checkCancellation()
                toldEverything()
                settle()
            } catch {
                if !Task.isCancelled { news.removeAll(); fail(error) }
            }
        }
    }

    /// Gives a message to another bot, which thinks about it on its own while the user carries on.
    private func send(_ message: String, from sender: Profile, to receiver: Profile, images: [ChatImage], aloud: Bool) {
        exchanges += 1
        let before = restarts[sender.id]
        Task {
            let answer: String
            do {
                let other = try brain(of: receiver)
                let outcome: Brain.Outcome
                do {
                    outcome = try await other.receive(message, from: sender.name, named: receiver.name, images: images)
                } catch is T3Connection.SignedOut {
                    await signOut()
                    outcome = try await other.receive(message, from: sender.name, named: receiver.name, images: images)
                }
                try? await wake(other)
                // Anything else needs the user to be there.
                let allowed = outcome.orders.filter {
                    switch $0 { case .watch, .name, .icon, .voice, .job: true; default: false }
                }
                if let mouth { await carryOut(allowed, from: receiver.id, mouth, other, aloud: false) }
                // Say what it wanted done, so the bot that asked can offer it to the user.
                let wanted = outcome.orders.compactMap { order -> String? in
                    switch order {
                    case .tell(let thread, let words): "to pass on to thread \(thread.id): “\(words)”"
                    case .send(let name, let words): "to send a message to \(name): “\(words)”"
                    case .switch(let name): "to put the user through to \(name)"
                    case .delete(let name): "to delete \(name)"
                    default: nil
                    }
                }
                let more = wanted.isEmpty ? "" : "It wanted \(wanted.joined(separator: ", and ")), which it can only do when the user asks it."
                let said = [outcome.speech.hasPrefix(Brain.notForMe) ? "" : outcome.speech, more]
                    .filter { !$0.isEmpty }.joined(separator: " ")
                answer = switch outcome.status {
                case "completed": said.isEmpty ? "It's done, without anything to add." : said
                case "waiting": "It's waiting for the user's answer in its thread in T3 Code."
                default: "It stopped before it finished."
                }
            } catch { answer = "It couldn't be reached: \(error.localizedDescription)" }
            if restarts[sender.id] == before {
                answers.add(.init(to: sender.id, from: receiver.name, text: answer, aloud: aloud))
            }
            // Someone who switched to the other bot meanwhile sees what it was asked and what it said.
            if roster.currentId == receiver.id, phase == .ready || phase == .listening,
               let now = try? await brains[receiver.id]?.history(), roster.currentId == receiver.id,
               phase == .ready || phase == .listening { lines = now }
            speakUpWhenQuiet()
        }
    }

    private func passOnAnswer() {
        guard let mouth, let brain, let answer = answers.waiting.first(where: { $0.to == roster.currentId }) else { return }
        let speaker = roster.currentId
        phase = .thinking
        turn = Task {
            do {
                let outcome = try await say(mouth, aloud: answer.aloud, unasked: { self.answers.written(aloud: answer.aloud) { $0.to == speaker } }) {
                    try await brain.hear(answer.text, from: answer.from, onEvent: $0)
                }
                await Task { await carryOut(outcome.orders, from: speaker, mouth, brain, aloud: answer.aloud) }.value
                await mouth.finish()
                try Task.checkCancellation()
                toldEverything()
                settle()
            } catch {
                // Drop it, or a lasting fault would bring it up forever.
                if !Task.isCancelled { answers.removeAll { $0.to == speaker }; fail(error) }
            }
        }
    }

    /// Tells the bot which of its orders didn't work, and carries out what it does instead.
    private func retry() {
        guard let mouth, let brain else { return }
        let speaker = roster.currentId, failed = undelivered.filter { $0.to == speaker && $0.canRetry }
        guard let first = failed.first else { return }
        undelivered.removeAll { $0.to == speaker && $0.canRetry }
        hasRetried = true
        let aloud = failed.contains { $0.aloud }
        phase = .thinking
        turn = Task {
            do {
                let outcome = try await say(mouth, aloud: aloud, unasked: {}) {
                    try await brain.report(failed.map(\.why), onEvent: $0)
                }
                // It's still the same request, so images go with whatever it sends now.
                await Task { await carryOut(outcome.orders, from: speaker, mouth, brain, input: first.input, aloud: aloud) }.value
                await mouth.finish()
                try Task.checkCancellation()
                settle()
            } catch {
                if !Task.isCancelled { fail(error) }
            }
        }
    }

    private func carryOut(
        _ orders: [Order], from speaker: String, _ mouth: Mouth, _ brain: Brain,
        input: Brain.Input = .spoken, aloud: Bool
    ) async {
        // A delivery already under way finishes even if the user interrupts or switches
        // bots. Its confirmation must not change the new conversation or resume playback.
        let owner = turn, before = restarts[speaker]
        if await brain.isSignedOut { await signOut() }
        fileWork()
        var stillHere: Bool { roster.currentId == speaker && owner?.isCancelled != true && !isDictating }
        var isTalking: Bool { isDictating || (phase == .listening && (call == nil || isHearingSpeech)) }
        /// Every order that doesn't work ends here. The user hears of it wherever they are now, and the bot
        /// that wrote it hears why, so it can try again or tell them.
        func refuse(_ line: String, _ reason: String, said: String, canRetry: Bool = true) {
            let from = roster[speaker]?.name ?? "A bot"
            problem = stillHere ? reason : "\(from): \(reason)"
            // Never talk over them, or into a recording. The bot brings it up in its next reply instead.
            if aloud, !isTalking { mouth.say("Sorry, \(stillHere ? "I" : from) \(said).") }
            let why = "\(line) wasn't carried out. \(reason)"
                + (canRetry ? "" : " It may have arrived all the same, so don't send it again unless the user agrees.")
                + (aloud && isTalking ? " The user hasn't heard about this yet, so tell them." : "")
            if restarts[speaker] != before { return }
            undelivered.append(.init(to: speaker, why: why, canRetry: canRetry, input: input, aloud: aloud))
        }
        // An icon or voice right after a new bot is for that bot.
        var subject = speaker
        for order in orders {
            switch order {
            case .back: if stillHere { contact = nil }
            case .watch(let thread):
                // Look once, so a wrong id isn't watched in silence for a day. A thread that can't be
                // reached right now may still be there, so it's watched all the same.
                do { _ = try await brain.look(at: thread) } catch let error as T3Error where error.isMissingThread {
                    refuse("(watch \(thread.id))", error.message, said: "couldn't find that thread to keep an eye on")
                    continue
                } catch {}
                await watcher?.add(thread)
            case .name(let new): rename(new, speaker)
            case .delete: break // All at once below, as one question.
            case .job(let job):
                edit(speaker) { $0.job = job }
                await brain.change(job: job, isKnown: true)
            case .create(let name, let job):
                guard let id = make(name, job: job) else {
                    problem = "You already have a bot called \(name)."
                    continue
                }
                subject = id
                // The job is its first task, from the bot that made it, so it starts now.
                if let sender = roster[speaker], let new = roster[id], !new.job.isEmpty {
                    send(new.job, from: sender, to: new, images: input.images, aloud: aloud)
                }
            case .switch(let name):
                guard let next = roster.named(Look.tidy(name)) else {
                    refuse("(switch \(name))", "There's no bot called \(name).", said: "couldn't find \(name)")
                    continue
                }
                if stillHere { putThrough = next.id }
            case .icon(Look.originalIcon): setIcon(nil, subject)
            case .icon(let place):
                do {
                    let new = try await Look.icon(from: place, in: Look.folder(of: speaker))
                    setIcon(new, subject)
                } catch {
                    problem = error.localizedDescription
                    if aloud, !isTalking { mouth.say("Sorry, that picture didn't work.") }
                }
            case .voice(let name):
                guard let new = Voices.named(name) else {
                    refuse("(voice \(name))", "There's no voice called \(name).", said: "couldn't find that voice")
                    continue
                }
                edit(subject) { $0.voice = new }
                await mouth.finishMaking()
                // Another bot gets its voice when the user is put through to it.
                guard subject == roster.currentId else { continue }
                try? await mouth.setVoice(new)
                if aloud, stillHere {
                    phase = .speaking
                    mouth.say("How's this?")
                }
            case .send(let name, let message):
                guard let sender = roster[speaker], let to = roster.named(Look.tidy(name)), to.id != speaker else {
                    refuse("(send \(name))", "There's no other bot called \(name).", said: "couldn't find \(name)")
                    continue
                }
                guard !message.isEmpty else {
                    refuse("(send \(name))", "There was no message after the line to send to \(to.name).",
                           said: "couldn't send that to \(to.name)")
                    continue
                }
                guard exchanges < Self.mostExchanges else {
                    let warning = "We've gone back and forth a lot, so I'll stop here unless you want more."
                    if aloud, !isTalking { mouth.say(warning) } else { problem = warning }
                    return
                }
                if stillHere {
                    lines.append(.init(isUser: false, text: Brain.sentLine(message, to: to.name)))
                    if aloud {
                        phase = .speaking
                        mouth.say("Sent to \(to.name).")
                    }
                }
                send(message, from: sender, to: to, images: input.images, aloud: aloud)
            case .tell(let thread, let message):
                // A rehearsal only owns the bots it just created. Never route a misheard
                // test utterance to one of the user's existing T3 Code conversations.
                guard !isRehearsal else { continue }
                let isSame = contact?.thread == thread
                var to = isSame ? contact : contacts.first { $0.thread == thread }
                if to == nil { to = await overview?.contacts().first { $0.thread == thread } }
                let name = to?.name ?? "that thread"
                let line = "(tell \(thread.id)\(thread.environment.map { " on \($0)" } ?? ""))"
                guard !message.isEmpty else {
                    refuse(line, "There was no message after the line to send to \(name).", said: "couldn't send that to \(name)")
                    continue
                }
                do {
                    try await brain.tell(thread, message, input: input)
                    guard stillHere else { await watcher?.add(thread); continue }
                    talk(to: to ?? .init(thread: thread, name: name, machine: ""))
                    lines.append(.init(isUser: false, text: Brain.sentLine(message, to: name)))
                    if aloud {
                        phase = .speaking
                        mouth.say(isSame ? "Sent." : "Sent to \(name).")
                    }
                    await watcher?.add(thread)
                } catch {
                    // Anything but a missing thread, such as a timeout, could mean it did arrive.
                    refuse(line, error.localizedDescription, said: "couldn't send that to \(name)",
                           canRetry: (error as? T3Error)?.isMissingThread == true)
                }
            }
        }
        let doomed = orders.compactMap { if case .delete(let name) = $0 { name } else { nil } }
        if doomed.isEmpty { return }
        let line = doomed.map { "(delete \($0))" }.joined(separator: " ")
        var bots: [Profile] = []
        for name in doomed {
            guard let bot = roster.named(Look.tidy(name)) else {
                return refuse(line, "There's no bot called \(name).", said: "couldn't find \(name)")
            }
            if bot.id == speaker { return refuse(line, "A bot can't delete itself.", said: "can't delete myself") }
            if !bots.contains(bot) { bots.append(bot) }
        }
        let asked = Deletion(of: bots, by: speaker)
        if stillHere, !isTalking { return talk(about: asked, asked.question, mouth, aloud: aloud) }
        if restarts[speaker] == before { report(asked, "The user was busy, so they haven't been asked.") }
    }

    // MARK: Answering

    var canSubmit: Bool {
        phase == .ready || (phase == .listening && isHandsFree && !isHearingSpeech)
    }

    func submit() {
        guard canSubmit, draft.canSend, let mouth, let brain else { return }
        if !draft.images.isEmpty {
            guard isConnected else { problem = "Connect to T3 Code in Settings to send images."; return }
            guard contact?.thread.environment == nil else {
                problem = "T3 Code can only send images to threads on this Mac."
                return
            }
        }
        draft.isSending = true
        reply(to: draft.text.trimmingCharacters(in: .whitespacesAndNewlines), mouth, brain, Timing(), input: .typed(draft.images))
    }

    func dismissProblem() { problem = nil }

    private func reply(
        to text: String, _ mouth: Mouth, _ brain: Brain, _ began: Timing, input: Brain.Input = .spoken
    ) {
        if answer(text, mouth, input) { return }
        callOffDeletion("The user didn't say yes.")
        phase = .thinking
        problem = nil
        var timing = began
        // Tell them straight away that they were heard.
        if input == .spoken && !isRehearsal { Self.heardSound?.play() }
        timing.mark("heard")
        turn = Task { [timing] in
            do {
                var brain = brain
                // They started talking before the last bot had put them through.
                if let id = putThrough, id != roster.currentId, roster[id] != nil { brain = try await bring(id, mouth) }
                try Task.checkCancellation()
                try await converse(text, mouth, brain, timing, input)
                try await wake(brain)
                await mouth.finish()
                try Task.checkCancellation()
                settle()
            } catch {
                // When someone interrupted, they own the state now.
                if !Task.isCancelled {
                    if case .typed = input {
                        draft.isSending = false
                        problem = error.localizedDescription
                        settle()
                    } else { fail(error) }
                }
            }
        }
    }

    /// Asks the brain and speaks each sentence as soon as it is written.
    private func converse(
        _ text: String, _ mouth: Mouth, _ brain: Brain, _ started: Timing, _ input: Brain.Input
    ) async throws {
        var text = text
        exchanges = 0
        hasRetried = false
        let speaker = roster.current, others = roster.others
        let failed = undelivered.filter { $0.to == speaker.id }.map(\.why)
        undelivered.removeAll { $0.to == speaker.id }
        let interruption = interruption
        self.interruption = nil
        if case .stillTalking = interruption, input == .spoken, let before = lines.popLast() { text = before.text + " " + text }
        let line = Brain.Line(isUser: true, text: text, input: input)
        if input == .spoken { lines.append(line) }
        // After a long break they've likely forgotten who they were talking to.
        if input == .spoken, Date().timeIntervalSince(lastPassedOn) > 15 * 60 { contact = nil }
        let aloud = input == .spoken || isHandsFree
        let addressed = contact?.thread
        let outcome = try await say(mouth, started, aloud: aloud, line: line) { [overview, contact, text] onEvent in
            let name = speaker.name == Look.originalName ? nil : speaker.name
            let report = await overview?.report()
            do {
                return try await brain.ask(text, input: input, overview: report, talkingTo: contact, named: name, voice: speaker.voice, others: others, undelivered: failed, after: interruption, onEvent: onEvent)
            } catch is T3Connection.SignedOut {
                await self.signOut()
                guard input.images.isEmpty else { throw T3Error("Reconnect to T3 Code in Settings to send images.") }
                return try await brain.ask(text, input: input, talkingTo: contact, named: name, voice: speaker.voice, others: others, undelivered: failed, after: interruption, onEvent: onEvent)
            }
        }
        // Bots rarely say (back), so one that answers for itself has the user back. They may have picked
        // another thread or bot while it was thinking.
        if outcome.isForBot, roster.currentId == speaker.id, contact?.thread == addressed { contact = nil }
        // Talking over the bot now must not stop a message half way.
        await Task { await carryOut(outcome.orders, from: speaker.id, mouth, brain, input: input, aloud: aloud) }.value
    }

    /// Speaks each sentence of the brain's reply as soon as it is written. `unasked` is for what the user
    /// didn't just ask about, and runs once they've been told.
    @discardableResult
    private func say(
        _ mouth: Mouth, _ started: Timing = Timing(), aloud: Bool = true, unasked: (() -> Void)? = nil,
        line: Brain.Line? = nil,
        _ ask: @escaping (@escaping @Sendable (Brain.Event) -> Void) async throws -> Brain.Outcome
    ) async throws -> Brain.Outcome {
        var timing = started
        mouth.startReply()
        let isSilent = !aloud, isNews = unasked != nil
        var isAnswering = false
        let (events, feed) = AsyncStream.makeStream(of: Brain.Event.self)
        let asking = Task {
            defer { feed.finish() }
            return try await ask { feed.yield($0) }
        }
        // The sound already told them they were heard, so only speak up about a wait that's truly long.
        let filler = Task {
            if isNews || isSilent { return }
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
            if case .submitted = event, let line {
                lines.append(line)
                draft.clear()
                continue
            }
            guard case .sentence(let sentence) = event else { continue }
            if let line, sentence.hasPrefix(Brain.notForMe) {
                if line.input == .spoken { lines.removeAll { $0.id == line.id } }
                break
            }
            if !isSilent { phase = .speaking }
            if isAnswering {
                lines[lines.count - 1].text += " " + sentence
            } else {
                isAnswering = true
                lines.append(.init(isUser: false, text: sentence))
                // It's out now, so being interrupted doesn't bring it up again.
                unasked?()
                if isSilent { continue }
                timing.mark("answer written")
                mouth.say(sentence) { [timing, isRehearsal] in
                    guard !isRehearsal else { return }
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
        case "waiting":
            let request = "I need your answer in T3 Code before I can carry on."
            if isSilent { problem = request } else { mouth.say(request) }
        default: throw T3Error("The brain stopped before it finished. Its thread in T3 Code says why.")
        }
        if !isAnswering { unasked?() }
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
        let previous = modelId, bot = roster.currentId
        modelId = id
        Task {
            do {
                try await brain.use(model)
                edit(bot) { $0.model = id }
                problem = nil
            } catch {
                if roster.currentId == bot { modelId = previous }
                problem = "I couldn't switch brains. If it's busy, try again when it's done."
            }
        }
    }

    func rename(_ new: String, _ id: String? = nil) {
        let id = id ?? roster.currentId, new = Look.tidy(new)
        if new.isEmpty { return }
        if let other = roster.named(new), other.id != id { problem = "You already have a bot called \(new)."; return }
        edit(id) { $0.name = new }
        shelve(id)
    }

    /// Has the bot read its instructions again, now with another job.
    func change(job new: String, of id: String) {
        let new = new.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let bot = roster[id], new != bot.job else { return }
        edit(id) { $0.job = new }
        guard id == roster.currentId, isUsable, let brain, let mouth else {
            // It hears about it the next time the user talks to it.
            Task { [brain = brains[id]] in await brain?.change(job: new, isKnown: false) }
            return
        }
        interrupt(mouth)
        phase = .loading("Telling \(bot.name)…")
        turn = Task {
            await brain.change(job: new, isKnown: false)
            do {
                try await wake(brain)
                try Task.checkCancellation()
                settle()
            } catch {
                if !Task.isCancelled { fail(error) }
            }
        }
    }

    func useOriginalIcon() { setIcon(nil, roster.currentId) }

    func chooseIcon(_ result: Result<URL, Error>, for id: String) {
        Task {
            do {
                let url = try result.get()
                let reading = url.startAccessingSecurityScopedResource()
                defer { if reading { url.stopAccessingSecurityScopedResource() } }
                setIcon(try await Look.icon(from: url.path), id)
            } catch { problem = error.localizedDescription }
        }
    }

    private func setIcon(_ new: NSBitmapImageRep?, _ id: String) {
        guard roster[id] != nil else { return }
        if !isRehearsal {
            do { try Look.save(new, for: id) }
            catch { problem = error.localizedDescription; return }
        }
        icons[id] = new.map { rep in
            let image = NSImage(size: rep.size)
            image.addRepresentation(rep)
            return image
        }
        shelve(id)
        showInDock()
    }

    /// The Dock shows the current bot while the app is open. The icon in Finder is part of the app's
    /// signature, so it stays.
    private func showInDock() {
        if isRehearsal { return }
        var image = icon
        if image == nil, color != BotFace.shell {
            let side = 512.0
            image = ImageRenderer(content: BotFace(mood: .awake, color: color).face(at: 1).frame(width: side, height: side)).nsImage
        }
        NSApp.applicationIconImage = image
    }

    func choose(voice name: String) {
        guard let mouth, name != voice else { return }
        edit(roster.currentId) { $0.voice = name }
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
        (contact, deletion) = (nil, nil)
        interrupt(mouth)
        // Nothing of the old conversation belongs in the new one.
        let id = roster.currentId
        (interruption, putThrough) = (nil, nil)
        restarts[id, default: 0] += 1
        answers.removeAll { $0.to == id }
        undelivered.removeAll { $0.to == id }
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
