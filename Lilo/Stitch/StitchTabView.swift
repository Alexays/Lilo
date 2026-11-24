import AppKit
import IOSurface
import OSLog
import QuartzCore
import StitchC

/// A web tab on Stitch: its page runs in a sandboxed helper of its profile's session, and this view shows the frames
/// the helper draws, in IOSurfaces the layer shows as they are, and sends it the user's input. It draws only when the
/// page asks for a frame and is shown; it runs nothing at idle.
@MainActor
final class StitchTabView: NSView {
    let id: UUID
    let session: StitchSessionRef
    private(set) var page: StitchHostedPage?
    private(set) var url: URL?
    private(set) var title = ""
    private(set) var isLoading = false
    /// The load's progress from 0 to 1, as Chrome estimates it.
    private(set) var progress = 1.0
    private(set) var canGoBack = false
    private(set) var canGoForward = false
    /// Why the helper stopped or the last navigation failed, empty while it shows a page.
    private(set) var failure = ""
    /// The tab state last given to the page's extensions, so an unchanged one is not sent again.
    var extensionTab: (window: Int32, index: Int32, opener: Int32, flags: UInt32)?
    /// When the last navigation started on the uptime clock, as the page's paint times: at Lilo's call for a load,
    /// at the update that first told it loading for any other, which lags the page's own start by that delivery.
    private(set) var navigationStart: UInt64 = 0
    /// The URL, title, loading or history changed.
    var onChange: ((StitchTabView) -> Void)?
    /// The page asked for `url` in another tab or a window, with the user's activation or not: a page made with `request`
    /// opens it, any answer refuses it.
    var onOpen: ((StitchTabView, _ url: URL, _ request: StitchRequest, _ inBackground: Bool, _ isUser: Bool) -> Void)?
    /// The page asked to save `url` (a link with `download`, a data: URL), `name` the file name it suggests.
    var onSaveLink: ((StitchTabView, _ url: URL, _ name: String) -> Void)?
    /// A document of `origin` reads the clipboard: the host answers `request` with its text; without a listener it is refused.
    var onClipboardRead: ((StitchTabView, StitchRequest, _ origin: String) -> Void)?
    /// A response the page does not show, for the host to save.
    var onDownload: ((StitchTabView, StitchHostedPage.Download) -> Void)?
    /// The page's script waits on `dialog` until `answerDialog`; without a listener it is answered dismissed.
    var onDialog: ((StitchTabView, StitchHostedPage.Dialog) -> Void)?
    /// The page asks the user for permissions: the host answers each request; without a listener they are
    /// dismissed.
    var onPermissionRequests: ((StitchTabView, [StitchHostedPage.PermissionRequest]) -> Void)?
    /// The page was made after the tab was shown, once the session had WebKit's cookies: the host shows it again.
    var onLatePage: ((StitchTabView) -> Void)?
    /// A dialog came over the page or the last one went.
    var onModalDialogsChange: ((StitchTabView) -> Void)?
    /// The page answered `askToLeave`: true when it may be left.
    var onLeaveAnswer: ((StitchTabView, Bool) -> Void)?
    /// A server asks the page's credentials: the host answers with `session.answerChallenge`.
    var onCredentials: ((StitchTabView, StitchSessionRef.Challenge) -> Void)?
    /// A secondary press the page did not take asks for its context menu.
    var onContextMenu: ((StitchTabView, StitchHostedPage.ContextMenu) -> Void)?
    /// DevTools docked into the tab or left it: the host shows the tab again, natively while DevTools is docked.
    var onDevToolsDock: ((StitchTabView) -> Void)?
    /// The page's icons changed: all of them as the document now declares.
    var onIcons: ((StitchTabView, [StitchHostedPage.Icon]) -> Void)?
    /// A find's result: its query, its number of matches and the active one's ordinal from 1.
    var onFind: ((StitchTabView, _ query: String, _ matches: Int, _ active: Int) -> Void)?
    /// The last find's query, kept past the find bar's closing for Find Next.
    private(set) var findQuery = ""
    private var findsCase = false
    /// The query the page searches for now: a result comes for it.
    private var findingQuery = ""
    /// The alerts, confirms, prompts and sign-ins the page waits on: the first covers the page, the next shows once it
    /// is answered.
    private(set) var modalDialogs: [TabModalDialogView] = []
    /// Chromium's DevTools on the page, while its window is open.
    private(set) var devTools: StitchDevTools?
    /// The site of the page that showed the last dialog, and the one whose further dialogs the user stopped.
    var lastDialogOrigin: String?
    var suppressedDialogOrigin: String?
    /// The dialog the page's script waits on, answered by `answerDialog`.
    private var dialogRequest: StitchRequest?
    /// Answers a close for a page whose beforeunload never comes back, as Chrome's hang timer does.
    private var leaveTimeout: DispatchWorkItem?

