import AppKit
import OSLog
import StitchC
import UniformTypeIdentifiers
import WebKit

/// Chromium's DevTools front end on a Stitch tab's page, in a window of its own. It talks to Lilo through the embedder
/// interface Chrome gives it (devtools_compatibility.js) and Lilo to the page's inspector session: no socket listens,
/// and the session opens with the window and closes with it.
@MainActor
final class StitchDevTools: NSObject, NSWindowDelegate, WKScriptMessageHandler {
    /// The front end make devtools-frontend puts in the bundle.
    static let frontend = Bundle.main.resourceURL?.appendingPathComponent("devtools-frontend", isDirectory: true)
    private static let scheme = "lilo-devtools"
    /// The id of Lilo's own protocol calls, which the front end never uses.
    private static let ownCall = -1
    private static let logger = Logger(liloCategory: "stitch-devtools")

    let page: StitchHostedPage
    let window: NSWindow
    /// The highlighted element's boxes over the page, from the inside out; the tab shows it over its frame.
    let highlight = CALayer()
    var onClose: (() -> Void)?
    private var webView: WKWebView!
    /// The session's messages the front end has not been given yet.
    private var inbox: [String] = []
    private var isLoaded = false
    /// Front end calls waiting for it to load.
    private var calls: [String] = []
    /// The front end's settings, for this window only. Its English is the only language bundled.
    private var preferences: [String: String] = ["language": "\"en-US\""]
    /// The point Inspect Element picks once the front end has the document, and the id of its first DOM.getDocument.
    private var pick: CGPoint?
    private var documentCall: Int?
    private(set) var hasDocument = false

