// Types into the real composer page in WebKit, through the same text input calls a keyboard and an input method make.
//   Drive UI_FOLDER DEMO.json OUT_FOLDER PREFIX
import AppKit
import WebKit

let arguments = CommandLine.arguments, ui = URL(filePath: arguments[1]), out = URL(filePath: arguments[3]), prefix = arguments[4]
let demo = String(decoding: try Data(contentsOf: URL(filePath: arguments[2])), as: UTF8.self)
let sentence = "I want you to create a bot called shipper inside the GucciBot team, his primary task is to run /"
var failures = 0

final class Files: NSObject, WKURLSchemeHandler {
    func webView(_ view: WKWebView, start task: WKURLSchemeTask) {
        let url = task.request.url!, file = ui.appending(path: url.path)
        guard url.scheme == "app", let body = try? Data(contentsOf: file) else { return task.didFailWithError(URLError(.fileDoesNotExist)) }
        let types = ["html": "text/html", "js": "text/javascript", "css": "text/css", "json": "application/json", "png": "image/png", "svg": "image/svg+xml", "webp": "image/webp", "woff2": "font/woff2"]
        task.didReceive(HTTPURLResponse(url: url, statusCode: 200, httpVersion: nil, headerFields: ["Content-Type": types[file.pathExtension] ?? "", "Access-Control-Allow-Origin": "*"])!)
        task.didReceive(body)
        task.didFinish()
    }
    func webView(_ view: WKWebView, stop task: WKURLSchemeTask) {}
}