    private(set) var surfaces: [IOSurface] = []
    private var presented: [Int] = []
    private(set) var frames = 0
    private var front = 0
    /// Embedded, the view is in no window: the link follows the interface's view, which keeps the beat of the screen
    /// showing the page.
    private(set) lazy var frameLink = FrameLink(source: self, onTick: { [weak self] link in self?.tick(link) ?? false }, refresh: { [weak self] in
        self?.updateVisibility()
        self?.schedule()
    })
    var isLinkRunning: Bool { frameLink.isRunning }
    /// Consecutive draws that found every surface held by the window server.
    private var busyDraws = 0
    private(set) var isShown = false
    /// Drawing for `embedder` before it shows the page, which `embed` ends.
    private(set) var isPreparingEmbed = false
    /// The interface showing this page in one of its elements: it sizes the page, sets its lifecycle, routes its input
    /// and stacks its frames, which the page draws into surfaces of its own.
    private(set) weak var embedder: ChromeView?
    private var pageSize = (width: 0, height: 0)
    /// The left button went down with Control, AppKit's secondary click: the page gets the right button until it is up.
    private var controlClick = false
    private var keyCommands: [String]?
    private var keyTextCalls: [() -> Void] = []
    private var markedText = ""
    var pasteboard = NSPasteboard.general
    private static let surfaceCount = 3
    private static let logger = Logger(liloCategory: "stitch-tab")

