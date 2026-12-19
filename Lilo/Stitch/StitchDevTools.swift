import AppKit
import OSLog
import Stitch
import UniformTypeIdentifiers
import WebKit

/// Chromium's DevTools front end on a Stitch tab's page, docked into the tab on the side its own menu picks, or in a
/// window of its own. It talks to Lilo through the embedder interface Chrome gives it (devtools_compatibility.js) and
/// Lilo to the page's inspector session: no socket listens, and the session opens with DevTools and closes with it.
@MainActor
final class StitchDevTools: NSObject, NSWindowDelegate, WKScriptMessageHandler {
    /// The front end make devtools-frontend puts in the bundle.
    static let frontend = Bundle.main.resourceURL?.appendingPathComponent("devtools-frontend", isDirectory: true)
    private static let scheme = "lilo-devtools"
    /// The id of Lilo's own protocol calls, which the front end never uses.
    private static let ownCall = -1
    private static let logger = Logger(liloCategory: "stitch-devtools")
    /// The front end's settings, its dock side and panel sizes among them, for every tab, as Web Inspector keeps its own.
    private static let preferencesKey = "StitchDevToolsPreferences"

    let page: StitchHostedPage
    private(set) var session: StitchInspectorSession = 0
    /// The tab's view, which gives its frame to DevTools while docked and gets back the part the front end leaves it.
    private weak var view: NSView?
    let window: NSWindow
    /// The highlighted element's boxes over the page, from the inside out; the tab shows it over its frame.
    let highlight = CALayer()
    var onClose: (() -> Void)?
    /// DevTools docked into the tab or left it: the tab shows itself again.
    var onDock: (() -> Void)?
    private(set) var isDocked: Bool
    /// The tab view's frame while docked, which DevTools covers, and the part the front end shows the page in.
    private var slot = NSRect.zero
    private var pageBounds: NSRect?
    private var isLayingOut = false
    private var isOpen = true
    private let webView: WKWebView
    /// The session's messages the front end has not been given yet.
    private var inbox: [String] = []
    private var isLoaded = false
    /// Front end calls waiting for it to load.
    private var calls: [String] = []
    private var preferences: [String: String] {
        didSet { unsafe UserDefaults.lilo.set(preferences, forKey: Self.preferencesKey) }
    }
    /// The point Inspect Element picks once the front end has the document, and the id of its first DOM.getDocument.
    private var pick: CGPoint?
    private var documentCall: Int?
    private(set) var hasDocument = false

    /// An extension-registered DevTools panel mirrored from Rust's `lilo_ext_devtools_state`.
    struct ExtensionPanel: Equatable {
        let panelId: String
        let extensionId: String
        let title: String
        let url: String
    }

    private static let extensionBarHeight: CGFloat = 28
    private(set) var inspectedExtensionTabId: Int32?
    private(set) var extensionPanels: [ExtensionPanel] = []
    private(set) var selectedExtensionPanelId: String?
    private(set) var activeExtensionPanelPage: StitchHostedPage?
    private var extensionBar: NSView?
    private var extensionBarControl: NSSegmentedControl?
    private var extensionPanelHost: NSView?

