import AppKit
import CoreImage
import IOSurface
import OSLog
import QuartzCore
import StitchC

/// A web tab on Stitch: its page runs in a sandboxed helper of its profile's session, Stitch draws it in layers under
/// this view's, on a display link that runs only while the shown page draws, and the view sends it the user's input.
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
    /// The URL, title, loading or history changed.
    var onChange: ((StitchTabView) -> Void)?
    /// The page asked for `url` in another tab or a window, with the user's activation or not: a page made with `request`
    /// opens it, any answer refuses it.
    var onOpen: ((StitchTabView, _ url: URL, _ request: StitchRequest, _ inBackground: Bool, _ isUser: Bool) -> Void)?
    /// A document of `origin` reads the clipboard: the host answers `request` with its text; without a listener it is refused.
    var onClipboardRead: ((StitchTabView, StitchRequest, _ origin: String) -> Void)?
    /// A response the page does not show, or a link it saves, for the host to save.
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
    /// The page asked by `askToLeave` may close.
    var onMayClose: ((StitchTabView) -> Void)?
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
    /// An agent's session on the page, from its first use of the tab until the page goes.
    var agentSession: AgentStitchSession?
    /// Agent calls running on the page: unshown, it is visible while one runs, as Chrome's tab a DevTools client drives.
    var agentCalls = 0 {
        didSet {
            guard (agentCalls > 0) != (oldValue > 0) else { return }
            attachPage()
        }
    }
    /// The snapshots asked, by tag, answered by the page's STITCH_EVENT_SNAPSHOT.
    private var snapshots: [UInt64: CheckedContinuation<CGImage?, Never>] = [:]
    private var nextSnapshot: UInt64 = 1
    /// The site of the page that showed the last dialog, and the one whose further dialogs the user stopped.
    var lastDialogOrigin: String?
    var suppressedDialogOrigin: String?
    /// The dialog the page's script waits on, answered by `answerDialog`.
    private var dialogRequest: StitchRequest?

    /// Shown by the interface while embedded, else while in a window on screen.
    var isShown: Bool {
        unsafe embedder != nil || !isHiddenOrHasHiddenAncestor && window.map { $0.occlusionState.contains(.visible) } == true
    }
    /// Shown for `embedder` before it shows the page, which `embed` ends.
    private(set) var isPreparingEmbed = false
    /// The interface showing this page in one of its elements: it sizes the page, sets its lifecycle, routes its input
    /// and attaches the page to a view of its own.
    private(set) weak var embedder: ChromeView?
    /// The left button went down with Control, AppKit's secondary click: the page gets the right button until it is up.
    private var controlClick = false
    /// While the system's key bindings run for a key down: the key, sent before the first text they give, and the
    /// editor commands they give, joined by ',', kept across keys so a key allocates nothing.
    private var pendingKey: NSEvent?
    private var keyCommands = ""
    /// The input method's marked text, and its last caret box in this view for when the page gives none.
    private var markedText = ""
    private var markedRect = NSRect(x: 0, y: 0, width: 0, height: 20)
    var pasteboard = NSPasteboard.general
    private static let logger = Logger(liloCategory: "stitch-tab")

    init(id: UUID, session: StitchSessionRef, frame: NSRect = NSRect(x: 0, y: 0, width: 800, height: 600)) {
        self.id = id
        self.session = session
        super.init(frame: frame)
        wantsLayer = true
        layerContentsRedrawPolicy = .never
        layer?.backgroundColor = NSColor.textBackgroundColor.cgColor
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
        if let page {
            dismissModalDialogs()
            var navigated = false
            run { try page.navigate(to: url.absoluteString); navigated = true }
            if navigated {
                self.url = url
                isLoading = true
                onChange?(self)
                return
            }
        }
        pendingURL = url
        var waited = false
        session.afterCookies { [weak self] in
            guard let self, let url = pendingURL else { return }
            pendingURL = nil
            adopt {
                try StitchHostedPage(
                    session: session, url: url.absoluteString, width: Int(bounds.width), height: Int(bounds.height), scale: scale,
                    visibility: pageVisibility()
                )
            }
            if waited { onLatePage?(self) }
        }
        waited = true
        self.url = url
        isLoading = true
        onChange?(self)
    }

    /// Opens `url` as the new-page `request` of another page asks, with the asking document's request.
    func open(_ request: StitchRequest, url: URL) {
        adopt {
            try StitchHostedPage(
                session: session, url: url.absoluteString, opening: request, width: Int(bounds.width), height: Int(bounds.height), scale: scale,
                visibility: pageVisibility()
            )
        }
        self.url = url
        isLoading = true
        onChange?(self)
    }

    private func adopt(_ make: () throws -> StitchHostedPage) {
        dismissModalDialogs()
        devTools?.close()
        endAgentSession()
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
        attachPage()
        zoom = nil
    }

    /// The page's own zoom, nil to follow the session's default.
    private(set) var zoom: Double?

    func setZoom(_ zoom: Double?) {
        self.zoom = zoom
        run { try page?.setZoom(percent: zoom.map { min(max(Int(($0 * 100).rounded()), 25), 500) } ?? 0) }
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

    /// Closes the page once its beforeunload handlers let it: false when there is no page to ask, else `onMayClose`
    /// hears when it may.
    func askToLeave() -> Bool {
        dismissModalDialogs()
        guard let page, !page.hasEnded else { return false }
        var asked = false
        run {
            try page.close()
            asked = true
        }
        return asked
    }

    // MARK: Find

    /// Finds `query`, ignoring case unless `caseSensitive`; the same query again moves to the next match.
    func find(_ query: String, caseSensitive: Bool, backward: Bool = false) {
        (findQuery, findsCase) = (query, caseSensitive)
        findingQuery = query
        let flags = (caseSensitive ? UInt32(STITCH_FIND_MATCH_CASE) : 0) | (backward ? UInt32(STITCH_FIND_BACKWARD) : 0)
        run { try page?.find(query, flags: flags) }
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
        endAgentSession()
        page = nil
        // After the page goes, so that a docked DevTools leaves the closed tab without showing it again.
        devTools?.close()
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
            case UInt32(STITCH_EVENT_CLOSE): onMayClose?(self)
            case UInt32(STITCH_EVENT_INSPECTOR):
                let message = unsafe StitchHostedPage.string(event.data)
                // The agent's replies are its own; the events go to both.
                if agentSession?.received(message) != true { devTools?.received(message) }
            case UInt32(STITCH_EVENT_SNAPSHOT):
                guard let waiter = unsafe snapshots.removeValue(forKey: event.id) else { continue }
                // The surface is borrowed for the update: its pixels are copied now.
                let image = unsafe event.surface.map { surface in
                    let image = CIImage(ioSurface: unsafe Unmanaged<IOSurface>.fromOpaque(surface).takeUnretainedValue())
                    return CIContext().createCGImage(image, from: image.extent)
                }
                waiter.resume(returning: image ?? nil)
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
        readWake()
    }

    /// A dialog the page's script waits on, or the confirmation to post a form again on a reload or a move through the
    /// history.
    private func dialog(_ event: StitchEvent) {
        dialogRequest = unsafe StitchRequest(event.reply)
        let dialog = unsafe StitchHostedPage.Dialog(kind: event.dialog, message: StitchHostedPage.string(event.text), defaultText: StitchHostedPage.string(event.name))
        if let onDialog { onDialog(self, dialog) } else { answerDialog(accepted: false, text: nil) }
    }

    /// The whole viewport at `scale` pixels per point, drawn by the engine whether the tab is shown or not; nil without a
    /// page or a frame.
    func snapshot(scale: CGFloat) async -> CGImage? {
        guard let page else { return nil }
        let tag = nextSnapshot
        nextSnapshot += 1
        return await withCheckedContinuation { continuation in
            do {
                try page.snapshot(scale: Float(scale), tag: tag)
                snapshots[tag] = continuation
            } catch {
                continuation.resume(returning: nil)
            }
        }
    }

    private func endAgentSession() {
        if agentSession?.isProfiling == true { agentCalls -= 1 }
        agentSession?.close()
        agentSession = nil
        for waiter in snapshots.values { waiter.resume(returning: nil) }
        snapshots = [:]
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

    /// A link or window for another browsing context, opened as a tab where the page asks.
    private func open(_ event: StitchEvent) {
        let request = unsafe StitchRequest(event.reply)
        guard let url = unsafe URL(string: StitchHostedPage.string(event.url)) else { return }
        let (disposition, isUser) = unsafe (event.disposition, event.user_gesture)
        let opens = [STITCH_DISPOSITION_FOREGROUND_TAB, STITCH_DISPOSITION_BACKGROUND_TAB, STITCH_DISPOSITION_NEW_WINDOW, STITCH_DISPOSITION_POPUP]
        guard opens.contains(where: { $0.rawValue == disposition }) else { return }
        onOpen?(self, url, request, disposition == STITCH_DISPOSITION_BACKGROUND_TAB.rawValue, isUser)
    }

    // MARK: Pointer title and text input

    /// Shows the title of the element under the pointer as the view's tooltip once it changes, and has the input method
    /// read the focused field's geometry again once it changes.
    private func readWake() {
        var wake: StitchWake?
        run { wake = try page?.wake() }
        guard let wake, let page else { return }
        if wake.changed & STITCH_WAKE_CHANGED_TEXT_INPUT != 0 {
            var state: StitchTextInput?
            run { try unsafe state = page.textInput() }
            // The focus left the field: the page ended the composition. A field still focused may lag behind a new one.
            if !markedText.isEmpty, unsafe state?.editable ?? 0 == 0 {
                markedText = ""
                inputContext?.discardMarkedText()
            }
            inputContext?.invalidateCharacterCoordinates()
        }
        guard wake.title_changed != 0 else { return }
        var tip = ""
        run { tip = try page.pointerTitle() }
        if toolTip ?? "" != tip { toolTip = tip.isEmpty ? nil : tip }
    }

    // MARK: Visibility and size

    // Stitch follows the attached view's size, scale, occlusion and key window itself; these it cannot observe.
    override func viewDidMoveToWindow() { updateVisibility() }
    override func viewDidHide() { updateVisibility() }
    override func viewDidUnhide() { updateVisibility() }

    override func viewDidChangeEffectiveAppearance() { layer?.backgroundColor = NSColor.textBackgroundColor.cgColor }

    /// Wakes the page before `chrome` shows it, so that it has laid out the moment the interface embeds it. Whether the
    /// page woke.
    func prepareEmbed(in chrome: ChromeView) -> Bool {
        guard embedder == nil, let page, modalDialogs.isEmpty, devTools?.isDocked != true else { return false }
        embedder = chrome
        isPreparingEmbed = true
        // Attached nowhere, the page is woken by its state, set first so that it never goes hidden between.
        run {
            try page.show(width: Int(bounds.width.rounded(.up)), height: Int(bounds.height.rounded(.up)), scale: scale)
            try page.attach(to: nil)
        }
        return true
    }

    /// Shows the page in the interface's element named `name` instead of this view: whether the interface took it.
    func embed(in chrome: ChromeView, as name: String) -> Bool {
        // A page shows in one window at a time: the interface of another lets it go first.
        if let previous = embedder, previous !== chrome { unembed(from: previous, as: name) }
        guard let page, chrome.embed(name, tab: page) else { return false }
        isPreparingEmbed = false
        embedder = chrome
        return true
    }

    /// Takes the page back from the interface: this view shows it again once it is in a window.
    func unembed(from chrome: ChromeView, as name: String) {
        guard embedder === chrome else { return }
        // A page drawn ahead is in no element of the interface: it only goes hidden again.
        if isPreparingEmbed { run { try page?.setVisibility(UInt32(STITCH_VISIBILITY_HIDDEN)) } } else if let page { chrome.unembed(name, tab: page) }
        isPreparingEmbed = false
        embedder = nil
        attachPage()
        updateVisibility()
    }

    /// Attached to this view, the page follows it; an unshown page an agent drives is attached nowhere and visible, as
    /// its state says, until the calls end or the view shows.
    private func attachPage() {
        guard embedder == nil, let page else { return }
        if agentCalls > 0, !isShown {
            guard page.attachedView != nil else { return }
            run {
                try page.show(width: Int(bounds.width.rounded(.up)), height: Int(bounds.height.rounded(.up)), scale: scale)
                try page.attach(to: nil)
            }
        } else if page.attachedView !== self {
            // Attached first, so that the hidden state is only kept for the next time the page is attached nowhere.
            run {
                try page.attach(to: self)
                try page.setVisibility(UInt32(STITCH_VISIBILITY_HIDDEN))
            }
        }
    }

    /// The visibility a page starts with: hidden unless shown or driven by an agent, focused while the view has the key
    /// window's keyboard focus.
    private func pageVisibility() -> UInt32 {
        guard isShown || agentCalls > 0 else { return UInt32(STITCH_VISIBILITY_HIDDEN) }
        return UInt32(unsafe window?.firstResponder === self && window?.isKeyWindow == true ? STITCH_VISIBILITY_FOCUSED : STITCH_VISIBILITY_VISIBLE)
    }

    /// The attached page reads this view again.
    private func updateVisibility() {
        guard embedder == nil else { return }
        if agentCalls > 0 { attachPage() }
        run { try page?.hostChanged() }
    }

    // MARK: Input

    override func becomeFirstResponder() -> Bool {
        run { try page?.hostChanged() }
        return true
    }

    override func resignFirstResponder() -> Bool {
        unmarkText()
        run { try page?.hostChanged() }
        return true
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self))
    }

    override func mouseMoved(with event: NSEvent) { unsafe send(makeInput(STITCH_INPUT_KIND_POINTER_MOVE, event)) }
    override func mouseExited(with event: NSEvent) { unsafe send(makeInput(STITCH_INPUT_KIND_POINTER_LEAVE, event)) }
    override func mouseDown(with event: NSEvent) {
        unsafe window?.makeFirstResponder(self)
        press(STITCH_INPUT_KIND_POINTER_DOWN, event)
    }
    override func mouseDragged(with event: NSEvent) { unsafe send(makeInput(STITCH_INPUT_KIND_POINTER_MOVE, event)) }
    override func mouseUp(with event: NSEvent) { press(STITCH_INPUT_KIND_POINTER_UP, event) }
    override func rightMouseDown(with event: NSEvent) { press(STITCH_INPUT_KIND_POINTER_DOWN, event) }
    override func rightMouseDragged(with event: NSEvent) { unsafe send(makeInput(STITCH_INPUT_KIND_POINTER_MOVE, event)) }
    override func rightMouseUp(with event: NSEvent) { press(STITCH_INPUT_KIND_POINTER_UP, event) }
    override func otherMouseDown(with event: NSEvent) { press(STITCH_INPUT_KIND_POINTER_DOWN, event) }
    override func otherMouseDragged(with event: NSEvent) { unsafe send(makeInput(STITCH_INPUT_KIND_POINTER_MOVE, event)) }
    override func otherMouseUp(with event: NSEvent) { press(STITCH_INPUT_KIND_POINTER_UP, event) }

    private func press(_ kind: UInt32, _ event: NSEvent) {
        if kind == STITCH_INPUT_KIND_POINTER_DOWN, event.buttonNumber == 0 { controlClick = event.modifierFlags.contains(.control) }
        var input = unsafe makeInput(kind, event)
        // The DOM's `button`: AppKit numbers the right button 1 and the middle 2, the DOM the other way round.
        let button: UInt32 = switch event.buttonNumber {
        case 0: controlClick ? 2 : 0
        case 1: 2
        case 2: 1
        default: UInt32(min(event.buttonNumber, 255))
        }
        unsafe (input.button, input.click_count) = (button, UInt32(min(event.clickCount, 255)))
        unsafe send(input)
        if kind == STITCH_INPUT_KIND_POINTER_UP, event.buttonNumber == 0 { controlClick = false }
    }

    override func scrollWheel(with event: NSEvent) {
        var input = unsafe makeInput(STITCH_INPUT_KIND_WHEEL, event)
        // Device pixels, as the DOM's deltaMode 0; AppKit's deltas point the other way, and a notched wheel counts lines.
        let factor = Float(scale) * (event.hasPreciseScrollingDeltas ? 1 : 40)
        unsafe (input.dx, input.dy) = (-Float(event.scrollingDeltaX) * factor, -Float(event.scrollingDeltaY) * factor)
        unsafe input.phase = ChromeView.wheelPhase(event).rawValue
        // The gestures the page leaves swipe its history over this view, as a WebKit tab's under the system's setting.
        unsafe (input.swipes, input.swipe_view) = (NSEvent.isSwipeTrackingFromScrollEventsEnabled, Unmanaged.passUnretained(self).toOpaque())
        unsafe send(input)
    }

    override func magnify(with event: NSEvent) {
        var input = unsafe makeInput(STITCH_INPUT_KIND_MAGNIFY, event)
        let phase = switch event.phase {
        case .began: STITCH_WHEEL_PHASE_BEGAN
        case .changed: STITCH_WHEEL_PHASE_CHANGED
        case .ended, .cancelled: STITCH_WHEEL_PHASE_ENDED
        default: STITCH_WHEEL_PHASE_UNKNOWN
        }
        unsafe (input.dy, input.phase) = (Float(event.magnification), phase.rawValue)
        unsafe send(input)
    }

    override func smartMagnify(with event: NSEvent) { unsafe send(makeInput(STITCH_INPUT_KIND_SMART_MAGNIFY, event)) }

    /// The system's key bindings run first: the key down carries the editor commands they give, and the text they type
    /// goes to the page after it.
    override func keyDown(with event: NSEvent) {
        keyCommands.removeAll(keepingCapacity: true)
        pendingKey = event
        // As interpretKeyEvents, without its array.
        _ = inputContext?.handleEvent(event)
        sendPendingKey()
    }
    override func keyUp(with event: NSEvent) { key(event, down: false) }

    /// The engine makes a key composing when a composition is open as it comes, so the key goes before its text.
    private func sendPendingKey() {
        guard let event = pendingKey else { return }
        pendingKey = nil
        key(event, down: true)
    }

    private func key(_ event: NSEvent, down: Bool) {
        var input = unsafe makeInput(down ? STITCH_INPUT_KIND_KEY_DOWN : STITCH_INPUT_KIND_KEY_UP, event)
        unsafe input.repeat = event.isARepeat
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        let typed = flags.contains(.command) || flags.contains(.control) ? event.charactersIgnoringModifiers : event.characters
        unsafe send(input, key: ChromeView.keyNames[event.keyCode] ?? typed ?? "", code: ChromeView.codes[event.keyCode] ?? "", commands: down ? keyCommands : "")
    }

    private func makeInput(_ kind: UInt32, _ event: NSEvent?) -> StitchInput {
        var input = unsafe StitchInput()
        unsafe (input.kind, input.time_ns) = (kind, event.map { UInt64($0.timestamp * 1_000_000_000) } ?? StitchScriptPage.now)
        guard let event else { return unsafe input }
        if event.type != .keyDown, event.type != .keyUp {
            let point = convert(event.locationInWindow, from: nil)
            var buttons = NSEvent.pressedMouseButtons
            switch event.type {
            case .leftMouseDown, .leftMouseDragged, .rightMouseDown, .rightMouseDragged, .otherMouseDown, .otherMouseDragged:
                buttons |= 1 << event.buttonNumber
            case .leftMouseUp, .rightMouseUp, .otherMouseUp: buttons &= ~(1 << event.buttonNumber)
            default: break
            }
            if controlClick, buttons & 1 != 0 { buttons = buttons & ~1 | 2 }
            unsafe (input.x, input.y, input.buttons) = (Float(point.x), Float(point.y), UInt32(buttons & 0x1F))
        }
        unsafe input.modifiers = ChromeView.modifierBits(event.modifierFlags)
        return unsafe input
    }

    private func send(_ input: StitchInput, key: String = "", code: String = "", commands: String = "", text: String = "") {
        run { try unsafe page?.input(input, key: key, code: code, commands: commands, text: text) }
        readWake()
    }

    // MARK: Edit menu

    private func edit(_ command: UInt32, text: String = "") {
        var input = unsafe makeInput(STITCH_INPUT_KIND_EDIT, nil)
        unsafe input.command = command
        unsafe send(input, text: text)
    }

    @objc func copy(_ sender: Any?) { edit(STITCH_EDIT_COMMAND_COPY) }
    @objc func cut(_ sender: Any?) { edit(STITCH_EDIT_COMMAND_CUT) }
    @objc func paste(_ sender: Any?) { edit(STITCH_EDIT_COMMAND_PASTE, text: pasteboard.string(forType: .string) ?? "") }
    @objc func pasteAsPlainText(_ sender: Any?) { paste(sender) }
    override func selectAll(_ sender: Any?) { edit(STITCH_EDIT_COMMAND_SELECT_ALL) }
    @objc func undo(_ sender: Any?) { edit(STITCH_EDIT_COMMAND_UNDO) }
    @objc func redo(_ sender: Any?) { edit(STITCH_EDIT_COMMAND_REDO) }
    @objc func delete(_ sender: Any?) { edit(STITCH_EDIT_COMMAND_DELETE) }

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

