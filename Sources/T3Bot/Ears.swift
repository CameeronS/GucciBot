import AVFoundation
import FluidAudio
import T3BotCore

/// The microphone, and turning what it hears into text on this Mac.
final class Ears: @unchecked Sendable {
    /// Loudness from 0 to 1, many times a second, while the microphone is open.
    var onLevel: (@Sendable (Float) -> Void)?

    private let asr: AsrManager
    private let layers: Int
    private let vad: VadManager
    private let converter = AudioConverter()
    private let lock = NSLock()
    private var engine: AVAudioEngine?
    private var observer: NSObjectProtocol?
    private var endStream: (() -> Void)?
    private var samples: [Float] = []
    private var sampleRate = 48_000.0

    private init(asr: AsrManager, layers: Int, vad: VadManager) { (self.asr, self.layers, self.vad) = (asr, layers, vad) }

    static func load(progress: @escaping @Sendable (Double) -> Void) async throws -> Ears {
        let models = try await AsrModels.downloadAndLoad(version: .v2) { progress($0.fractionCompleted) }
        let vad = try await VadManager(config: VadConfig(defaultThreshold: 0.6))
        let ears = Ears(asr: AsrManager(config: .default, models: models), layers: models.version.decoderLayers, vad: vad)
        _ = try await ears.transcribe([Float](repeating: 0, count: 16_000), rate: 16_000) // The first run is slow; do it now.
        return ears
    }

    /// Records until `stop()`.
    func start() throws {
        lock.withLock { samples = [] }
        try open { [weak self] chunk in
            guard let self else { return }
            self.lock.withLock { self.samples.append(contentsOf: chunk) }
        }
    }

    /// Stops recording and returns what was heard, or nil when the key was only tapped.
    func stop() -> (audio: [Float], rate: Double)? {
        close()
        let recorded = lock.withLock { samples }
        return Double(recorded.count) / sampleRate > 0.3 ? (recorded, sampleRate) : nil
    }

    /// Keeps the microphone open and works out by itself when someone has finished talking.
    /// The stream ends if the microphone changes, so the caller can open the new one.
    func listen(pause: TimeInterval) throws -> (AsyncStream<[Float]>, TurnDetector) {
        let (stream, feed) = AsyncStream.makeStream(of: [Float].self)
        try open { feed.yield($0) }
        endStream = { feed.finish() }
        return (stream, detector(rate: sampleRate, pause: pause))
    }

    func detector(rate: Double, pause: TimeInterval) -> TurnDetector {
        TurnDetector(vad: vad, converter: converter, rate: rate, pause: pause)
    }

    func close() {
        if let observer { NotificationCenter.default.removeObserver(observer) }
        observer = nil
        engine?.inputNode.removeTap(onBus: 0)
        engine?.stop()
        engine = nil
        endStream?()
        endStream = nil
    }

    private func open(_ onChunk: @escaping @Sendable ([Float]) -> Void) throws {
        close()
        // A new engine each time follows whichever microphone is current.
        let engine = AVAudioEngine()
        let format = engine.inputNode.outputFormat(forBus: 0)
        guard format.sampleRate > 0, format.channelCount > 0 else { throw T3Error("I can't find a microphone.") }
        sampleRate = format.sampleRate
        engine.inputNode.installTap(onBus: 0, bufferSize: 2048, format: format) { [onLevel] buffer, _ in
            guard let data = buffer.floatChannelData, buffer.frameLength > 0 else { return }
            let chunk = Array(UnsafeBufferPointer(start: data[0], count: Int(buffer.frameLength)))
            onChunk(chunk)
            let power = chunk.reduce(0) { $0 + $1 * $1 } / Float(chunk.count)
            onLevel?(min(1, max(0, (10 * log10(power + 1e-9) + 50) / 40))) // -50 dB is quiet, -10 dB is loud.
        }
        try engine.start()
        self.engine = engine
        observer = NotificationCenter.default.addObserver(
            forName: .AVAudioEngineConfigurationChange, object: engine, queue: .main
        ) { [weak self] _ in self?.endStream?() }
    }

    func transcribe(_ audio: [Float], rate: Double) async throws -> String {
        let speech = rate == 16_000 ? audio : try converter.resample(audio, from: rate)
        // The model needs a second of audio, and hears last words better with silence after them.
        let padded = speech + [Float](repeating: 0, count: max(4_800, 16_000 - speech.count))
        var state = TdtDecoderState.make(decoderLayers: layers)
        return try await asr.transcribe(padded, decoderState: &state).text
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }
}

/// Splits a never-ending stream of sound into what someone said, one turn at a time.
struct TurnDetector {
    enum Event { case started, finished([Float]) }

    private let vad: VadManager
    private let converter: AudioConverter
    private let blockSize: Int
    let rate: Double
    private let settings: VadSegmentationConfig
    private var state = VadStreamState.initial()
    private var pending: [Float] = []
    private var turn: [Float] = []
    private var isTalking = false

    init(vad: VadManager, converter: AudioConverter, rate: Double, pause: TimeInterval) {
        (self.vad, self.converter, self.rate) = (vad, converter, rate)
        blockSize = Int(rate * Double(VadManager.chunkSize) / Double(VadManager.sampleRate))
        var settings = VadSegmentationConfig.default
        settings.minSilenceDuration = pause
        self.settings = settings
    }

    mutating func add(_ samples: [Float]) async throws -> Event? {
        pending += samples
        while pending.count >= blockSize {
            let block = Array(pending.prefix(blockSize))
            pending.removeFirst(blockSize)
            turn += block
            // Keep a little from before they started, so the first word isn't clipped.
            if !isTalking { turn = turn.suffix(blockSize * 3) }

            var heard = try converter.resample(block, from: rate)
            heard = Array(heard.prefix(VadManager.chunkSize))
            heard += [Float](repeating: 0, count: VadManager.chunkSize - heard.count)
            let result = try await vad.processStreamingChunk(heard, state: state, config: settings)
            state = result.state

            if result.event?.isStart == true {
                isTalking = true
                return .started
            }
            // Two minutes is plenty for one turn, and stops a noisy room from recording forever.
            if isTalking, result.event?.isEnd == true || Double(turn.count) > rate * 120 {
                defer { (turn, isTalking) = ([], false) }
                return .finished(turn)
            }
        }
        return nil
    }
}