    init(page: StitchHostedPage, title: String) throws {
        guard let frontend = Self.frontend, FileManager.default.fileExists(atPath: frontend.appendingPathComponent("devtools_app.html").path) else {
            throw StitchError(status: STITCH_ERROR_UNSUPPORTED, message: "no DevTools front end in the bundle")
        }
        self.page = page
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1000, height: 700),
                          styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered, defer: true)
        super.init()
        for kind in 0..<4 {
            let box = CAShapeLayer()
            box.fillRule = kind == 0 ? .nonZero : .evenOdd
            highlight.addSublayer(box)
        }
        highlight.isHidden = true
        page.highlight = highlight
        try StitchError.check(unsafe stitch_inspector_open(page.handle, { user, message, length in
            guard let user = unsafe user, let message = unsafe message else { return }
            let text = unsafe String(decoding: UnsafeBufferPointer(start: message, count: length), as: UTF8.self)
            MainActor.assumeIsolated { unsafe Unmanaged<StitchDevTools>.fromOpaque(user).takeUnretainedValue().received(text) }
        }, unsafe Unmanaged.passUnretained(self).toOpaque()))

        let configuration = WKWebViewConfiguration()
        configuration.setURLSchemeHandler(FrontendFiles(), forURLScheme: Self.scheme)
        let content = configuration.userContentController
        content.add(WeakMessageHandler(self), name: "devtools")
        // The host side of devtools_compatibility.js, which Chrome injects the same way.
        let host = """
        window.DevToolsHost = {
          sendMessageToEmbedder: message => webkit.messageHandlers.devtools.postMessage(message),
          copyText: text => webkit.messageHandlers.devtools.postMessage(JSON.stringify({method: 'copyText', params: [text]})),
          platform: () => 'mac', isHostedMode: () => false, zoomFactor: () => 1, isolatedFileSystem: () => null,
          showContextMenuAtPoint() {}, upgradeDraggedFileSystemPermissions() {},
        };
        """
        let compatibility = (try? String(contentsOf: frontend.appendingPathComponent("devtools_compatibility.js"), encoding: .utf8)) ?? ""
        for source in [host, compatibility] {
            content.addUserScript(WKUserScript(source: source, injectionTime: .atDocumentStart, forMainFrameOnly: true))
        }
        webView = WKWebView(frame: window.contentLayoutRect, configuration: configuration)
        window.contentView = webView
        window.title = "DevTools - \(title)"
        window.isReleasedWhenClosed = false
        window.delegate = self
        window.setFrameAutosaveName("StitchDevTools")
        webView.load(URLRequest(url: URL(string: "\(Self.scheme)://devtools/devtools_app.html")!))
    }

    /// Shows the window, and runs `call`, JavaScript of the front end, once it has loaded.
    func show(_ call: String? = nil) {
        if let call { isLoaded ? run(call) : calls.append(call) }
        // A test's windows stay off screen and never take the focus.
        if !ProcessInfo.isRunningUnderXCTest { window.makeKeyAndOrderFront(nil) }
    }

    /// Opens the Elements panel on the element at `point`, in CSS pixels of the page's viewport.
    func inspect(at point: CGPoint) {
        show("DevToolsAPI.showPanel('elements')")
        pick = point
        if hasDocument { pickElement() }
    }

    func close() { window.close() }

    func windowWillClose(_ notification: Notification) {
        _ = unsafe stitch_inspector_close(page.handle)
        highlight.removeFromSuperlayer()
        page.highlight = nil
        webView.configuration.userContentController.removeScriptMessageHandler(forName: "devtools")
        onClose?()
    }

    private func run(_ call: String) {
        webView.evaluateJavaScript(call) { _, error in
            if let error { Self.logger.error("devtools call failed: \(String(describing: error), privacy: .public)") }
        }
    }

    private func pickElement() {
        guard let pick else { return }
        self.pick = nil
        send("{\"id\":\(Self.ownCall),\"method\":\"DOM.getNodeForLocation\",\"params\":{\"x\":\(pick.x),\"y\":\(pick.y)}}")
    }

    private func send(_ message: String) {
        var message = message
        let status = message.withUTF8 { unsafe stitch_inspector_send(page.handle, $0.baseAddress, $0.count) }
        if status != STITCH_OK { Self.logger.error("devtools send: status \(status.rawValue)") }
    }

    /// A reply or event of the session, given to the front end in one batch after the call that brought it.
    private func received(_ message: String) {
        if message.hasPrefix("{\"id\":") {
            let reply = (try? JSONSerialization.jsonObject(with: Data(message.utf8))) as? [String: Any]
            let id = reply?["id"] as? Int
            if id == Self.ownCall {
                // The element Inspect Element pressed, which the front end then shows as Chrome's does.
                let result = reply?["result"] as? [String: Any]
                if let node = result?["backendNodeId"] as? Int {
                    inbox.append("{\"method\":\"Overlay.inspectNodeRequested\",\"params\":{\"backendNodeId\":\(node)}}")
                    flushSoon()
                }
                return
            }
            if let id, id == documentCall {
                documentCall = nil
                hasDocument = true
                DispatchQueue.main.async { [weak self] in self?.pickElement() }
            }
        }
        inbox.append(message)
        flushSoon()
    }

    private func flushSoon() {
        guard inbox.count == 1 else { return }
        DispatchQueue.main.async { [weak self] in
            guard let self, !inbox.isEmpty else { return }
            let messages = inbox
            inbox = []
            webView.callAsyncJavaScript("for (const message of messages) DevToolsAPI.dispatchMessage(message)",
                                        arguments: ["messages": messages], in: nil, in: .page)
        }
    }

    /// Draws the highlight the session asks for: `stitch_inspector_highlight` after each pump of the page's session.
    func updateHighlight() {
        var shown = StitchHighlight()
        shown.size = UInt32(MemoryLayout<StitchHighlight>.size)
        guard unsafe stitch_inspector_highlight(page.handle, &shown) == STITCH_OK else { return }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        highlight.isHidden = shown.shown == 0
        guard shown.shown != 0 else { return }
        let quads: [[CGPoint]] = unsafe withUnsafeBytes(of: shown.quads) { bytes in
            let floats = unsafe bytes.bindMemory(to: Float.self)
            return (0..<4).map { quad in (0..<4).map { unsafe CGPoint(x: CGFloat(floats[quad * 8 + $0 * 2]), y: CGFloat(floats[quad * 8 + $0 * 2 + 1])) } }
        }
        let colors: [[UInt8]] = unsafe withUnsafeBytes(of: shown.colors) { bytes in (0..<4).map { unsafe Array(bytes[$0 * 4..<$0 * 4 + 4]) } }
        for (kind, box) in (highlight.sublayers ?? []).enumerated() {
            guard let box = box as? CAShapeLayer else { continue }
            // Each box but the content's is its quad less the one inside.
            let path = CGMutablePath()
            path.addLines(between: quads[kind])
            path.closeSubpath()
            if kind > 0 {
                path.addLines(between: quads[kind - 1])
                path.closeSubpath()
            }
            box.path = path
            let color = colors[kind]
            box.fillColor = CGColor(srgbRed: CGFloat(color[0]) / 255, green: CGFloat(color[1]) / 255, blue: CGFloat(color[2]) / 255,
                                    alpha: CGFloat(color[3]) / 255)
        }
    }

    // MARK: The front end's embedder calls

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        guard let body = message.body as? String,
              let call = (try? JSONSerialization.jsonObject(with: Data(body.utf8))) as? [String: Any],
              let method = call["method"] as? String else { return }
        let params = call["params"] as? [Any] ?? []
        var result: Any?
        switch method {
        case "dispatchProtocolMessage":
            guard let message = params.first as? String else { return }
            if documentCall == nil, !hasDocument, message.contains("\"method\":\"DOM.getDocument\""),
               let sent = (try? JSONSerialization.jsonObject(with: Data(message.utf8))) as? [String: Any] {
                documentCall = sent["id"] as? Int
            }
            return send(message)
        case "loadCompleted":
            isLoaded = true
            // Its own menus: the native ones of Chrome's embedder are not there.
            run("DevToolsAPI.setUseSoftMenu(true)")
            calls.forEach(run)
            calls = []
        case "getPreferences": result = preferences
        case "getPreference": result = (params.first as? String).flatMap { preferences[$0] }
        case "setPreference":
            if let name = params.first as? String, let value = params.last as? String { preferences[name] = value }
        case "removePreference":
            if let name = params.first as? String { preferences[name] = nil }
        case "clearPreferences": preferences = [:]
        case "getHostConfig": result = [String: Any]()
        case "loadNetworkResource": result = ["statusCode": 404]
        case "copyText":
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(params.first as? String ?? "", forType: .string)
        case "inspectedURLChanged":
            if let url = params.first as? String { window.title = "DevTools - \(url)" }
        case "bringToFront": show()
        case "closeWindow": close()
        default: break
        }
        // Every call but the protocol's may wait for an answer.
        guard let id = call["id"] as? Int else { return }
        webView.callAsyncJavaScript("DevToolsAPI.embedderMessageAck(id, result)", arguments: ["id": id, "result": result ?? NSNull()],
                                    in: nil, in: .page)
    }
}