/// Typed, committed and marked text goes to the page after its key; ranges are UTF-16 units of the focused field's text.
extension StitchTabView: @MainActor NSTextInputClient {
    func insertText(_ string: Any, replacementRange: NSRange) {
        let text = (string as? NSAttributedString)?.string ?? string as? String ?? ""
        sendPendingKey()
        select(replacementRange)
        let composing = !markedText.isEmpty
        markedText = ""
        if !text.isEmpty {
            unsafe send(makeInput(STITCH_INPUT_KIND_TEXT, nil), text: text)
        } else if composing {
            unsafe send(makeInput(STITCH_INPUT_KIND_MARK_TEXT, nil))
        }
    }

    private static let renamedCommands = [
        "pageDown": "MovePageDown", "pageUp": "MovePageUp", "pageDownAndModifySelection": "MovePageDownAndModifySelection",
        "pageUpAndModifySelection": "MovePageUpAndModifySelection"
    ]

    override func doCommand(by selector: Selector) {
        let name = NSStringFromSelector(selector).dropLast()
        guard pendingKey != nil, name != "noop", !name.hasPrefix("insert") else { return }
        if !keyCommands.isEmpty { keyCommands += "," }
        if name.hasPrefix("page"), let renamed = Self.renamedCommands[String(name)] { keyCommands += renamed } else { keyCommands += name }
    }

