import AVFoundation
import CryptoKit
import PhononTTS
import GucciBotCore

/// Speaks sentences in order, starting each one while it is still being generated.
@MainActor
final class Mouth {
    static let defaultVoice = "Harper"
    let voices: [String]
    var voice: String { tts.voice }
    private let tts: Phonon
    private let player = StreamPlayer()
    private var tasks: [Task<Void, Never>] = []
    private var sentences: [String] = []
    private var replyStart = 0

    private init(tts: Phonon) {
        self.tts = tts
        voices = tts.voices.filter { $0 != "default" }.sorted()
    }

    static func load(voice: String) async throws -> Mouth {
        let models = try await VoiceModel.installed()
        let mouth = Mouth(tts: try await Phonon.load(models: models, language: .english))
        try await mouth.setVoice(voice)
        return mouth
    }

    func setVoice(_ name: String) async throws {
        if voices.contains(name) { try await tts.setVoice(name) }
    }

    func say(_ sentence: String, onStart: (@Sendable () -> Void)? = nil) {
        let previous = tasks.last
        let number = sentences.count
        sentences.append(sentence)
        tasks.append(Task { [tts, player] in
            await previous?.value
            if Task.isCancelled { return }
            var started = false
            do {
                for try await chunk in tts.stream(sentence) {
                    if Task.isCancelled { return }
                    if !started { started = true; onStart?() }
                    player.enqueue(chunk, of: number)
                }
            } catch { NSLog("GucciBot could not speak: \(error)") }
        })
    }

    /// Waits until everything queued has its sound, so another voice no longer changes it.
    func finishMaking() async { await tasks.last?.value }

    /// Waits until everything queued has actually been heard.
    func finish() async {
        await finishMaking()
        while player.isPlaying, !Task.isCancelled { try? await Task.sleep(for: .milliseconds(50)) }
    }

    /// Whether it's talking or about to.
    var isTalking: Bool { player.isPlaying }

    func startReply() { replyStart = sentences.count }

    /// The sentences of this reply that were heard, including the one being said now.
    var heardOfReply: String {
        let reached = min(player.reached + 1, sentences.count)
        return reached > replyStart ? sentences[replyStart..<reached].joined(separator: " ") : ""
    }

    /// What it's saying now, with the sentences around it, to tell its own voice from someone else's.
    var recentWords: String {
        let now = player.reached
        return sentences.indices.filter { (now - 2...now + 1).contains($0) }.map { sentences[$0] }.joined(separator: " ")
    }

    /// Opens the microphone on the same line as the voice, which is what lets macOS remove the voice
    /// from what the microphone hears. It stays open, through every reply, until `hangUp()`.
    func answer(_ onSound: @escaping @Sendable ([Float]) -> Void) async throws { try await player.openLine(onSound) }

    func hangUp() { player.closeLine() }

    /// Talks softly while it works out whether someone is cutting in.
    func lower(_ isLow: Bool) { player.setLow(isLow) }

    func stop() {
        tasks.forEach { $0.cancel() }
        tasks = []
        player.stop()
    }

    var isMuted: Bool {
        get { player.isMuted }
        set { player.isMuted = newValue }
    }

    func simulateSpeakerChange() { player.simulateChange() }

    /// The same speech as samples, for the self-test.
    func render(_ text: String) async throws -> [Float] { try await tts.synthesize(text) }
}

/// Plays audio as it arrives. When the speakers change, as they do when headphones come and go or a
/// headset's microphone closes, it carries on with whatever hasn't been heard yet.
final class StreamPlayer: @unchecked Sendable {
    private let queue = DispatchQueue(label: "guccibot.player")
    private let format = AVAudioFormat(standardFormatWithSampleRate: Phonon.sampleRate, channels: 1)!
    private var engine: AVAudioEngine?
    private var node = AVAudioPlayerNode()
    private var unheard: [(buffer: AVAudioPCMBuffer, sentence: Int)] = []
    private var lastReached = -1
    private var onSound: (@Sendable ([Float]) -> Void)?
    private var isLow = false
    private var devices: [AudioDeviceID] = []
    private var generation = 0
    private var observer: NSObjectProtocol?
    var isMuted = false { didSet { queue.async { self.engine?.mainMixerNode.outputVolume = self.isMuted ? 0 : 1 } } }

