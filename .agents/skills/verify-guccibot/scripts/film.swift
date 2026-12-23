// Makes a film of what `walk-homes.mjs --film` kept: both windows side by side, as long as it really took.
//   swift film.swift FOLDER OUT.mp4
import AVFoundation
import AppKit

let folder = URL(fileURLWithPath: CommandLine.arguments[1]), out = URL(fileURLWithPath: CommandLine.arguments[2])
let files = try FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil).sorted { $0.path < $1.path }
let pairs = stride(from: 0, to: files.count - 1, by: 2).map { (files[$0], files[$0 + 1]) }
func image(_ file: URL) -> CGImage { NSBitmapImageRep(data: try! Data(contentsOf: file))!.cgImage! }

let first = image(pairs[0].0), gap = 32, width = (first.width * 2 + gap * 3) / 2 * 2, height = (first.height + gap * 2) / 2 * 2
try? FileManager.default.removeItem(at: out)
let writer = try AVAssetWriter(outputURL: out, fileType: .mp4)
let input = AVAssetWriterInput(mediaType: .video, outputSettings: [AVVideoCodecKey: AVVideoCodecType.h264, AVVideoWidthKey: width, AVVideoHeightKey: height])
let frames = AVAssetWriterInputPixelBufferAdaptor(assetWriterInput: input, sourcePixelBufferAttributes: [kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA, kCVPixelBufferWidthKey as String: width, kCVPixelBufferHeightKey as String: height])
writer.add(input)
writer.startWriting()
writer.startSession(atSourceTime: .zero)
var last = CMTime.zero
for (a, b) in pairs {
    var made: CVPixelBuffer?
    CVPixelBufferPoolCreatePixelBuffer(nil, frames.pixelBufferPool!, &made)
    let buffer = made!
    CVPixelBufferLockBaseAddress(buffer, [])
    let place = CGContext(data: CVPixelBufferGetBaseAddress(buffer), width: width, height: height, bitsPerComponent: 8, bytesPerRow: CVPixelBufferGetBytesPerRow(buffer),
        space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)!
    place.setFillColor(CGColor(red: 0.56, green: 0.59, blue: 0.65, alpha: 1))
    place.fill(CGRect(x: 0, y: 0, width: width, height: height))
    for (file, x) in [(a, gap), (b, first.width + gap * 2)] { place.draw(image(file), in: CGRect(x: x, y: gap, width: first.width, height: first.height)) }
    CVPixelBufferUnlockBaseAddress(buffer, [])
    while !input.isReadyForMoreMediaData { Thread.sleep(forTimeInterval: 0.01) }
    last = CMTime(value: CMTimeValue(a.lastPathComponent.prefix(6))!, timescale: 1000)
    frames.append(buffer, withPresentationTime: last)
}
input.markAsFinished()
writer.endSession(atSourceTime: last + CMTime(value: 1500, timescale: 1000))
let done = DispatchSemaphore(value: 0)
writer.finishWriting { done.signal() }
done.wait()
print("\(pairs.count) pictures, \(String(format: "%.1f", last.seconds)) s")
