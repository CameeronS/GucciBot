import FluidAudio
import Foundation

// FluidAudio's speech to text and voice detection as C functions, for `src/voice/ears/fluid.rs`. What they
// return belongs to the caller: objects go back to `ears_release`, text to `free`.

private final class Ears: Sendable {
    let asr: AsrManager
    let layers: Int
    let vad: VadManager

    init(progress: @escaping @Sendable (Double) -> Void) async throws {
        let models = try await AsrModels.downloadAndLoad(version: .v2) { progress($0.fractionCompleted) }
        (asr, layers, vad) = (AsrManager(config: .default, models: models), models.version.decoderLayers, try await VadManager())
    }

    func transcribe(_ sound: [Float]) async throws -> String {
        var state = TdtDecoderState.make(decoderLayers: layers)
        return try await asr.transcribe(sound, decoderState: &state).text
    }
}

private final class Sense: @unchecked Sendable {
    let vad: VadManager
    var state = VadStreamState.initial()

    init(vad: VadManager) { self.vad = vad }

    func voice(_ block: [Float]) async throws -> Float {
        let result = try await vad.processStreamingChunk(block, state: state)
        state = result.state
        return result.probability
    }
}

private final class Answer<T>: @unchecked Sendable { var result: Result<T, Error>! }

/// The caller has a thread of its own, so it can wait.
private func wait<T>(_ work: @escaping @Sendable () async throws -> T) -> Result<T, Error> {
    let (answer, done) = (Answer<T>(), DispatchSemaphore(value: 0))
    Task.detached {
        do { answer.result = .success(try await work()) } catch { answer.result = .failure(error) }
        done.signal()
    }
    done.wait()
    return answer.result
}

/// Passes progress on to the caller, until it's gone.
private final class Progress: @unchecked Sendable {
    private let lock = NSLock()
    private var tell: ((Double) -> Void)?

    init(_ tell: @escaping (Double) -> Void) { self.tell = tell }

    func tell(_ done: Double) { lock.withLock { tell?(done) } }
    func end() { lock.withLock { tell = nil } }
}

private func pass(_ object: AnyObject) -> UnsafeMutableRawPointer { Unmanaged.passRetained(object).toOpaque() }

private func at<T: AnyObject>(_ pointer: UnsafeMutableRawPointer) -> T { Unmanaged.fromOpaque(pointer).takeUnretainedValue() }

/// Downloads what isn't there yet. Returns nil and sets `problem` when it doesn't work.
@_cdecl("ears_load")
public func load(
    _ context: UnsafeRawPointer, _ progress: @escaping @convention(c) (UnsafeRawPointer, Double) -> Void,
    _ problem: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>
) -> UnsafeMutableRawPointer? {
    let progress = Progress { progress(context, $0) }
    defer { progress.end() }
    switch wait({ try await Ears { progress.tell($0) } }) {
    case .success(let ears): return pass(ears)
    case .failure(let error):
        problem.pointee = strdup(error.localizedDescription)
        return nil
    }
}

/// Returns the words, or what went wrong after setting `isProblem`.
@_cdecl("ears_transcribe")
public func transcribe(
    _ ears: UnsafeMutableRawPointer, _ sound: UnsafePointer<Float>, _ count: Int, _ isProblem: UnsafeMutablePointer<Bool>
) -> UnsafeMutablePointer<CChar> {
    let (ears, sound): (Ears, [Float]) = (at(ears), Array(UnsafeBufferPointer(start: sound, count: count)))
    switch wait({ try await ears.transcribe(sound) }) {
    case .success(let text): return strdup(text)
    case .failure(let error):
        isProblem.pointee = true
        return strdup(error.localizedDescription)
    }
}

@_cdecl("ears_sense")
public func sense(_ ears: UnsafeMutableRawPointer) -> UnsafeMutableRawPointer {
    let ears: Ears = at(ears)
    return pass(Sense(vad: ears.vad))
}

/// Returns a negative number when it can't tell.
@_cdecl("ears_voice")
public func voice(_ sense: UnsafeMutableRawPointer, _ block: UnsafePointer<Float>, _ count: Int) -> Float {
    let (sense, block): (Sense, [Float]) = (at(sense), Array(UnsafeBufferPointer(start: block, count: count)))
    return (try? wait { try await sense.voice(block) }.get()) ?? -1
}

@_cdecl("ears_release")
public func release(_ object: UnsafeMutableRawPointer) { Unmanaged<AnyObject>.fromOpaque(object).release() }