    var isPlaying: Bool { queue.sync { !unheard.isEmpty } }

    /// The number of the sentence being heard, or of the last one that was.
    var reached: Int { queue.sync { lastReached } }

    func openLine(_ onSound: @escaping @Sendable ([Float]) -> Void) async throws {
        try await withCheckedThrowingContinuation { done in
            queue.async { [self] in
                self.onSound = onSound
                done.resume(with: Result {
                    do { try start() } catch { self.onSound = nil; throw error }
                })
            }
        }
    }

    func closeLine() { queue.async { self.onSound = nil; if self.unheard.isEmpty { self.close() } else { self.speakersChanged() } } }

    func setLow(_ low: Bool) { queue.async { self.isLow = low; self.node.volume = self.volume } }

    private var volume: Float { isLow ? 0.3 : 1 }

    func enqueue(_ samples: [Float], of sentence: Int) {
        queue.async { [self] in
            guard !samples.isEmpty,
                  let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(samples.count))
            else { return }
            buffer.frameLength = AVAudioFrameCount(samples.count)
            samples.withUnsafeBufferPointer { buffer.floatChannelData![0].update(from: $0.baseAddress!, count: samples.count) }
            if engine?.isRunning != true, !restart() { return }
            unheard.append((buffer, sentence))
            schedule(buffer, sentence)
        }
    }

    func stop() {
        queue.async { [self] in
            unheard = []
            isLow = false
            guard onSound != nil, engine?.isRunning == true else { return close() }
            // Stay on the line.
            generation += 1
            node.stop()
            node.volume = volume
            node.play()
        }
    }

    /// Acts as if the speakers had just changed, for the self-test.
    func simulateChange() { queue.async { self.speakersChanged() } }

    private func schedule(_ buffer: AVAudioPCMBuffer, _ sentence: Int) {
        let scheduled = generation
        node.scheduleBuffer(buffer, completionCallbackType: .dataPlayedBack) { [self] _ in
            queue.async {
                guard scheduled == self.generation, !self.unheard.isEmpty else { return }
                self.unheard.removeFirst()
                if let now = self.unheard.first { self.lastReached = now.sentence }
            }
        }
        if unheard.count <= 1 { lastReached = sentence }
    }

    private func speakersChanged() {
        if onSound != nil, devices == Self.currentDevices(), resume() { return }
        close()
        // With nothing left to say, the next sentence opens the new speakers.
        if !unheard.isEmpty || onSound != nil, !restart() { unheard = [] }
    }

    /// Starting echo removal makes macOS rearrange its audio, which stops the line it just opened. Building
    /// a new one would set that off again, so pick the same one back up.
    private func resume() -> Bool {
        guard let engine, (try? engine.start()) != nil else { return false }
        generation += 1
        node.stop()
        unheard.forEach { schedule($0.buffer, $0.sentence) }
        node.play()
        return true
    }

    private static func currentDevices() -> [AudioDeviceID] {
        [kAudioHardwarePropertyDefaultInputDevice, kAudioHardwarePropertyDefaultOutputDevice].map { which in
            var address = AudioObjectPropertyAddress(
                mSelector: which, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
            var device = AudioDeviceID(), size = UInt32(MemoryLayout<AudioDeviceID>.size)
            AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &address, 0, nil, &size, &device)
            return device
        }
    }

    private func restart() -> Bool {
        do { try start(); return true } catch { NSLog("GucciBot could not open the speakers: \(error)"); return false }
    }

    private func start() throws {
        close()
        let new = AVAudioEngine()
        node = AVAudioPlayerNode()
        var speakers: AVAudioFormat?
        if let onSound {
            do {
                try new.inputNode.setVoiceProcessingEnabled(true)
                // Turning up quiet moments is how noise starts to sound like words.
                new.inputNode.isVoiceProcessingAGCEnabled = false
                new.inputNode.voiceProcessingOtherAudioDuckingConfiguration = .init(enableAdvancedDucking: false, duckingLevel: .min)
                // Ask now: once the engine has been put together, this comes back empty.
                let format = new.outputNode.outputFormat(forBus: 0)
                if format.sampleRate > 0, format.channelCount > 0 { speakers = format }
            } catch { NSLog("GucciBot has no echo removal here: \(error)") }
            try Microphone.listen(new.inputNode, onSound)
        }
        new.attach(node)
        new.connect(node, to: new.mainMixerNode, format: format)
        // Echo removal won't start on the connection the engine makes by itself.
        if let speakers { new.connect(new.mainMixerNode, to: new.outputNode, format: speakers) }
        new.mainMixerNode.outputVolume = isMuted ? 0 : 1
        devices = Self.currentDevices()
        try new.start()
        engine = new
        node.volume = volume
        unheard.forEach { schedule($0.buffer, $0.sentence) }
        node.play()
        observer = NotificationCenter.default.addObserver(
            forName: .AVAudioEngineConfigurationChange, object: new, queue: nil
        ) { [weak self, weak new] _ in
            self?.queue.async {
                // macOS also sends this while echo removal settles in, when nothing has stopped.
                if let self, let new, new === self.engine, !new.isRunning { self.speakersChanged() }
            }
        }
    }

    private func close() {
        generation += 1
        if let observer { NotificationCenter.default.removeObserver(observer) }
        observer = nil
        node.stop()
        if onSound != nil { engine?.inputNode.removeTap(onBus: 0) }
        engine?.stop()
        engine = nil
    }
}