    func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
        markedText = (string as? NSAttributedString)?.string ?? string as? String ?? ""
        sendPendingKey()
        select(replacementRange)
        var input = unsafe makeInput(STITCH_INPUT_KIND_MARK_TEXT, nil)
        unsafe (input.start, input.end) = (UInt32(clamping: selectedRange.location), UInt32(clamping: NSMaxRange(selectedRange)))
        unsafe send(input, text: markedText)
    }

    /// The input method's replacement range, selected for the text that follows.
    private func select(_ range: NSRange) {
        guard range.location != NSNotFound else { return }
        var input = unsafe makeInput(STITCH_INPUT_KIND_SELECT_TEXT, nil)
        unsafe (input.start, input.end) = (UInt32(clamping: range.location), UInt32(clamping: NSMaxRange(range)))
        unsafe send(input)
    }

    func unmarkText() {
        guard !markedText.isEmpty else { return }
        insertText(markedText, replacementRange: NSRange(location: NSNotFound, length: 0))
        inputContext?.discardMarkedText()
    }

    private var textInput: StitchTextInput? {
        var state: StitchTextInput?
        run { try unsafe state = page?.textInput() }
        return unsafe state?.editable ?? 0 != 0 ? state : nil
    }

    func hasMarkedText() -> Bool { !markedText.isEmpty }

    func markedRange() -> NSRange {
        guard let state = unsafe textInput, unsafe state.marked != 0 else { return NSRange(location: NSNotFound, length: 0) }
        return unsafe NSRange(location: Int(state.marked_start), length: Int(state.marked_end) - Int(state.marked_start))
    }

    func selectedRange() -> NSRange {
        guard let state = unsafe textInput else { return NSRange(location: NSNotFound, length: 0) }
        return unsafe NSRange(location: Int(state.selected_start), length: Int(state.selected_end) - Int(state.selected_start))
    }

    func attributedSubstring(forProposedRange range: NSRange, actualRange: NSRangePointer?) -> NSAttributedString? {
        guard let state = unsafe textInput else { return nil }
        let text = unsafe StitchHostedPage.string(state.text) as NSString
        let actual = NSIntersectionRange(range, NSRange(location: 0, length: text.length))
        guard actual.length > 0 else { return nil }
        unsafe actualRange?.pointee = actual
        return NSAttributedString(string: text.substring(with: actual))
    }

    func validAttributesForMarkedText() -> [NSAttributedString.Key] { [] }

    func characterIndex(for point: NSPoint) -> Int {
        guard let window = unsafe window else { return NSNotFound }
        let local = convert(window.convertPoint(fromScreen: point), from: nil)
        let zoom = zoom ?? 1
        var index: Int?
        run { index = try page?.textIndex(x: Float(local.x / zoom), y: Float(local.y / zoom)) }
        return index ?? NSNotFound
    }

    /// The page's box for the range in CSS pixels at the page's zoom; the last one known when it gives none.
    func firstRect(forCharacterRange range: NSRange, actualRange: NSRangePointer?) -> NSRect {
        guard let window = unsafe window else { return .zero }
        var found: (rect: CGRect, end: Int)?
        run { found = try page?.textRect(start: range.location, end: NSMaxRange(range)) }
        if let found {
            let zoom = zoom ?? 1
            markedRect = NSRect(x: found.rect.minX * zoom, y: found.rect.minY * zoom, width: found.rect.width * zoom, height: found.rect.height * zoom)
            unsafe actualRange?.pointee = NSRange(location: range.location, length: max(found.end - range.location, 0))
        }
        return window.convertToScreen(convert(markedRect, to: nil))
    }
}
