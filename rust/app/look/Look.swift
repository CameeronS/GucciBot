// Draws the web screens in their demo states without opening the app, and compares them with the Swift ones.
//   Look UI_FOLDER SHOTS.json OUT_FOLDER [REFERENCE_FOLDER] [NAME…]
// Or makes the pictures of the bots' own faces.
//   Look UI_FOLDER --faces OUT_FOLDER
import AppKit
import WebKit

struct Shot: Decodable { let name: String, page: String, width: Double, height: Double, light: Bool, open: String? }
let arguments = Array(CommandLine.arguments[1...])
let folders = arguments.prefix(4).map { URL(filePath: $0) }, only = Set(arguments.dropFirst(4))
let facesOnly = arguments[1] == "--faces"
let data = facesOnly ? Data("[]".utf8) : try Data(contentsOf: folders[1]), raw = try JSONSerialization.jsonObject(with: data) as! [[String: Any]]
let shots = try JSONDecoder().decode([Shot].self, from: data)
let reference = folders.count > 3 ? folders[3] : nil

/// Serves the pages, and the sample pictures from the reference folder in place of the app's own.
final class Files: NSObject, WKURLSchemeHandler {
    func webView(_ view: WKWebView, start task: WKURLSchemeTask) {
        let url = task.request.url!, path = url.path
        let file = url.scheme == "t3bot" ? reference?.appending(path: path.contains("icon") ? "icon.png" : "image.png") : folders[0].appending(path: path)
        guard let file, let body = try? Data(contentsOf: file) else { return task.didFailWithError(URLError(.fileDoesNotExist)) }
        let types = ["html": "text/html", "js": "text/javascript", "css": "text/css", "png": "image/png", "svg": "image/svg+xml"]
        task.didReceive(HTTPURLResponse(url: url, statusCode: 200, httpVersion: nil,
                                        headerFields: ["Content-Type": types[file.pathExtension] ?? "", "Access-Control-Allow-Origin": "*"])!)
        task.didReceive(body)
        task.didFinish()
    }
    func webView(_ view: WKWebView, stop task: WKURLSchemeTask) {}
}

func bitmap(_ width: Int, _ height: Int, _ draw: () -> Void) -> NSBitmapImageRep {
    let image = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: width, pixelsHigh: height, bitsPerSample: 8, samplesPerPixel: 4,
                                 hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: image)
    draw()
    NSGraphicsContext.restoreGraphicsState()
    return image
}

/// Puts the Swift screen, the web one and where they differ next to each other. Returns the difference in percent.
@MainActor func compare(_ name: String, _ ours: NSImage, _ theirs: NSImage, _ shot: Shot) throws -> Double {
    let (width, height) = (Int(shot.width * 2), Int(shot.height * 2)), space = CGRect(x: 0, y: 0, width: width, height: height)
    let both = [theirs, ours].map { image in bitmap(width, height) { NSColor.gray.setFill(); space.fill(); image.draw(in: space) } }
    let diff = bitmap(width, height) {}
    let (old, new, shown) = (both[0].bitmapData!, both[1].bitmapData!, diff.bitmapData!)
    var total = 0
    for at in stride(from: 0, to: diff.bytesPerRow * height, by: 4) {
        var off = 0
        for i in at..<at + 3 { off = max(off, abs(Int(old[i]) - Int(new[i]))) }
        total += off
        let shade = UInt8(min(255, off * 3))
        (shown[at], shown[at + 1], shown[at + 2], shown[at + 3]) = (shade, shade, shade, 255)
    }
    let sheet = bitmap(width * 3 + 40, height) {
        for (i, image) in (both + [diff]).enumerated() { image.draw(in: space.offsetBy(dx: CGFloat(i * (width + 20)), dy: 0)) }
    }
    try sheet.representation(using: .png, properties: [:])!.write(to: folders[2].appending(path: "\(name)-compared.png"))
    return Double(total) / Double(width * height) / 255 * 100
}

