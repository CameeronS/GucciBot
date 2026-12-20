import AVFoundation
import FluidAudio
import GucciBotCore

/// A recording can be previewed, then finished, without sending anything to a bot.
protocol DictationInput: Sendable {
    func start(onLevel: @escaping @Sendable (Float) -> Void) throws
    func nextPreview() -> [Float]?
    func stop() -> [Float]?
    func words(in audio: [Float]) async throws -> String
}

/// The microphone for dictation and the hotkey, and turning sound into text on this Mac.
/// All sound here is 16,000 samples a second, which is what the speech models expect.
final class Ears: DictationInput, @unchecked Sendable {
    static let rate = 16_000.0

    private let asr: AsrManager
    private let layers: Int
    private let vad: VadManager
    private let converter = AudioConverter()
    private let lock = NSLock()
    private var engine: AVAudioEngine?
    private var samples: [Float] = []
    private var needsPreview = false

    private init(asr: AsrManager, layers: Int, vad: VadManager) { (self.asr, self.layers, self.vad) = (asr, layers, vad) }

    static func load(progress: @escaping @Sendable (Double) -> Void) async throws -> Ears {
        let models = try await AsrModels.downloadAndLoad(version: .v2) { progress($0.fractionCompleted) }
        let vad = try await VadManager(config: VadConfig(defaultThreshold: TurnDetector.threshold))
        let ears = Ears(asr: AsrManager(config: .default, models: models), layers: models.version.decoderLayers, vad: vad)
        _ = try await ears.transcribe([Float](repeating: 0, count: 16_000)) // The first run is slow; do it now.
        return ears
    }

    /// Records until `stop()`.
    func start(onLevel: @escaping @Sendable (Float) -> Void) throws {
        close()
        lock.withLock { samples = []; needsPreview = false }
        // A new engine each time follows whichever microphone is current.
        let engine = AVAudioEngine()
        try Microphone.listen(engine.inputNode) { [weak self] chunk in
            let level = Microphone.level(chunk)
            onLevel(level)
            guard let self else { return }
            self.lock.withLock {
                self.samples += chunk
                if level > 0.05 { self.needsPreview = true }
            }
        }
        try engine.start()
        self.engine = engine
    }

    /// Skip repeat predictions during quiet pauses. The final pass still gets the entire recording.
    func nextPreview() -> [Float]? {
        lock.withLock {
            guard needsPreview else { return nil }
            needsPreview = false
            return samples
        }
    }

    /// Stops recording and returns what was heard, or nil when the key was only tapped.
    func stop() -> [Float]? {
        close()
        let recorded = lock.withLock {
            defer { samples = []; needsPreview = false }
            return samples
        }
        return Double(recorded.count) / Self.rate > 0.3 ? recorded : nil
    }

    func close() {
        engine?.inputNode.removeTap(onBus: 0)
        engine?.stop()
        engine = nil
    }

    func resample(_ audio: [Float], from rate: Double) throws -> [Float] { try converter.resample(audio, from: rate) }

    func detector() -> TurnDetector { TurnDetector(vad: vad) }

    /// What someone said, or nothing when there was no voice. Without this check the speech model turns
    /// a moment of plain room noise into "Yeah." or "Um".
    func words(in audio: [Float]) async throws -> String {
        var detector = detector()
        detector.push(audio + [Float](repeating: 0, count: VadManager.chunkSize))
        while detector.voice < TurnDetector.enoughVoice {
            try Task.checkCancellation()
            if try await detector.next() == nil { return "" }
        }
        try Task.checkCancellation()
        let text = try await transcribe(audio)
        // There was a voice, so nothing is wrong. Short words sometimes need more quiet before them.
        return text.isEmpty ? try await transcribe([Float](repeating: 0, count: 8_000) + audio) : text
    }

    private func transcribe(_ audio: [Float]) async throws -> String {
        // The model needs a second of audio, and hears last words better with silence after them.
        let padded = audio + [Float](repeating: 0, count: max(4_800, 16_000 - audio.count))
        var state = TdtDecoderState.make(decoderLayers: layers)
        return try await asr.transcribe(padded, decoderState: &state).text
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }
}