/// Phonon 31M for Core ML, fetched once from its GitHub release and checked before use.
enum VoiceModel {
    private static let url = URL(string: "https://github.com/gradium-ai/xn-ptts/releases/download/v0.9.0/phonon-31m-en-coreml.zip")!
    private static let sha256 = "4019f3cda8e9922872243e5fdbcf33b359ff47f09b66050d7715f993450a4d14"

    static func installed() async throws -> URL {
        let folder = AppPaths.support.appending(path: "voice", directoryHint: .isDirectory)
        if PhononModels.isInstalled(at: folder) { return folder }
        let (zip, _) = try await URLSession.shared.download(from: url)
        defer { try? FileManager.default.removeItem(at: zip) }
        let digest = SHA256.hash(data: try Data(contentsOf: zip, options: .mappedIfSafe))
        guard digest.map({ String(format: "%02x", $0) }).joined() == sha256 else {
            throw T3Error("The voice download didn't match what I expected, so I didn't use it.")
        }
        let unpacked = AppPaths.support.appending(path: "voice-unpacking", directoryHint: .isDirectory)
        try? FileManager.default.removeItem(at: unpacked)
        defer { try? FileManager.default.removeItem(at: unpacked) }
        let unzip = Process()
        unzip.executableURL = URL(fileURLWithPath: "/usr/bin/ditto")
        unzip.arguments = ["-xk", zip.path, unpacked.path]
        try unzip.run()
        unzip.waitUntilExit()
        return try PhononModels.install(bundled: unpacked.appending(path: "phonon-31m-en"), to: folder)
    }
}

enum AppPaths {
    static let support = URL.applicationSupportDirectory.appending(path: "GucciBot", directoryHint: .isDirectory)
    static let credential = support.appending(path: "t3-code-sign-in.json")
    static let timings = support.appending(path: "timings.log")
    static let brain = support.appending(path: "brain", directoryHint: .isDirectory)
    static let bots = support.appending(path: "bots", directoryHint: .isDirectory)
}

/// How long each step of an answer took, kept on this Mac to find what's slow. Holds no words.
struct Timing: Sendable {
    private let start = Date()
    private var marks: [String] = []

    mutating func mark(_ step: String) {
        marks.append(String(format: "%@ %.2fs", step, Date().timeIntervalSince(start)))
    }

    func save() {
        let line = Data("\(start.formatted(.iso8601))  \(marks.joined(separator: ", "))\n".utf8)
        var log = (try? Data(contentsOf: AppPaths.timings)) ?? Data()
        if log.count > 100_000 { log = log.suffix(50_000) }
        try? (log + line).write(to: AppPaths.timings, options: .atomic)
    }
}