/// The front end's files, from the bundle.
private final class FrontendFiles: NSObject, WKURLSchemeHandler {
    func webView(_ webView: WKWebView, start task: any WKURLSchemeTask) {
        guard let url = task.request.url, let root = StitchDevTools.frontend?.standardizedFileURL else {
            return task.didFailWithError(URLError(.badURL))
        }
        let file = root.appendingPathComponent(url.path).standardizedFileURL
        guard file.path.hasPrefix(root.path + "/"), let data = try? Data(contentsOf: file) else {
            return task.didFailWithError(URLError(.fileDoesNotExist))
        }
        let type = UTType(filenameExtension: file.pathExtension)?.preferredMIMEType ?? "application/octet-stream"
        task.didReceive(HTTPURLResponse(url: url, statusCode: 200, httpVersion: "HTTP/1.1",
                                        headerFields: ["Content-Type": type, "Content-Length": "\(data.count)"])!)
        task.didReceive(data)
        task.didFinish()
    }

    func webView(_ webView: WKWebView, stop task: any WKURLSchemeTask) {}
}

/// Holds the handler weakly: the content controller retains its handlers, which would keep the window's object alive.
private final class WeakMessageHandler: NSObject, WKScriptMessageHandler {
    weak var handler: (any WKScriptMessageHandler)?

    init(_ handler: any WKScriptMessageHandler) { self.handler = handler }

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        handler?.userContentController(controller, didReceive: message)
    }
}