enum Microphone {
    /// Hands over everything the microphone hears, as one channel at the rate the speech models expect.
    static func listen(_ node: AVAudioInputNode, _ onSound: @escaping @Sendable ([Float]) -> Void) throws {
        let format = node.outputFormat(forBus: 0)
        guard format.sampleRate > 0, format.channelCount > 0,
              let one = AVAudioFormat(standardFormatWithSampleRate: format.sampleRate, channels: 1),
              let wanted = AVAudioFormat(standardFormatWithSampleRate: Ears.rate, channels: 1),
              let converter = AVAudioConverter(from: one, to: wanted)
        else { throw T3Error("I can't find a microphone.") }
        node.installTap(onBus: 0, bufferSize: 2048, format: format) { buffer, _ in
            // With echo removal on, the first channel is the clean voice and the rest are raw.
            guard let data = buffer.floatChannelData, buffer.frameLength > 0,
                  let input = AVAudioPCMBuffer(pcmFormat: one, frameCapacity: buffer.frameLength),
                  let output = AVAudioPCMBuffer(
                    pcmFormat: wanted, frameCapacity: AVAudioFrameCount(Double(buffer.frameLength) * Ears.rate / format.sampleRate) + 64)
            else { return }
            input.frameLength = buffer.frameLength
            input.floatChannelData![0].update(from: data[0], count: Int(buffer.frameLength))
            var isUsed = false
            converter.convert(to: output, error: nil) { _, status in
                status.pointee = isUsed ? .noDataNow : .haveData
                defer { isUsed = true }
                return isUsed ? nil : input
            }
            guard output.frameLength > 0 else { return }
            onSound(Array(UnsafeBufferPointer(start: output.floatChannelData![0], count: Int(output.frameLength))))
        }
    }

    /// Loudness from 0 to 1. -50 dB is quiet, -10 dB is loud.
    static func level(_ sound: [Float]) -> Float {
        let power = sound.reduce(0) { $0 + $1 * $1 } / Float(max(sound.count, 1))
        return min(1, max(0, (10 * log10(power + 1e-9) + 50) / 40))
    }
}

/// Follows a never-ending stream of sound and says when someone is talking. It only knows voices from
/// other sounds; whether they're done talking is up to whoever listens.
struct TurnDetector {
    enum Step { case silence, started, talking, paused }

    static let threshold: Float = 0.6
    /// Even a short "no" scores about 2. A cough, click or thump rarely gets past 1.4.
    static let enoughVoice: Float = 1.5

    /// Everything since just before they started talking.
    private(set) var turn: [Float] = []
    private(set) var isTalking = false
    /// How much of this turn is clearly a voice, in quarter seconds.
    private(set) var voice: Float = 0
    /// How long they've been quiet within this turn.
    private(set) var silence: TimeInterval = 0
    private var voiceless: TimeInterval = 0
    private var faint: TimeInterval = 0

    /// The loudest quarter second of this turn, from 0 to 1.
    private(set) var loudness: Float = 0

    private let vad: VadManager
    private var state = VadStreamState.initial()
    private var pending: [Float] = []
    private static let block = VadManager.chunkSize
    private static let blockLength = Double(VadManager.chunkSize) / Ears.rate

    init(vad: VadManager) { self.vad = vad }

    mutating func push(_ sound: [Float]) { pending += sound }

    /// Looks at the next quarter second, or returns nil when it needs more sound first.
    mutating func next() async throws -> Step? {
        guard pending.count >= Self.block else { return nil }
        let heard = Array(pending.prefix(Self.block))
        pending.removeFirst(Self.block)
        let result = try await vad.processStreamingChunk(heard, state: state)
        state = result.state
        let level = Microphone.level(heard)
        let isVoice = result.probability >= (isTalking ? Self.threshold - 0.15 : Self.threshold)

        turn += heard
        // Keep a little from before they started, so the first word isn't clipped.
        if !isTalking { turn = turn.suffix(Self.block * 3) }
        if isTalking || isVoice {
            voice += result.probability
            if isVoice { loudness = max(loudness, level) }
        }
        guard isTalking else {
            isTalking = isVoice
            return isVoice ? .started : .silence
        }
        let before = silence
        voiceless = isVoice ? 0 : voiceless + Self.blockLength
        // A much quieter voice is probably someone else, such as a TV. It can stretch a turn a little,
        // but mustn't keep it going.
        faint = level < loudness - 0.18 ? faint + Self.blockLength : 0
        silence = max(voiceless, faint - 1.5)
        return before < Self.shortPause && silence >= Self.shortPause ? .paused : .talking
    }

    mutating func reset() { (turn, isTalking, voice, silence, voiceless, faint, loudness) = ([], false, 0, 0, 0, 0, 0) }

    private static let shortPause = 0.5
}