@MainActor func drive() async throws {
    try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)
    let size = NSRect(x: -4000, y: -4000, width: 1000, height: 640)
    let window = NSWindow(contentRect: size, styleMask: .titled, backing: .buffered, defer: false)
    window.appearance = NSAppearance(named: .darkAqua)
    let setup = WKWebViewConfiguration(), files = Files()
    setup.setURLSchemeHandler(files, forURLScheme: "app")
    setup.setURLSchemeHandler(files, forURLScheme: "guccibot")
    setup.userContentController.addUserScript(.init(source: """
        window.demo = \(demo); window.errors = []; window.acts = [];
        const log = console.log; console.log = (name, args) => { acts.push([name, args]); log(name); };
        addEventListener("error", (event) => event.message && errors.push(event.message), true);
        addEventListener("unhandledrejection", (event) => errors.push(String(event.reason)));
        """, injectionTime: .atDocumentStart, forMainFrameOnly: true))
    let view = WKWebView(frame: .init(origin: .zero, size: size.size), configuration: setup)
    window.contentView = view
    window.makeKeyAndOrderFront(nil)
    window.makeFirstResponder(view)
    view.load(URLRequest(url: URL(string: "app://ui/main.html")!))
    func pause(_ ms: Int) async { try? await Task.sleep(for: .milliseconds(ms)) }
    while view.isLoading { await pause(20) }
    await pause(1500)
    func js(_ source: String) async -> String { (try? await view.evaluateJavaScript("String((() => { const f = document.querySelector('main textarea'); \(source) })())") as? String) ?? "script failed" }
    let text = view as Any as! NSTextInputClient
    let anywhere = NSRange(location: NSNotFound, length: 0)
    func type(_ words: String) async { for letter in words { text.insertText(String(letter), replacementRange: anywhere); await pause(12) } }
    func key(_ code: UInt16, _ letters: String) async {
        for kind in [NSEvent.EventType.keyDown, .keyUp] {
            window.sendEvent(NSEvent.keyEvent(with: kind, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil, characters: letters, charactersIgnoringModifiers: letters, isARepeat: false, keyCode: code)!)
        }
        await pause(250)
    }
    let state = "return JSON.stringify([f.value, f.selectionStart, !!document.querySelector('#skills'), [...document.querySelectorAll('.mirror .skill-chip, .mirror .skill-token')].map((it) => it.textContent.trim())])"
    func clear() async { _ = await js("f.focus(); f.select(); document.execCommand('delete')"); await pause(150) }
    func shot(_ name: String) async throws {
        await pause(400)
        let image = try await view.takeSnapshot(configuration: nil)
        try NSBitmapImageRep(data: image.tiffRepresentation!)!.representation(using: .png, properties: [:])!.write(to: out.appending(path: "\(prefix)-\(name).png"))
    }
    func check(_ name: String, _ got: String, _ want: String) {
        if got != want { failures += 1 }
        print(got == want ? "PASS" : "FAIL", name, got, got == want ? "" : "WANT \(want)")
    }
    func json(_ text: String, _ caret: Int, _ open: Bool, _ chips: String) -> String { "[\"\(text)\",\(caret),\(open),\(chips)]" }

    _ = await js("f.focus()")
    await type(sentence); await pause(600)
    try await shot("sentence")
    if prefix == "before" {
        check("no menu before the change", await js(state), json(sentence, 96, false, "[]"))
    } else {
        check("the sentence opens the menu", await js(state), json(sentence, 96, true, "[]"))
        await type("ship"); await pause(200); await key(48, "\t")
        check("Tab inserts at the slash", await js(state), json(sentence + "ship-release ", 109, false, "[\"/ship-release\"]"))
        await type("after /rel"); await pause(300); await key(36, "\r")
        await type("passes")
        let full = sentence + "ship-release after /release-check passes"
        check("Return inserts a second one", await js(state), json(full, 136, false, "[\"/ship-release\",\"/release-check\"]"))
        try await shot("chips")
        check("nothing sent yet", await js("return acts.some(([name]) => name === 'submit')"), "false")
        await key(36, "\r")
        check("Return sends it as typed", await js("const at = acts.findIndex(([name]) => name === 'submit'); return at > 0 && acts.slice(0, at).filter(([name]) => name === 'type').at(-1)[1].text"), full)
        for words in ["see a/b", "https://x.com/y", "in /usr/bin", "file.txt/other", "by 1/2"] {
            await clear(); await type(words); await pause(200)
            check("no menu: \(words)", await js(state), json(words, words.count, false, "[]"))
        }
        await clear(); await type("run ")
        text.setMarkedText("/", selectedRange: .init(location: 1, length: 0), replacementRange: anywhere); await pause(150)
        text.setMarkedText("/s", selectedRange: .init(location: 2, length: 0), replacementRange: anywhere); await pause(250)
        check("text being composed stays", await js("return f.value"), "run /s")
        text.insertText("/ship", replacementRange: anywhere); await pause(300); await key(48, "\t")
        check("and picks after it's done", await js("return f.value"), "run /ship-release ")
        await clear(); await type("/release-check then"); await pause(500)
        check("the leading chip", await js("return document.querySelector('.skill-chip')?.textContent.trim()"), "Release Check")
        check("and the text after it is where the field's is", await js("""
            const probe = document.createElement('div'), s = getComputedStyle(f), range = document.createRange();
            Object.assign(probe.style, { position: 'absolute', inset: 0, whiteSpace: 'pre-wrap', textIndent: f.style.textIndent });
            probe.textContent = f.value; f.parentElement.append(probe);
            const x = (node, at) => { range.setStart(node, at); range.setEnd(node, at + 1); return range.getBoundingClientRect().left; };
            const last = document.querySelector('.mirror > span:last-child').firstChild;
            window.lead = [x(probe.firstChild, 15), x(last, 1), f.style.textIndent, s.font, s.textRendering]; probe.remove(); return Math.abs(lead[0] - lead[1]) <= 1;
            """), "true")
        print("leading chip", await js("return JSON.stringify(window.lead)"))
        try await shot("leading")
        await clear(); await type("Go /"); await pause(400)
        check("the menu is at the caret", await js("const m = document.querySelector('.compose-suggestions').getBoundingClientRect(), b = f.getBoundingClientRect(); window.menuAt = m.left - b.left; return menuAt > 0 && menuAt < 40"), "true")
        print("menu offset px", await js("return window.menuAt"))
        // Every letter of the drawn text against its place in the field's own wrapping, with and without chips.
        await clear()
        let long = "Please run /release-check and then /review-prs before you even think about /ship-release because the last time we skipped /release-check, it went badly and /lint-fix was red too"
        await type(long); await pause(500)
        check("five chips", await js("return document.querySelectorAll('.skill-token').length"), "5")
        try await shot("many")
        check("no letter moves at 260 widths", await js("""
            const mirror = document.querySelector('.mirror'), place = f.parentElement;
            const spots = () => { const found = [], walk = document.createTreeWalker(mirror, NodeFilter.SHOW_TEXT), o = mirror.getBoundingClientRect(); while (walk.nextNode()) for (let i = 0; i < walk.currentNode.length; i++) { if (!walk.currentNode.data[i].trim()) continue; const r = document.createRange(); r.setStart(walk.currentNode, i); r.setEnd(walk.currentNode, i + 1); const b = r.getBoundingClientRect(); found.push([b.left - o.left, b.top - o.top]); } return found; };
            const widths = Array.from({ length: 260 }, (_, i) => 200 + i), drawn = widths.map((w) => { place.style.width = w + 'px'; return spots(); });
            const kept = mirror.innerHTML; mirror.textContent = f.value;
            const plain = widths.map((w) => { place.style.width = w + 'px'; return spots(); });
            const off = Math.max(...drawn.flatMap((all, w) => all.map(([x, y], i) => Math.max(Math.abs(x - plain[w][i][0]), Math.abs(y - plain[w][i][1])))));
            place.style.width = ''; mirror.innerHTML = kept; window.off = off; return off <= 1; /* WebKit gives letters whole pixels. */
            """), "true")
        print("worst offset px", await js("return window.off"))
    }
    check("no page errors", await js("return JSON.stringify(errors)"), "[]")
    print(failures == 0 ? "ALL PASSED" : "\(failures) FAILED")
    exit(failures == 0 ? 0 : 1)
}

NSApplication.shared.setActivationPolicy(.accessory)
Task { do { try await drive() } catch { print("Couldn't run: \(error)"); exit(1) } }
NSApplication.shared.run()