    init(page: StitchHostedPage, view: NSView, title: String) throws {
        guard let frontend = Self.frontend, FileManager.default.fileExists(atPath: frontend.appendingPathComponent("devtools_app.html").path) else {
            throw StitchError(status: StitchStatus.unsupported, message: "no DevTools front end in the bundle")
        }
        self.page = page
        self.view = view
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1000, height: 700),
                          styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered, defer: true)
        let configuration = WKWebViewConfiguration()
        configuration.setURLSchemeHandler(FrontendFiles(), forURLScheme: Self.scheme)
        let content = configuration.userContentController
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
        let saved = unsafe UserDefaults.lilo.dictionary(forKey: Self.preferencesKey) as? [String: String] ?? [:]
        // Its English is the only language bundled.
        preferences = saved.merging(["language": "\"en-US\""]) { _, english in english }
        // The front end's dock side, docked on the right by default as Chrome's.
        isDocked = saved["currentDockState"] != "\"undocked\""
        super.init()
        content.add(WeakMessageHandler(self), name: "devtools")
        for kind in 0..<4 {
            let box = CAShapeLayer()
            box.fillRule = kind == 0 ? .nonZero : .evenOdd
            highlight.addSublayer(box)
        }
        highlight.isHidden = true
        page.highlight = highlight
        // A hosted page's replies and events come with its updates (`received`).
        session = try page.openInspector()

        if isDocked { dock() } else { window.contentView = webView }
        window.title = "DevTools - \(title)"
        window.isReleasedWhenClosed = false
        window.delegate = self
        window.setFrameAutosaveName("StitchDevTools")
        if let app = URL(string: "\(Self.scheme)://devtools/devtools_app.html?can_dock=true") { webView.load(URLRequest(url: app)) }
        // Launch hidden `STITCH_VIEW_DEVTOOLS` pages in Rust for installed extensions declaring `devtools_page`.
        page.withExtensionTabId { [weak self] tabId in
            guard let self, isOpen else { return }
            inspectedExtensionTabId = tabId
            _ = page.session.openDevToolsExtensions(for: tabId)
            reloadExtensionPanels()
        }
    }

    /// Shows the window, and runs `call`, JavaScript of the front end, once it has loaded.
    func show(_ call: String? = nil) {
        if let call, isLoaded {
            run(call)
        } else if let call {
            calls.append(call)
        }
        // A test's windows stay off screen and never take the focus.
        guard !ProcessInfo.isRunningUnderXCTest else { return }
        if isDocked { unsafe webView.window?.makeFirstResponder(webView) } else { window.makeKeyAndOrderFront(nil) }
    }

    /// Opens the Elements panel on the element at `point`, in CSS pixels of the page's viewport.
    func inspect(at point: CGPoint) {
        show("DevToolsAPI.showPanel('elements')")
        pick = point
        if hasDocument { pickElement() }
    }

    func close() {
        if window.isVisible { window.close() } else { windowWillClose(Notification(name: NSWindow.willCloseNotification)) }
    }

    func windowWillClose(_ notification: Notification) {
        guard isOpen else { return }
        isOpen = false
        teardownExtensionPanels()
        if let tabId = inspectedExtensionTabId {
            inspectedExtensionTabId = nil
            page.session.closeDevToolsExtensions(for: tabId)
        }
        if isDocked { undock() }
        page.closeInspector(session)
        highlight.removeFromSuperlayer()
        page.highlight = nil
        webView.configuration.userContentController.removeScriptMessageHandler(forName: "devtools")
        onClose?()
    }

    // MARK: Extension DevTools Panels

    /// Refreshes the extension panel strip from Rust's `lilo_ext_devtools_state` (zero duplicated state).
    func reloadExtensionPanels() {
        guard isOpen, let tabId = inspectedExtensionTabId else { return }
        guard let state = page.session.devToolsExtensionState(for: tabId) else {
            teardownExtensionPanels()
            return
        }
        let rawPanels = state["panels"] as? [[String: Any]] ?? []
        let parsed: [ExtensionPanel] = rawPanels.compactMap { item in
            guard let panelId = item["panelId"] as? String,
                  let extensionId = item["extensionId"] as? String,
                  let title = item["title"] as? String,
                  let url = item["url"] as? String,
                  !panelId.isEmpty, url.hasPrefix("chrome-extension://") else { return nil }
            return ExtensionPanel(panelId: panelId, extensionId: extensionId, title: title, url: url)
        }
        extensionPanels = parsed
        guard !parsed.isEmpty else {
            teardownExtensionPanels()
            return
        }
        rebuildExtensionBar()
        if let requested = state["activePanelId"] as? String,
           requested != selectedExtensionPanelId,
           parsed.contains(where: { $0.panelId == requested }) {
            selectExtensionPanel(id: requested)
        } else if let current = selectedExtensionPanelId, !parsed.contains(where: { $0.panelId == current }) {
            selectExtensionPanel(id: nil)
        }
        layoutExtensionChrome()
    }

    /// Shows the extension DevTools panel matching `id` in a live `STITCH_VIEW_DEVTOOLS` view, or nil for Chromium DevTools.
    func selectExtensionPanel(id: String?) {
        guard isOpen else { return }
        if let previousId = selectedExtensionPanelId, previousId != id,
           let previous = extensionPanels.first(where: { $0.panelId == previousId }) {
            page.session.extensionEvent(previous.extensionId, "devtools.panels.onHidden", [["panelId": previous.panelId]])
        }
        selectedExtensionPanelId = id
        activeExtensionPanelPage = nil
        extensionPanelHost?.removeFromSuperview()
        extensionPanelHost = nil

        guard let id, let panel = extensionPanels.first(where: { $0.panelId == id }), let tabId = inspectedExtensionTabId else {
            extensionBarControl?.selectedSegment = 0
            layoutExtensionChrome()
            return
        }
        if let idx = extensionPanels.firstIndex(where: { $0.panelId == id }) {
            extensionBarControl?.selectedSegment = idx + 1
        }
        let host = NSView(frame: extensionContentRect())
        host.wantsLayer = true
        host.layer?.backgroundColor = NSColor.windowBackgroundColor.cgColor
        let scale = unsafe (webView.window ?? window).backingScaleFactor
        let initialTab = StitchExtensionTab(window: 0, index: 0, opener: tabId, group: -1, split_view: -1, flags: 0)
        do {
            let panelPage = try StitchHostedPage(
                session: page.session,
                url: panel.url,
                kind: StitchViewRef.Kind(rawValue: UInt32(STITCH_VIEW_DEVTOOLS)),
                initialTab: initialTab,
                width: max(Int(host.bounds.width), 320),
                height: max(Int(host.bounds.height), 240),
                scale: scale,
                visibility: .visible
            )
            activeExtensionPanelPage = panelPage
            extensionPanelHost = host
            if let superview = unsafe webView.superview {
                superview.addSubview(host, positioned: .above, relativeTo: webView)
                try panelPage.attach(to: host)
            }
            layoutExtensionChrome()
            page.session.extensionEvent(panel.extensionId, "devtools.panels.onShown", [["panelId": panel.panelId]])
        } catch {
            Self.logger.error("stitch devtools extension panel failed: \(String(describing: error), privacy: .public)")
            selectedExtensionPanelId = nil
            extensionBarControl?.selectedSegment = 0
        }
    }

    private func teardownExtensionPanels() {
        selectedExtensionPanelId = nil
        extensionPanels = []
        activeExtensionPanelPage = nil
        extensionPanelHost?.removeFromSuperview()
        extensionPanelHost = nil
        extensionBar?.removeFromSuperview()
        extensionBar = nil
        extensionBarControl = nil
    }

    private func rebuildExtensionBar() {
        let labels = ["DevTools"] + extensionPanels.map(\.title)
        let bar: NSView
        let control: NSSegmentedControl
        if let existingBar = extensionBar, let existingControl = extensionBarControl {
            bar = existingBar
            control = existingControl
        } else {
            bar = NSVisualEffectView(frame: .zero)
            if let effect = bar as? NSVisualEffectView {
                effect.material = .headerView
                effect.blendingMode = .withinWindow
            }
            control = NSSegmentedControl(labels: labels, trackingMode: .selectOne, target: self, action: #selector(extensionPanelSegmentChanged(_:)))
            control.segmentStyle = .capsule
            control.controlSize = .small
            bar.addSubview(control)
            extensionBar = bar
            extensionBarControl = control
        }
        control.segmentCount = labels.count
        for (idx, label) in labels.enumerated() {
            control.setLabel(label, forSegment: idx)
        }
        if let selectedId = selectedExtensionPanelId, let idx = extensionPanels.firstIndex(where: { $0.panelId == selectedId }) {
            control.selectedSegment = idx + 1
        } else {
            control.selectedSegment = 0
        }
        if let superview = unsafe webView.superview, unsafe bar.superview !== superview {
            superview.addSubview(bar, positioned: .above, relativeTo: webView)
        }
    }

    @objc private func extensionPanelSegmentChanged(_ sender: NSSegmentedControl) {
        let index = sender.selectedSegment
        if index <= 0 || index - 1 >= extensionPanels.count {
            selectExtensionPanel(id: nil)
        } else {
            selectExtensionPanel(id: extensionPanels[index - 1].panelId)
        }
    }

    private func extensionAreaRect() -> NSRect {
        if isDocked {
            let full = webView.frame
            guard let pageBounds, let superview = unsafe webView.superview else { return full }
            let pageInSuper = webView.convert(pageBounds, to: superview)
            // Docked right: DevTools sits to the right of pageInSuper; docked bottom: below pageInSuper.
            if pageInSuper.width < full.width - 10 {
                return NSRect(x: pageInSuper.maxX, y: full.minY, width: max(0, full.maxX - pageInSuper.maxX), height: full.height)
            }
            if pageInSuper.height < full.height - 10 {
                return NSRect(x: full.minX, y: full.minY, width: full.width, height: max(0, pageInSuper.minY - full.minY))
            }
            return full
        }
        return webView.frame
    }

    private func extensionContentRect() -> NSRect {
        let area = extensionAreaRect()
        let barHeight = extensionBar == nil ? 0 : Self.extensionBarHeight
        return NSRect(x: area.minX, y: area.minY, width: area.width, height: max(0, area.height - barHeight))
    }

    private func layoutExtensionChrome() {
        guard let bar = extensionBar, let control = extensionBarControl else { return }
        let area = extensionAreaRect()
        let barHeight = Self.extensionBarHeight
        bar.frame = NSRect(x: area.minX, y: area.maxY - barHeight, width: area.width, height: barHeight)
        control.sizeToFit()
        control.frame = NSRect(
            x: 8,
            y: ((barHeight - control.frame.height) / 2).rounded(),
            width: min(control.frame.width, max(0, area.width - 16)),
            height: control.frame.height
        )
        if let host = extensionPanelHost {
            host.frame = extensionContentRect()
            try? activeExtensionPanelPage?.hostChanged()
        }
    }

    // MARK: Docking

    /// DevTools takes the tab view's frame, under the view, which keeps the part the front end leaves the page.
    private func dock() {
        guard let view else { return }
        slot = view.frame
        pageBounds = nil
        NotificationCenter.default.addObserver(self, selector: #selector(viewFrameChanged), name: NSView.frameDidChangeNotification, object: view)
        layOutDocked()
    }

    private func undock() {
        NotificationCenter.default.removeObserver(self, name: NSView.frameDidChangeNotification, object: view)
        webView.removeFromSuperview()
        isLayingOut = true
        view?.frame = slot
        isLayingOut = false
    }

    /// Whoever sizes the tab view gives the frame DevTools and the page share.
    @objc private func viewFrameChanged() {
        guard !isLayingOut, let view else { return }
        slot = view.frame
        layOutDocked()
    }

    /// Places DevTools in the slot under the tab view, which gets the front end's page bounds, the whole slot until it
    /// sends them. Called again once the tab is shown, as the window drops the views of the tab it hid.
    func layOutDocked() {
        guard isDocked, let view, let container = unsafe view.superview else { return }
        isLayingOut = true
        defer { isLayingOut = false }
        if unsafe webView.superview !== container { container.addSubview(webView, positioned: .below, relativeTo: view) }
        if webView.frame != slot { webView.frame = slot }
        let shown = pageBounds.map { webView.convert($0, to: container) } ?? slot
        if view.frame != shown { view.frame = shown }
        layoutExtensionChrome()
    }

    private func setDocked(_ docked: Bool) {
        guard docked != isDocked else { return }
        isDocked = docked
        if docked {
            window.orderOut(nil)
            webView.removeFromSuperview()
            dock()
        } else {
            undock()
            window.contentView = webView
            show()
        }
        onDock?()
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
        do { try page.sendInspector(session, message) } catch { Self.logger.error("devtools send: \(String(describing: error), privacy: .public)") }
    }

    /// A reply or event of the session, given to the front end in one batch after the call that brought it.
    func received(_ message: String) {
        if message.hasPrefix("{\"id\":") {
            // The id only, read off the front: a reply such as a whole document's runs to megabytes, too long to parse here.
            let id = String(bytes: message.utf8.dropFirst(6).prefix { $0 >= 0x30 && $0 <= 0x39 }, encoding: .utf8).flatMap { Int($0) }
            if id == Self.ownCall {
                // The element Inspect Element pressed, which the front end then shows as Chrome's does.
                let reply = (try? JSONSerialization.jsonObject(with: Data(message.utf8))) as? [String: Any]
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

    /// Draws the highlight the session asks for: `stitch_inspector_highlight` after each update of the page.
    func updateHighlight() {
        var shown = StitchHighlight()
        guard unsafe stitch_inspector_highlight(page.handle.raw, &shown) == StitchStatus.ok else { return }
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
        case "setIsDocked": setDocked(params.first as? Bool ?? false)
        case "setInspectedPageBounds":
            guard let bounds = params.first as? [String: Double] else { break }
            pageBounds = NSRect(x: bounds["x"] ?? 0, y: bounds["y"] ?? 0, width: bounds["width"] ?? 0, height: bounds["height"] ?? 0)
            layOutDocked()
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
        task.didReceive(URLResponse(url: url, mimeType: type, expectedContentLength: data.count, textEncodingName: nil))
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