@MainActor func draw() async throws {
    try FileManager.default.createDirectory(at: folders[2], withIntermediateDirectories: true)
    for (shot, demo) in zip(shots, raw) where only.isEmpty || only.contains(shot.name) {
        let window = NSWindow(contentRect: .init(x: -4000, y: -4000, width: shot.width, height: shot.height), styleMask: .borderless, backing: .buffered, defer: false)
        window.appearance = NSAppearance(named: shot.light ? .aqua : .darkAqua)
        window.isReleasedWhenClosed = false
        let setup = WKWebViewConfiguration(), files = Files()
        setup.setURLSchemeHandler(files, forURLScheme: "app")
        setup.setURLSchemeHandler(files, forURLScheme: "t3bot")
        let json = String(decoding: try JSONSerialization.data(withJSONObject: demo), as: UTF8.self)
        setup.userContentController.addUserScript(.init(source: """
            window.demo = \(json); window.errors = [];
            addEventListener("error", (event) => errors.push(event.message ?? "a file is missing: " + event.target.src), true);
            addEventListener("unhandledrejection", (event) => errors.push(String(event.reason)));
            """, injectionTime: .atDocumentStart, forMainFrameOnly: true))
        let view = WKWebView(frame: .init(x: 0, y: 0, width: shot.width, height: shot.height), configuration: setup)
        view.setValue(false, forKey: "drawsBackground")
        window.contentView = view
        window.orderFrontRegardless()
        view.load(URLRequest(url: URL(string: "app://ui/\(shot.page).html")!))
        while view.isLoading { try await Task.sleep(for: .milliseconds(20)) }
        try await Task.sleep(for: .milliseconds(500))
        for error in try await view.evaluateJavaScript("window.errors ?? ['there is no such page']") as? [String] ?? [] { print("\(shot.name): \(error)") }
        let image = try await view.takeSnapshot(configuration: nil)
        let png = NSBitmapImageRep(data: image.tiffRepresentation!)!.representation(using: .png, properties: [:])!
        try png.write(to: folders[2].appending(path: "\(shot.name).png"))
        // These two are only the opened part in the Swift pictures, so compare them by eye.
        if shot.page != "main" || shot.open == nil, let reference, let theirs = NSImage(contentsOf: reference.appending(path: "\(shot.name).png")) {
            print(String(format: "%@ %.2f%% different", shot.name.padding(toLength: 18, withPad: " ", startingAt: 0), try compare(shot.name, image, theirs, shot)))
        } else { print(shot.name) }
        window.close()
    }
    exit(0)
}

/// Awake and still, as the Swift app saves them for T3 Code.
@MainActor func drawFaces() async throws {
    let setup = WKWebViewConfiguration()
    setup.setURLSchemeHandler(Files(), forURLScheme: "app")
    let view = WKWebView(frame: .zero, configuration: setup)
    view.appearance = NSAppearance(named: .aqua)
    view.loadHTMLString("", baseURL: URL(string: "app://ui/")!)
    while view.isLoading { try await Task.sleep(for: .milliseconds(20)) }
    for color in 0..<6 {
        let address = try await view.callAsyncJavaScript("""
            const { drawFace, faceColor } = await import("app://ui/face.js");
            const canvas = Object.assign(document.createElement("canvas"), { width: 128, height: 128 });
            drawFace(canvas, 128, faceColor({ color }));
            return canvas.toDataURL();
            """, arguments: ["color": color], contentWorld: .page) as! String
        try Data(contentsOf: URL(string: address)!).write(to: folders[2].appending(path: "\(color).png"))
    }
    exit(0)
}

NSApplication.shared.setActivationPolicy(.accessory)
Task { do { try await facesOnly ? drawFaces() : draw() } catch { print("Couldn't draw the screens: \(error)"); exit(1) } }
NSApplication.shared.run()
