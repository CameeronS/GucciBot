import AVFoundation
import CryptoKit
import PhononTTS
import T3BotCore

/// Speaks sentences in order, starting each one while it is still being generated.
@MainActor
final class Mouth {
    static let defaultVoice = "Harper"
    let voices: [String]
    private let tts: Phonon
    private let player = StreamPlayer()
    private var tasks: [Task<Void, Never>] = []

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
        tasks.append(Task { [tts, player] in
            await previous?.value
            if Task.isCancelled { return }
            var started = false
            do {
                for try await chunk in tts.stream(sentence) {
                    if Task.isCancelled { return }
                    if !started { started = true; onStart?() }
                    player.enqueue(chunk)
                }
            } catch { NSLog("T3Bot could not speak: \(error)") }
        })
    }

    /// Waits until everything queued has actually been heard.
    func finish() async {
        await tasks.last?.value
        while player.isPlaying, !Task.isCancelled { try? await Task.sleep(for: .milliseconds(50)) }
    }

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
    private let queue = DispatchQueue(label: "t3bot.player")
    private let format = AVAudioFormat(standardFormatWithSampleRate: Phonon.sampleRate, channels: 1)!
    private var engine: AVAudioEngine?
    private var node = AVAudioPlayerNode()
    private var unheard: [AVAudioPCMBuffer] = []
    private var generation = 0
    private var observer: NSObjectProtocol?
    var isMuted = false

    var isPlaying: Bool { queue.sync { !unheard.isEmpty } }

    func enqueue(_ samples: [Float]) {
        queue.async { [self] in
            guard !samples.isEmpty,
                  let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(samples.count))
            else { return }
            buffer.frameLength = AVAudioFrameCount(samples.count)
            samples.withUnsafeBufferPointer { buffer.floatChannelData![0].update(from: $0.baseAddress!, count: samples.count) }
            if engine?.isRunning != true, !restart() { return }
            unheard.append(buffer)
            schedule(buffer)
        }
    }

    func stop() { queue.async { self.unheard = []; self.close() } }

    /// Acts as if the speakers had just changed, for the self-test.
    func simulateChange() { queue.async { self.speakersChanged() } }

    private func schedule(_ buffer: AVAudioPCMBuffer) {
        let scheduled = generation
        node.scheduleBuffer(buffer, completionCallbackType: .dataPlayedBack) { [self] _ in
            queue.async { if scheduled == self.generation, !self.unheard.isEmpty { self.unheard.removeFirst() } }
        }
    }

    private func speakersChanged() {
        close()
        // With nothing left to say, the next sentence opens the new speakers.
        if !unheard.isEmpty, !restart() { unheard = [] }
    }

    private func restart() -> Bool {
        close()
        let new = AVAudioEngine()
        node = AVAudioPlayerNode()
        new.attach(node)
        new.connect(node, to: new.mainMixerNode, format: format)
        new.mainMixerNode.outputVolume = isMuted ? 0 : 1
        do { try new.start() } catch { NSLog("T3Bot could not open the speakers: \(error)"); return false }
        engine = new
        unheard.forEach(schedule)
        node.play()
        observer = NotificationCenter.default.addObserver(
            forName: .AVAudioEngineConfigurationChange, object: new, queue: nil
        ) { [weak self] _ in self?.queue.async { self?.speakersChanged() } }
        return true
    }

    private func close() {
        generation += 1
        if let observer { NotificationCenter.default.removeObserver(observer) }
        observer = nil
        node.stop()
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
    static let support = URL.applicationSupportDirectory.appending(path: "T3Bot", directoryHint: .isDirectory)
    static let credential = support.appending(path: "t3-code-sign-in.json")
    static let timings = support.appending(path: "timings.log")
    static let brain = support.appending(path: "brain", directoryHint: .isDirectory)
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