    init(id: UUID, session: StitchSessionRef, frame: NSRect = NSRect(x: 0, y: 0, width: 800, height: 600)) {
        self.id = id
        self.session = session
        super.init(frame: frame)
        wantsLayer = true
        layerContentsRedrawPolicy = .never
        layer?.contentsGravity = .topLeft
        layer?.backgroundColor = NSColor.textBackgroundColor.cgColor
        // Its screen and wake observers read the visibility again before any frame is asked for.
        _ = frameLink
        NotificationCenter.default.addObserver(self, selector: #selector(powerStateChanged), name: .NSProcessInfoPowerStateDidChange, object: nil)
        NSWorkspace.shared.notificationCenter.addObserver(
            self, selector: #selector(accessibilityDisplayChanged), name: NSWorkspace.accessibilityDisplayOptionsDidChangeNotification, object: nil
        )
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    private var scale: CGFloat { unsafe window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2 }

    // MARK: Navigation

    /// The URL a page is made for once the session has WebKit's cookies; nil when none waits or the tab closed.
    private var pendingURL: URL?

    /// Navigates the page to `url`, which keeps its frame until the new document paints; a tab without a page gets one.
    func load(_ url: URL) {
        navigationStart = StitchScriptPage.now
        if let page {
            dismissModalDialogs()
            var navigated = false
            run { try page.navigate(to: url.absoluteString); navigated = true }
            if navigated {
                self.url = url
                isLoading = true
                onChange?(self)
                schedule()
                return
            }
        }
        pendingURL = url
        var waited = false
        session.afterCookies { [weak self] in
            guard let self, let url = pendingURL else { return }
            pendingURL = nil
            adopt { try StitchHostedPage(session: session, url: url.absoluteString, width: Int(bounds.width), height: Int(bounds.height), scale: scale) }
            if waited { onLatePage?(self) }
        }
        waited = true
        self.url = url
        isLoading = true
        onChange?(self)
    }

    /// Opens `url` as the new-page `request` of another page asks, with the asking document's request.
    func open(_ request: StitchRequest, url: URL) {
        navigationStart = StitchScriptPage.now
        adopt {
            try StitchHostedPage(
                session: session, url: url.absoluteString, opening: request, width: Int(bounds.width), height: Int(bounds.height), scale: scale
            )
        }
        self.url = url
        isLoading = true
        onChange?(self)
    }

    private func adopt(_ make: () throws -> StitchHostedPage) {
        dismissModalDialogs()
        devTools?.close()
        dialogRequest = nil
        do {
            page = try make()
            failure = ""
            page?.tab = self
            unsafe page?.onUpdate = { [weak self] update in unsafe self?.pageDidUpdate(update) }
        } catch {
            page = nil
            failure = String(describing: error)
            Self.logger.error("stitch tab could not load: \(String(describing: error), privacy: .public)")
            return
        }
        extensionTab = nil
        session.extensionTabsChanged()
        // The whole frame of the new page comes with its first draw.
        presented = presented.map { _ in 0 }
        run {
            try page?.setAsks(UInt32(STITCH_ASK_PERMISSION_REQUESTS))
            try page?.setLowPower(ProcessInfo.processInfo.isLowPowerModeEnabled)
            try page?.setReducedMotion(NSWorkspace.shared.accessibilityDisplayShouldReduceMotion)
            try page?.setContrast(more: NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast)
            try page?.setColorScheme(dark: effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua)
            try page?.setLifecycle(isShown ? (unsafe window?.isKeyWindow == true ? STITCH_LIFECYCLE_VISIBLE_FOCUSED : STITCH_LIFECYCLE_VISIBLE)
                                       : STITCH_LIFECYCLE_HIDDEN)
        }
        zoom = nil
        resizePage()
    }

    /// The page's own zoom, nil to follow the session's default.
    private(set) var zoom: Double?

    func setZoom(_ zoom: Double?) {
        self.zoom = zoom
        run { try page?.setZoom(percent: zoom.map { min(max(Int(($0 * 100).rounded()), 25), 500) } ?? 0) }
        schedule()
    }

    // A hosted page holds the commands sent while its script waits on a dialog: the dialog goes first.
    func goBack() {
        dismissModalDialogs()
        run { try page?.go(-1) }
    }

    func goForward() {
        dismissModalDialogs()
        run { try page?.go(1) }
    }

    func reload() {
        dismissModalDialogs()
        run { try page?.reload() }
    }

    func stopLoading() {
        dismissModalDialogs()
        run { try page?.stop() }
    }

    /// Asks the page's beforeunload handlers whether it may close: false when there is no page to ask, else
    /// `onLeaveAnswer` hears the answer.
    func askToLeave() -> Bool {
        dismissModalDialogs()
        guard let page, !page.hasEnded else { return false }
        var asked = false
        run {
            try page.beforeUnload()
            asked = true
        }
        guard asked else { return false }
        leaveTimeout?.cancel()
        let timeout = DispatchWorkItem { [weak self] in
            MainActor.assumeIsolated {
                guard let self, self.dialogRequest == nil else { return }
                self.leaveTimeout = nil
                self.onLeaveAnswer?(self, true)
            }
        }
        leaveTimeout = timeout
        DispatchQueue.main.asyncAfter(deadline: .now() + 1, execute: timeout)
        return true
    }

    // MARK: Find

    /// Finds `query`, ignoring case unless `caseSensitive`; the same query again moves to the next match.
    func find(_ query: String, caseSensitive: Bool, backward: Bool = false) {
        (findQuery, findsCase) = (query, caseSensitive)
        findingQuery = query
        let flags = (caseSensitive ? UInt32(STITCH_FIND_MATCH_CASE) : 0) | (backward ? UInt32(STITCH_FIND_BACKWARD) : 0)
        run { try page?.find(query, flags: flags) }
        schedule()
    }

    func findAgain(backward: Bool) {
        guard !findQuery.isEmpty else { return }
        find(findQuery, caseSensitive: findsCase, backward: backward)
    }

    /// Ends the find like the find bar's closing: the active match stays selected, the query stays for Find Next.
    func stopFind() {
        guard !findingQuery.isEmpty else { return }
        findingQuery = ""
        run { try page?.stopFind() }
    }

    // MARK: Dialogs

    /// Covers the page with `dialog`, over this tab only; the next waits until it is answered.
    func presentModalDialog(_ dialog: TabModalDialogView) {
        dialog.onFinish = { [weak self, weak dialog] in
            guard let self else { return }
            modalDialogs.removeAll { $0 === dialog }
            if let next = modalDialogs.first { next.show(in: self) }
            if modalDialogs.isEmpty { onModalDialogsChange?(self) }
        }
        modalDialogs.append(dialog)
        guard modalDialogs.count == 1 else { return }
        onModalDialogsChange?(self)
        dialog.show(in: self)
    }

    /// Answers every dialog the page waits on as dismissed: the tab closes or the page goes.
    func dismissModalDialogs() {
        guard !modalDialogs.isEmpty else { return }
        let dialogs = modalDialogs
        modalDialogs = []
        for dialog in dialogs {
            dialog.onFinish = nil
            dialog.dismiss()
        }
        onModalDialogsChange?(self)
    }

    func answerDialog(accepted: Bool, text: String?) {
        dialogRequest?.answer(UInt32(accepted ? STITCH_DECISION_ALLOW : STITCH_DECISION_DENY), text: text ?? "")
        dialogRequest = nil
    }

    func close() {
        pendingURL = nil
        dismissModalDialogs()
        leaveTimeout?.cancel()
        leaveTimeout = nil
        frameLink.invalidate()
        page = nil
        // After the page goes, so that a docked DevTools leaves the closed tab without showing it again.
        devTools?.close()
        surfaces = []
        layer?.contents = nil
    }

    /// Takes what the page's update told: its state, then the requests and notices it brings, then arms a frame if the
    /// page wants one.
    private func pageDidUpdate(_ update: StitchUpdate) {
        guard let page else { return }
        let next = (
            url: page.url.isEmpty ? url : URL(string: page.url) ?? url, title: page.title, loading: page.isLoading, progress: Double(page.progress),
            back: page.history.index > 0, forward: page.history.index + 1 < page.history.count, failure: page.failure
        )
        if (next.url, next.title, next.loading, next.progress) != (url, title, isLoading, progress)
            || (next.back, next.forward, next.failure) != (canGoBack, canGoForward, failure) {
            if next.loading, !isLoading { navigationStart = StitchScriptPage.now }
            (url, title, isLoading, progress, canGoBack, canGoForward, failure)
                = (next.url, next.title, next.loading, next.progress, next.back, next.forward, next.failure)
            onChange?(self)
        }
        if unsafe update.changed & UInt32(STITCH_CHANGED_ICONS) != 0, !page.icons.isEmpty { onIcons?(self, page.icons) }
        if unsafe update.changed & UInt32(STITCH_CHANGED_FIND) != 0, !findingQuery.isEmpty { onFind?(self, findingQuery, page.found.matches, page.found.active) }
        var permissions: [StitchHostedPage.PermissionRequest] = []
        for unsafe event in unsafe UnsafeBufferPointer(start: update.events, count: update.event_count) {
            switch unsafe event.kind {
            case UInt32(STITCH_EVENT_NEW_VIEW): unsafe open(event)
            case UInt32(STITCH_EVENT_DIALOG): unsafe dialog(event)
            case UInt32(STITCH_EVENT_PERMISSION):
                permissions.append(unsafe .init(request: StitchRequest(event.reply), name: StitchHostedPage.string(event.name), origin: StitchHostedPage.string(event.url)))
            case UInt32(STITCH_EVENT_DOWNLOAD):
                let download = unsafe StitchHostedPage.Download(
                    request: StitchRequest(event.reply), id: event.id, url: StitchHostedPage.string(event.url), name: StitchHostedPage.string(event.name),
                    size: event.total, isUser: event.user_gesture
                )
                onDownload?(self, download)
            case UInt32(STITCH_EVENT_CONTEXT_MENU):
                let (link, source) = unsafe (StitchHostedPage.string(event.url), StitchHostedPage.string(event.src_url))
                let menu = unsafe StitchHostedPage.ContextMenu(
                    point: CGPoint(x: CGFloat(event.x), y: CGFloat(event.y)), media: event.media, isEditable: event.editable,
                    linkURL: link.isEmpty ? nil : URL(string: link), sourceURL: source.isEmpty ? nil : URL(string: source),
                    selection: StitchHostedPage.string(event.text)
                )
                // The menu tracks the mouse in a loop of its own: never inside the engine's delivery or a frame.
                if let onContextMenu { DispatchQueue.main.async { [weak self] in if let self { onContextMenu(self, menu) } } }
            case UInt32(STITCH_EVENT_CLIPBOARD_READ):
                unsafe onClipboardRead?(self, StitchRequest(event.reply), StitchHostedPage.string(event.frame.origin))
            case UInt32(STITCH_EVENT_CLIPBOARD_WRITE):
                guard unsafe event.user_gesture else {
                    Self.logger.info("refused a page clipboard write without a user gesture")
                    continue
                }
                pasteboard.clearContents()
                pasteboard.setString(unsafe StitchHostedPage.string(event.text), forType: .string)
            case UInt32(STITCH_EVENT_INSPECTOR): devTools?.received(unsafe StitchHostedPage.string(event.data))
            // Unanswered, a request gets Chrome's default.
            default: break
            }
        }
        // Unheard, they are dismissed.
        if !permissions.isEmpty { onPermissionRequests?(self, permissions) }
        if let devTools {
            devTools.updateHighlight()
            // Over the frame this view shows, or the one the interface embeds, which stacks it with the page's.
            if let embedder {
                if devTools.highlight.superlayer == nil || devTools.highlight.superlayer === layer { embedder.updateEmbeds() }
            } else if let layer {
                if devTools.highlight.superlayer !== layer {
                    devTools.highlight.isGeometryFlipped = !layer.contentsAreFlipped()
                    layer.addSublayer(devTools.highlight)
                }
                // Docked DevTools resizes the view.
                if devTools.highlight.frame != layer.bounds { devTools.highlight.frame = layer.bounds }
            }
        }
        schedule()
    }

    /// A dialog the page's script waits on, or the confirmation to post a form again on a reload or a move through the
    /// history.
    private func dialog(_ event: StitchEvent) {
        dialogRequest = unsafe StitchRequest(event.reply)
        let dialog = unsafe StitchHostedPage.Dialog(kind: event.dialog, message: StitchHostedPage.string(event.text), defaultText: StitchHostedPage.string(event.name))
        if let onDialog { onDialog(self, dialog) } else { answerDialog(accepted: false, text: nil) }
    }

    /// The page's DevTools window, opened on first call.
    func showDevTools() -> StitchDevTools? {
        if let devTools { return devTools }
        guard let page else { return nil }
        do {
            devTools = try StitchDevTools(page: page, view: self, title: url?.absoluteString ?? title)
        } catch {
            Self.logger.error("stitch devtools could not open: \(String(describing: error), privacy: .public)")
            return nil
        }
        devTools?.onClose = { [weak self] in
            guard let self else { return }
            let docked = devTools?.isDocked == true
            devTools = nil
            if docked, self.page != nil { onDevToolsDock?(self) }
        }
        devTools?.onDock = { [weak self] in
            guard let self else { return }
            onDevToolsDock?(self)
        }
        if devTools?.isDocked == true { onDevToolsDock?(self) }
        return devTools
    }

    /// A link or window for another browsing context, opened as a tab where the page asks, or a link to save.
    private func open(_ event: StitchEvent) {
        let request = unsafe StitchRequest(event.reply)
        guard let url = unsafe URL(string: StitchHostedPage.string(event.url)) else { return }
        let (disposition, isUser) = unsafe (event.disposition, event.user_gesture)
        if disposition == STITCH_DISPOSITION_SAVE_TO_DISK.rawValue {
            onSaveLink?(self, url, unsafe StitchHostedPage.string(event.name))
            return
        }
        let opens = [STITCH_DISPOSITION_FOREGROUND_TAB, STITCH_DISPOSITION_BACKGROUND_TAB, STITCH_DISPOSITION_NEW_WINDOW, STITCH_DISPOSITION_POPUP]
        guard opens.contains(where: { $0.rawValue == disposition }) else { return }
        onOpen?(self, url, request, disposition == STITCH_DISPOSITION_BACKGROUND_TAB.rawValue, isUser)
    }

    // MARK: Frames

    /// Arms the display link while the shown page wants frames, and nothing else.
    func schedule() {
        var wake: StitchWake?
        run { wake = try page?.wake() }
        if wake?.title_changed != 0, let page {
            var tip = ""
            run { tip = try page.pointerTitle() }
            if toolTip ?? "" != tip { toolTip = tip.isEmpty ? nil : tip }
        }
        if let wake, wake.changed & UInt32(STITCH_WAKE_CHANGED_BEFORE_UNLOAD) != 0, let page {
            var leave: Bool?
            run { leave = try page.beforeUnloadResult() }
            if let leave {
                leaveTimeout?.cancel()
                leaveTimeout = nil
                onLeaveAnswer?(self, leave)
            }
        }
        if wake?.kind == STITCH_WAKE_NEXT_FRAME, isShown { frameLink.start() } else { frameLink.stop() }
    }

    /// Whether the frame went undrawn while shown.
    private func tick(_ link: CADisplayLink) -> Bool {
        let drew = drawFrame(at: UInt64(link.targetTimestamp * 1_000_000_000))
        schedule()
        return isShown && !drew
    }

    /// Draws into the first surface the window server no longer reads, else waits for the next tick: whether it drew.
    private func drawFrame(at time: UInt64) -> Bool {
        if let embedder {
            var drew = false
            run { drew = try page?.drawOwn(time: time) ?? false }
            if drew { embedder.updateEmbeds() }
            return drew
        }
        guard isShown, let page, !surfaces.isEmpty else { return false }
        var free = surfaces.indices.first { ($0 != front || frames == 0) && !surfaces[$0].isInUse }
        busyDraws = free == nil ? busyDraws + 1 : 0
        if free == nil, busyDraws >= 2, surfaces.count <= Self.surfaceCount, let model = surfaces.first {
            // The window server kept every surface a second tick: one more, until the view is hidden.
            run { surfaces.append(try ChromeView.makeSurface(width: model.width, height: model.height)) }
            presented.append(0)
            free = surfaces.count - 1
        }
        guard let back = free else { return false }
        let age = presented[back] == 0 ? 0 : UInt32(frames + 1 - presented[back])
        var damage: StitchRect?
        run { damage = try page.draw(into: surfaces[back], age: age, time: time) }
        guard damage != nil, let layer else { return false }
        frames += 1
        presented[back] = frames
        front = back
        let surface = surfaces[back]
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        layer.contents = surface
        layer.contentsRect = CGRect(
            x: 0, y: 0, width: CGFloat(pageSize.width) / CGFloat(surface.width), height: CGFloat(pageSize.height) / CGFloat(surface.height)
        )
        CATransaction.commit()
        return true
    }

    // MARK: Visibility and size

    override func viewWillMove(toWindow newWindow: NSWindow?) {
        let center = NotificationCenter.default
        for name in [NSWindow.didChangeOcclusionStateNotification, NSWindow.didBecomeKeyNotification, NSWindow.didResignKeyNotification] {
            center.removeObserver(self, name: name, object: nil)
        }
        guard let newWindow else { return }
        center.addObserver(self, selector: #selector(occlusionChanged), name: NSWindow.didChangeOcclusionStateNotification, object: newWindow)
        center.addObserver(self, selector: #selector(windowKeyChanged), name: NSWindow.didBecomeKeyNotification, object: newWindow)
        center.addObserver(self, selector: #selector(windowKeyChanged), name: NSWindow.didResignKeyNotification, object: newWindow)
    }

    override func viewDidMoveToWindow() {
        // The link holds the view: it goes with the window, but for an embedded page's, which follows the interface.
        if unsafe window == nil, embedder == nil { frameLink.invalidate() }
        updateVisibility()
    }
    override func viewDidHide() { updateVisibility() }
    override func viewDidUnhide() { updateVisibility() }
    @objc private func occlusionChanged() { updateVisibility() }
    override func viewDidChangeBackingProperties() { resizePage() }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        resizePage()
    }

    override func viewDidChangeEffectiveAppearance() {
        layer?.backgroundColor = NSColor.textBackgroundColor.cgColor
        run { try page?.setColorScheme(dark: effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua) }
        schedule()
    }

    /// Wakes the page and draws its frame into its own surfaces as an embedded page does, before `chrome` shows it: the
    /// interface then shows a current frame the moment it embeds the page. Whether the page is drawing.
    func prepareEmbed(in chrome: ChromeView) -> Bool {
        guard embedder == nil, let page, modalDialogs.isEmpty, devTools?.isDocked != true else { return false }
        frameLink.invalidate()
        frameLink.source = chrome
        embedder = chrome
        isShown = true
        isPreparingEmbed = true
        run { try page.setLifecycle(STITCH_LIFECYCLE_VISIBLE) }
        _ = drawFrame(at: StitchScriptPage.now)
        schedule()
        return true
    }

    /// Shows the page in the interface's element named `name` instead of this view: whether the interface took it.
    func embed(in chrome: ChromeView, as name: String) -> Bool {
        guard let page, chrome.embed(name, tab: page) else { return false }
        isPreparingEmbed = false
        frameLink.invalidate()
        frameLink.source = chrome
        embedder = chrome
        isShown = true
        schedule()
        return true
    }

    /// Takes the page back from the interface: this view shows it again once it is in a window.
    func unembed(from chrome: ChromeView, as name: String) {
        guard embedder === chrome else { return }
        // A page drawn ahead is in no element of the interface: it only goes hidden again.
        if isPreparingEmbed { run { try page?.setLifecycle(STITCH_LIFECYCLE_HIDDEN) } } else { chrome.unembed(name) }
        isPreparingEmbed = false
        embedder = nil
        isShown = false
        frameLink.invalidate()
        frameLink.source = self
        presented = presented.map { _ in 0 }
        updateVisibility()
    }

    @objc private func windowKeyChanged() {
        guard isShown, embedder == nil else { return }
        run { try page?.setLifecycle(unsafe window?.isKeyWindow == true ? STITCH_LIFECYCLE_VISIBLE_FOCUSED : STITCH_LIFECYCLE_VISIBLE) }
        if unsafe window?.firstResponder === self {
            send(makeInput(unsafe window?.isKeyWindow == true ? STITCH_INPUT_WINDOW_FOCUS : STITCH_INPUT_WINDOW_BLUR, nil))
        }
    }

    /// Shown: surfaces and a whole frame. Hidden: the shown frame stays, the other surfaces go, and the page is hidden,
    /// its helper freeing what drawing keeps.
    private func updateVisibility() {
        guard embedder == nil else { return }
        let shown = unsafe !isHiddenOrHasHiddenAncestor && window.map { $0.occlusionState.contains(.visible) } == true
        guard shown != isShown else { return }
        isShown = shown
        if shown {
            run { try page?.setLifecycle(unsafe window?.isKeyWindow == true ? STITCH_LIFECYCLE_VISIBLE_FOCUSED : STITCH_LIFECYCLE_VISIBLE) }
            resizePage()
        } else {
            frameLink.stop()
            let kept = surfaces.indices.contains(front) ? [surfaces[front]] : []
            (surfaces, presented, front) = (kept, kept.map { _ in 0 }, 0)
            run { try page?.setLifecycle(STITCH_LIFECYCLE_HIDDEN) }
        }
        schedule()
    }

    /// The viewport follows the view's size while hidden too, so a tab shown later needs no relayout.
    private func resizePage() {
        guard embedder == nil, let page, bounds.width >= 1, bounds.height >= 1 else { return }
        let backing = scale
        layer?.contentsScale = backing
        run {
            try page.resize(width: Int(bounds.width.rounded(.up)), height: Int(bounds.height.rounded(.up)), scale: backing)
            pageSize = try page.deviceSize()
            if isShown, surfaces.count < Self.surfaceCount || surfaces.contains(where: { $0.width < pageSize.width || $0.height < pageSize.height }) {
                surfaces = try (0..<Self.surfaceCount).map { _ in try ChromeView.makeSurface(width: pageSize.width, height: pageSize.height) }
            }
            presented = Array(repeating: 0, count: surfaces.count)
        }
        schedule()
    }

    // MARK: Input

    override func becomeFirstResponder() -> Bool {
        if unsafe window?.isKeyWindow == true { send(makeInput(STITCH_INPUT_WINDOW_FOCUS, nil)) }
        return true
    }

    override func resignFirstResponder() -> Bool {
        unmarkText()
        send(makeInput(STITCH_INPUT_WINDOW_BLUR, nil))
        return true
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self))
    }

    override func mouseMoved(with event: NSEvent) { send(makeInput(STITCH_INPUT_POINTER_MOVE, event)) }
    override func mouseExited(with event: NSEvent) { send(makeInput(STITCH_INPUT_POINTER_LEAVE, event)) }
    override func mouseDown(with event: NSEvent) {
        unsafe window?.makeFirstResponder(self)
        press(STITCH_INPUT_POINTER_DOWN, event)
    }
    override func mouseDragged(with event: NSEvent) { send(makeInput(STITCH_INPUT_POINTER_MOVE, event)) }
    override func mouseUp(with event: NSEvent) { press(STITCH_INPUT_POINTER_UP, event) }
    override func rightMouseDown(with event: NSEvent) { press(STITCH_INPUT_POINTER_DOWN, event) }
    override func rightMouseDragged(with event: NSEvent) { send(makeInput(STITCH_INPUT_POINTER_MOVE, event)) }
    override func rightMouseUp(with event: NSEvent) { press(STITCH_INPUT_POINTER_UP, event) }
    override func otherMouseDown(with event: NSEvent) { press(STITCH_INPUT_POINTER_DOWN, event) }
    override func otherMouseDragged(with event: NSEvent) { send(makeInput(STITCH_INPUT_POINTER_MOVE, event)) }
    override func otherMouseUp(with event: NSEvent) { press(STITCH_INPUT_POINTER_UP, event) }

    private func press(_ kind: StitchInputKind, _ event: NSEvent) {
        if kind == STITCH_INPUT_POINTER_DOWN, event.buttonNumber == 0 { controlClick = event.modifierFlags.contains(.control) }
        var input = makeInput(kind, event)
        // The DOM's `button`: AppKit numbers the right button 1 and the middle 2, the DOM the other way round.
        input.button = controlClick && event.buttonNumber == 0 ? 2 : UInt32([0: 0, 1: 2, 2: 1][event.buttonNumber] ?? min(event.buttonNumber, 255))
        input.clickCount = UInt32(min(event.clickCount, 255))
        send(input)
        if kind == STITCH_INPUT_POINTER_UP, event.buttonNumber == 0 { controlClick = false }
    }

    override func scrollWheel(with event: NSEvent) {
        var input = makeInput(STITCH_INPUT_WHEEL, event)
        // Device pixels, as the DOM's deltaMode 0; AppKit's deltas point the other way, and a notched wheel counts lines.
        let factor = Float(scale) * (event.hasPreciseScrollingDeltas ? 1 : 40)
        (input.dx, input.dy) = (-Float(event.scrollingDeltaX) * factor, -Float(event.scrollingDeltaY) * factor)
        input.wheelPhase = ChromeView.wheelPhase(event)
        send(input)
    }

    /// The system's key bindings run first: the key down carries the editor commands they give, and the text they type
    /// goes to the page after it, in order.
    override func keyDown(with event: NSEvent) {
        keyCommands = []
        interpretKeyEvents([event])
        let commands = keyCommands ?? []
        let textCalls = keyTextCalls
        (keyCommands, keyTextCalls) = (nil, [])
        key(event, down: true, commands: commands.joined(separator: ","))
        for call in textCalls { call() }
    }
    override func keyUp(with event: NSEvent) { key(event, down: false) }

    private func key(_ event: NSEvent, down: Bool, commands: String = "") {
        var input = makeInput(down ? STITCH_INPUT_KEY_DOWN : STITCH_INPUT_KEY_UP, event)
        input.commands = commands
        input.isRepeat = event.isARepeat
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        let typed = flags.contains(.command) || flags.contains(.control) ? event.charactersIgnoringModifiers : event.characters
        input.key = ChromeView.keyNames[event.keyCode] ?? typed ?? ""
        input.code = ChromeView.codes[event.keyCode] ?? ""
        send(input)
    }

    private func makeInput(_ kind: StitchInputKind, _ event: NSEvent?) -> StitchScriptPage.Input {
        var input = StitchScriptPage.Input(kind: kind, timestamp: event.map { UInt64($0.timestamp * 1_000_000_000) } ?? StitchScriptPage.now)
        guard let event else { return input }
        if event.type != .keyDown, event.type != .keyUp {
            let point = convert(event.locationInWindow, from: nil)
            (input.x, input.y) = (Float(point.x), Float(point.y))
            var buttons = NSEvent.pressedMouseButtons
            switch event.type {
            case .leftMouseDown, .leftMouseDragged, .rightMouseDown, .rightMouseDragged, .otherMouseDown, .otherMouseDragged:
                buttons |= 1 << event.buttonNumber
            case .leftMouseUp, .rightMouseUp, .otherMouseUp: buttons &= ~(1 << event.buttonNumber)
            default: break
            }
            if controlClick, buttons & 1 != 0 { buttons = buttons & ~1 | 2 }
            input.buttons = UInt32(buttons & 0x1F)
        }
        input.modifiers = ChromeView.modifierBits(event.modifierFlags)
        return input
    }

    private func send(_ input: StitchScriptPage.Input) {
        run { try page?.input(input) }
        schedule()
    }

    // MARK: Edit menu

    @objc func copy(_ sender: Any?) { send(makeInput(STITCH_INPUT_COPY, nil)) }
    @objc func cut(_ sender: Any?) { send(makeInput(STITCH_INPUT_CUT, nil)) }

    @objc func paste(_ sender: Any?) {
        var input = makeInput(STITCH_INPUT_PASTE, nil)
        input.key = pasteboard.string(forType: .string) ?? ""
        send(input)
    }

    @objc func pasteAsPlainText(_ sender: Any?) { paste(sender) }
    override func selectAll(_ sender: Any?) { send(makeInput(STITCH_INPUT_SELECT_ALL, nil)) }
    @objc func undo(_ sender: Any?) { send(makeInput(STITCH_INPUT_UNDO, nil)) }
    @objc func redo(_ sender: Any?) { send(makeInput(STITCH_INPUT_REDO, nil)) }
    @objc func delete(_ sender: Any?) { send(makeInput(STITCH_INPUT_DELETE, nil)) }

    // MARK: Engine

    /// Runs a Stitch call; a failure is logged and the page goes on, as a call on a page whose helper ended fails until
    /// the next load replaces it.
    private func run(_ call: () throws -> Void) {
        do {
            try call()
        } catch {
            Self.logger.error("stitch tab call failed: \(String(describing: error), privacy: .public)")
        }
    }

    @objc private func powerStateChanged() {
        run { try page?.setLowPower(ProcessInfo.processInfo.isLowPowerModeEnabled) }
        schedule()
    }

    @objc private func accessibilityDisplayChanged() {
        run {
            try page?.setReducedMotion(NSWorkspace.shared.accessibilityDisplayShouldReduceMotion)
            try page?.setContrast(more: NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast)
        }
        schedule()
    }
}

extension StitchTabView: NSMenuItemValidation {
    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        let editing = [#selector(copy(_:)), #selector(cut(_:)), #selector(delete(_:)), #selector(paste(_:)), #selector(pasteAsPlainText(_:)),
                       #selector(undo(_:)), #selector(redo(_:))]
        guard let action = item.action, editing.contains(action) else { return page != nil }
        var state: StitchEditState?
        run { state = try page?.editState() }
        guard let state else { return false }
        switch action {
        case #selector(copy(_:)): return state.has_selection != 0
        case #selector(cut(_:)), #selector(delete(_:)): return state.has_selection != 0 && state.editable != 0
        case #selector(undo(_:)): return state.can_undo != 0
        case #selector(redo(_:)): return state.can_redo != 0
        default: return state.editable != 0
        }
    }
}

/// Typed and committed text goes to the page after its key. A hosted page shows no marked text yet: an input method's
/// text goes in once committed.
extension StitchTabView: @MainActor NSTextInputClient {
    func insertText(_ string: Any, replacementRange: NSRange) {
        let text = (string as? NSAttributedString)?.string ?? string as? String ?? ""
        guard keyCommands == nil else { return keyTextCalls.append { [weak self] in self?.insertText(text, replacementRange: replacementRange) } }
        markedText = ""
        guard !text.isEmpty else { return }
        var input = makeInput(STITCH_INPUT_TEXT, nil)
        input.key = text
        send(input)
    }

    override func doCommand(by selector: Selector) {
        let name = String(NSStringFromSelector(selector).dropLast())
        guard keyCommands != nil, name != "noop", !name.hasPrefix("insert") else { return }
        let renamed = ["pageDown": "MovePageDown", "pageUp": "MovePageUp", "pageDownAndModifySelection": "MovePageDownAndModifySelection",
                       "pageUpAndModifySelection": "MovePageUpAndModifySelection"]
        keyCommands?.append(renamed[name] ?? name)
    }

    func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
        markedText = (string as? NSAttributedString)?.string ?? string as? String ?? ""
    }

    func unmarkText() {
        guard !markedText.isEmpty else { return }
        insertText(markedText, replacementRange: NSRange(location: NSNotFound, length: 0))
        inputContext?.discardMarkedText()
    }

    func hasMarkedText() -> Bool { !markedText.isEmpty }
    func markedRange() -> NSRange { markedText.isEmpty ? NSRange(location: NSNotFound, length: 0) : NSRange(location: 0, length: markedText.utf16.count) }
    func selectedRange() -> NSRange { NSRange(location: NSNotFound, length: 0) }
    func attributedSubstring(forProposedRange range: NSRange, actualRange: NSRangePointer?) -> NSAttributedString? { nil }
    func validAttributesForMarkedText() -> [NSAttributedString.Key] { [] }
    func characterIndex(for point: NSPoint) -> Int { NSNotFound }

    /// Under the view's top left: the engine gives no caret box for a hosted page yet.
    func firstRect(forCharacterRange range: NSRange, actualRange: NSRangePointer?) -> NSRect {
        guard let window = unsafe window else { return .zero }
        return window.convertToScreen(convert(NSRect(x: 0, y: 0, width: 0, height: 20), to: nil))
    }
}
