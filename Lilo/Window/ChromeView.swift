import AppKit
import IOSurface
import OSLog
import QuartzCore
import StitchC

/// The browser chrome: Lilo's Svelte bundle running in a Stitch page in this process, drawn into IOSurfaces the layer
/// shows as they are (no copy), its scroll areas' tiles in layers of their own over it (`ChromeHostLayers`). It owns the points the page takes, by the page's own hit test: everywhere else
/// `hitTest` answers nil, so AppKit hands the event to the content underneath. The page is driven by what its wake asks for
/// only: a display link while it wants frames, one timer for its next task, nothing at idle.
@MainActor
final class ChromeView: NSView {
    /// A message the chrome posted to the `lilo` channel, as JSON.
    var onMessage: ((Data) -> Void)?
    /// Called once after a Stitch call failed, a panic included, and the page stopped: the window loads a new one.
    var onFailure: (() -> Void)?
    /// Opens a link the chrome page follows itself (one its script does not route over the bridge) in a tab.
    var openURL: ((URL, _ inBackground: Bool) -> Void)?
    /// The most recent left-mouse-down: a window drag starts from it.
    private(set) var lastMouseDownEvent: NSEvent?

    private(set) var page: StitchScriptPage? {
        didSet {
            guard oldValue !== page, let accessibility else { return }
            // An assistive app reading the old page's tree reads the new one's.
            if let root = accessibility.root { unsafe NSAccessibility.post(element: root, notification: .uiElementDestroyed) }
            self.accessibility = page.map { ChromeAccessibility(view: self, page: $0) }
            accessibilityFrames = -1
        }
    }
    /// The page's accessibility tree, kept from an assistive app's first question to the view until a minute without
    /// one while VoiceOver and Switch Control are off.
    private(set) var accessibility: ChromeAccessibility?
    private var accessibilityAsked: UInt64 = 0
    /// `frames` at the tree's last update: the next one follows the next frame drawn.
    private var accessibilityFrames = -1
    /// Reached by the engine's waker from V8's threads; holds the view weakly, and outlives the page.
    private let wakeTarget: WakeTarget
    private(set) var surfaces: [IOSurface] = []
    /// `defaults write <bundle id> ChromeHostLayers -bool YES`, read at launch: the page hands its scroll areas to the window
    /// server as layers instead of drawing them into its frame. Off: on the Space swipe they cost more than they save.
    var usesHostLayers = UserDefaults.standard.bool(forKey: "ChromeHostLayers") {
        didSet { if usesHostLayers != oldValue { applyHostLayers() } }
    }
    /// The page's retained layers over the frame, while `usesHostLayers`.
    private(set) var hostLayers: ChromeHostLayers?
    /// The tabs the page shows in its `stitch-surface` elements, by their handle, and the layers stacking them.
    private var embedded: [StitchPage: StitchHostedPage] = [:]
    private(set) var embedLayers: ChromeEmbeds?
    /// The frame each surface last presented, 0 for none, from which its age follows.
    private var presented: [Int] = []
    private(set) var frames = 0
    private var front = 0
    /// Made once and paused between frames: making a link each time frames resume delays its first callback.
    private(set) lazy var frameLink = FrameLink(source: self, onTick: { [weak self] link in self?.tick(link) ?? false }, refresh: { [weak self] in
        self?.updateVisibility()
        self?.schedule()
    })
    var isLinkRunning: Bool { frameLink.isRunning }
    /// Consecutive draws that found every surface held by the window server.
    private var busyDraws = 0
    private(set) var timer: DispatchSourceTimer?
    /// The page's time the pending timer fires at.
    private(set) var timerDeadline: UInt64 = 0
    private(set) var isShown = false
    private(set) var failed = false
    private var pointerInside = false
    /// The page's cursor at its last draw.
    private(set) var cursor = NSCursor.arrow
    /// The modifiers of the last input sent: a navigation the page asks for in response carries none of its own.
    private var lastModifiers: UInt32 = 0
    /// The page's keyboard focus at the last take: its editable field's box places an input method's window.
    private var focus = StitchFocus()
    /// Set while the view gives up first responder: the blur it sends is the host's, not the page handing focus on.
    private var resigning = false
    /// An input method's text not yet committed.
    private var markedText = ""
    /// The pasteboard of the Edit menu's commands and of the page's clipboard requests.
    var pasteboard = NSPasteboard.general
    /// The text of the user's paste while it is sent: a script's clipboard read then gets it, any other is refused.
    private var pastedText: String?
    /// A press that began in the chrome is held: Escape belongs to its drag, wherever key focus is.
    private(set) var holdsPress = false
    /// The left button went down with Control, AppKit's secondary click: the page gets the right button until it is up.
    private var controlClick = false
    /// Whether a drag over the content goes to the chrome instead (a web link aimed at a split pane's edge).
    var routesDragToChrome: ((any NSDraggingInfo) -> Bool)?
    /// Called as a drag enters the chrome, before the page sees it, and with nil as it leaves: the `linkDrag` message.
    var chromeDragChanged: (((any NSDraggingInfo)?) -> Void)?
    /// Where the current drag is: over the page, over the content view under it, or neither.
    private var overPage = false
    private weak var contentDrag: NSView?
    /// The operation the page took at the drag's last step, for prepareForDragOperation.
    private var pageOperation: UInt32 = 0
    /// The operations a drag the page started allows, while its session runs.
    private var pageDragOperations: UInt32?
    /// While a key down's bindings are interpreted: its editor commands, and its text calls, which follow the key down.
    private var keyCommands: [String]?
    private var keyTextCalls: [() -> Void] = []
    private static let surfaceCount = 3
    /// The page's size in device pixels: the part of the surfaces it draws, from their top left.
    private var pageSize = (width: 0, height: 0)
    /// The size of the frame the layer shows.
    private var shownSize = (width: 0, height: 0)
    /// The view changed size since its last frame.
    private(set) var resizeFramePending = false
    /// Between viewWillStartLiveResize and viewDidEndLiveResize.
    private(set) var liveResizing = false
    /// How many resizes showed the last frame with its edges extended instead of a frame of their size.
    private(set) var extendedFrames = 0
    /// Leaves the frame of a new size to the display link, as a page too slow for the resize callback would.
    var defersResizeFrames = false
    private static let backReleaseDelay = DispatchTimeInterval.seconds(5)
    /// The pending swap of the idle back surfaces, cancelled by the next frame.
    private var releaseBack: DispatchWorkItem?
    private static let logger = Logger(liloCategory: "chrome")
    /// `defaults write <bundle id> ChromeTextInputTrace -bool YES` logs each step of the keyboard's text, without the text.
    private static let tracesTextInput = UserDefaults.standard.bool(forKey: "ChromeTextInputTrace")
    let frameTrace = ChromeFrameTrace.isEnabled ? ChromeFrameTrace() : nil
    private var loggedTextDrop = false

    /// Runs before the bundle: delivers the host's events to the bridge, or queues them for it until it loads, as
    /// the bundle reads `__liloBootstrapEvents` at boot.
    static let hostScript = """
    (() => {
      const queue = (messages) => { (window.__liloBootstrapEvents ||= []).push(...messages); };
      window.__liloHost = {
        receive(message) { if (window.__lilo?.receive) window.__lilo.receive(message); else queue([message]); },
        receiveBatch(messages) { if (window.__lilo?.receiveBatch) window.__lilo.receiveBatch(messages); else queue(messages); },
      };
    })();
    """

    final class WakeTarget: @unchecked Sendable {
        weak var view: ChromeView?
    }

    override init(frame: NSRect) {
        wakeTarget = WakeTarget()
        super.init(frame: frame)
        wakeTarget.view = self
        NotificationCenter.default.addObserver(self, selector: #selector(powerStateChanged), name: .NSProcessInfoPowerStateDidChange, object: nil)
        NSWorkspace.shared.notificationCenter.addObserver(
            self, selector: #selector(accessibilityDisplayChanged), name: NSWorkspace.accessibilityDisplayOptionsDidChangeNotification, object: nil
        )
        NotificationCenter.default.addObserver(self, selector: #selector(scrollerStyleChanged), name: NSScroller.preferredScrollerStyleDidChangeNotification, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(systemColorsChanged), name: NSColor.systemColorsDidChangeNotification, object: nil)
        wantsLayer = true
        layerContentsRedrawPolicy = .never
        layer?.contentsGravity = .topLeft
        layer?.isOpaque = false
        // Its screen and wake observers read the visibility again before any frame is asked for.
        _ = frameLink
    }

    /// Loads the chrome bundle from `lilo-chrome://ui/`, which this view serves, in a viewport of the view's size,
    /// `bootstrap` running before it.
    func load(bootstrap: String, url: String = ChromeUIResources.indexURL) throws {
        let waker: StitchWakeFn = { user in
            guard let user = unsafe user else { return }
            let target = unsafe Unmanaged<WakeTarget>.fromOpaque(user).takeUnretainedValue()
            DispatchQueue.main.async { MainActor.assumeIsolated { target.view?.schedule() } }
        }
        let page = try unsafe StitchScriptPage(
            url: url, scripts: [("lilo-host.js", Self.hostScript), ("lilo-bootstrap.js", bootstrap)], channels: ["lilo"],
            width: Int(bounds.width), height: Int(bounds.height),
            scale: unsafe window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2,
            waker: waker, wakerUser: unsafe Unmanaged.passUnretained(wakeTarget).toOpaque()
        )
        try page.startClock()
        try page.setLifecycle(STITCH_LIFECYCLE_HIDDEN)
        try page.setLowPower(ProcessInfo.processInfo.isLowPowerModeEnabled)
        try page.setReducedMotion(NSWorkspace.shared.accessibilityDisplayShouldReduceMotion)
        try page.setContrast(more: NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast)
        self.page = page
        applyHostLayers()
        registerForDraggedTypes([.fileURL, .URL, .string, .html, NSPasteboard.PasteboardType("NSFilenamesPboardType")])
        systemColorsChanged()
        isShown = false
        updateVisibility()
        drain()
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    // MARK: Bridge

    /// Runs `__liloHost.<function>` with `json` as its argument: `receive` for one event, `receiveBatch` for several.
    func deliver(_ function: String, json: Data) {
        let start = frameTrace == nil ? 0 : StitchScriptPage.now
        run { try page?.callGlobal("__liloHost.\(function)", json: json) }
        drain()
        frameTrace?.hostMessage(since: start)
    }

    /// Takes what the page's script posted: after every call that ran script.
    private func drain() {
        var messages: [StitchScriptPage.Message] = []
        var navigations: [StitchScriptPage.Navigation] = []
        var errors: [String] = []
        var requests: [(id: UInt64, url: String)] = []
        run {
            messages = try page?.takeMessages() ?? []
            navigations = try page?.takeNavigations() ?? []
            errors = try page?.takeErrors() ?? []
            requests = try page?.takeRequests() ?? []
        }
        for request in requests { answer(request) }
        for error in errors { Self.logger.error("chrome: \(error, privacy: .public)") }
        for navigation in navigations { follow(navigation) }
        if let onMessage { for message in messages where message.channel == 0 { onMessage(message.json) } }
        var clipboard: [(read: UInt64, text: String, activated: Bool)] = []
        run {
            clipboard = try page?.takeClipboard() ?? []
            focus = try page?.takeFocus() ?? focus
        }
        for request in clipboard {
            if request.read != 0 {
                run { try page?.answerClipboard(read: request.read, text: pastedText) }
            } else if request.activated {
                pasteboard.clearContents()
                pasteboard.setString(request.text, forType: .string)
            } else {
                Self.logger.info("refused a chrome clipboard write without a user gesture")
            }
        }
        // The field holding an input method's text lost the focus: the page ended the composition.
        if focus.editable == 0, !markedText.isEmpty {
            markedText = ""
            inputContext?.discardMarkedText()
        }
        // The page gave the focus up, Tab past its last element or Shift+Tab past its first: it moves on to the content.
        if focus.changed != 0, focus.focused == 0, !resigning, let window = unsafe window, window.isKeyWindow, window.firstResponder === self {
            if lastModifiers & UInt32(STITCH_MODIFIER_SHIFT) != 0 { window.selectKeyView(preceding: self) } else { window.selectKeyView(following: self) }
        }
        schedule()
    }

    /// Serves a request of the page from `ChromeUIResources`, and fails one for anything else. A conversation image is
    /// read off the main thread; the page drops the answer to a request it canceled meanwhile.
    private func answer(_ request: (id: UInt64, url: String)) {
        if request.url.hasPrefix(ChromeUIResources.downloadPreviewPrefix) {
            // The window's own store resolves the id: ids repeat from one profile to the next.
            let id = Int64(request.url.dropFirst(ChromeUIResources.downloadPreviewPrefix.count))
            let controller = unsafe window?.windowController as? MainWindowController
            guard let id, let controller, let store = controller.downloadStore,
                  let file = controller.context.downloadManager.fileURL(id: id, in: store) else {
                run { _ = try page?.respond(id: request.id, contentType: "", body: nil) }
                return
            }
            Task { [weak self, weak page] in
                let png = await ChromeUIResources.thumbnailPNG(of: file)
                guard let self, let page, page === self.page else { return }
                run { _ = try page.respond(id: request.id, contentType: png == nil ? "" : "image/png", body: png) }
                schedule()
            }
            return
        }
        guard request.url.hasPrefix(ChromeUIResources.conversationFilePrefix) else {
            let found = ChromeUIResources.resource(at: request.url)
            run { _ = try page?.respond(id: request.id, contentType: found?.contentType ?? "", body: found?.body) }
            return
        }
        let roots = ChromeUIResources.conversationRoots
        Task { [weak self, weak page] in
            let found = await Task.detached(priority: .userInitiated) { ChromeUIResources.conversationImage(at: request.url, roots: roots) }.value
            guard let self, let page, page === self.page else { return }
            run { _ = try page.respond(id: request.id, contentType: found?.contentType ?? "", body: found?.body) }
            schedule()
        }
    }

    // MARK: Frames

    /// Arms exactly what the page's wake asks for: the display link for a frame while shown, one timer for its next
    /// task, or nothing.
    func schedule() {
        guard !failed else { return stopFrames() }
        var wake: StitchWake?
        run {
            wake = try page?.wake()
            // The heap limit stopped a script, whose work stays undone: a new page takes this one's place.
            if wake?.out_of_memory ?? 0 != 0 { throw StitchError(status: STITCH_STATUS_INVALID, message: "the interface's script ran out of memory") }
        }
        guard let wake, !failed else { return stopFrames() }
        if accessibility != nil, wake.ax_changed != 0 || frames != accessibilityFrames { updateAccessibility() }
        cursor = Self.cursor(wake.cursor)
        if wake.title_changed != 0 {
            var title = ""
            run { title = try page?.pointerTitle() ?? "" }
            // AppKit's own tooltip: its delay, its placement at the pointer.
            if toolTip ?? "" != title { toolTip = title.isEmpty ? nil : title }
        }
        // Against the current cursor, not the last one set: AppKit and the views beside reset it on their own.
        if pointerInside, NSCursor.current != cursor { cursor.set() }
        if wake.kind == STITCH_WAKE_NEXT_FRAME, isShown {
            cancelTimer()
            releaseBack?.cancel()
            releaseBack = nil
            startLink()
            // Under low power a frame for infinite animations alone comes every second refresh. Otherwise the screen's
            // full rate: on a ProMotion display the system may hold a link of the default range at 60.
            let fastest = Float(unsafe window?.screen?.maximumFramesPerSecond ?? 60)
            let range = wake.pace == STITCH_PACE_HALF ? CAFrameRateRange(minimum: fastest / 2, maximum: fastest / 2, preferred: fastest / 2)
                : fastest > 60 ? CAFrameRateRange(minimum: 80, maximum: fastest, preferred: fastest) : .default
            if let link = frameLink.link, case let shown = link.preferredFrameRateRange,
               (shown.minimum, shown.maximum, shown.preferred) != (range.minimum, range.maximum, range.preferred) {
                link.preferredFrameRateRange = range
            }
        } else if wake.kind == STITCH_WAKE_AT {
            // A task due before the next refresh leaves a running display link on: the animation's frames go on around it.
            let refresh = UInt64(1_000_000_000 / max(unsafe window?.screen?.maximumFramesPerSecond ?? 60, 1))
            if wake.at_ns > StitchScriptPage.now + refresh { stopLink() }
            armTimer(at: wake.at_ns)
            armBackRelease()
        } else {
            stopFrames()
            armBackRelease()
        }
    }

    private func startLink() {
        if frameLink.start() { frameTrace?.linkStarted() }
    }

    /// Moves the pending timer rather than making another: every input asks again, often for the same deadline.
    private func armTimer(at time: UInt64) {
        if timer != nil, time == timerDeadline { return }
        if timer == nil {
            let timer = DispatchSource.makeTimerSource(queue: .main)
            timer.setEventHandler { [weak self] in
                MainActor.assumeIsolated {
                    guard let self else { return }
                    self.timer = nil
                    self.run { try self.page?.runTasks() }
                    self.drain()
                }
            }
            timer.resume()
            self.timer = timer
        }
        timer?.schedule(deadline: DispatchTime(uptimeNanoseconds: max(time, StitchScriptPage.now)), leeway: .milliseconds(2))
        timerDeadline = time
    }

    private func stopLink() {
        if frameLink.stop() { frameTrace?.linkStopped() }
    }

    private func cancelTimer() {
        timer?.cancel()
        timer = nil
    }

    private func stopFrames() {
        stopLink()
        cancelTimer()
    }

    /// Whether the frame went undrawn while shown.
    private func tick(_ link: CADisplayLink) -> Bool {
        let start = frameTrace == nil ? 0 : StitchScriptPage.now, before = frames
        // The time the frame shows: transitions and animation frames follow the display, not this callback.
        drawFrame(at: UInt64(link.targetTimestamp * 1_000_000_000))
        let drawn = frameTrace == nil ? 0 : StitchScriptPage.now
        drain()
        frameTrace?.tick(link, start: start, drawn: drawn, presented: frames != before, page: page?.handle, copied: hostLayers?.bytesCopied)
        return isShown && frames == before
    }

    /// Draws into the first surface the window server no longer reads, else waits for the next tick. The first, not
    /// the oldest: a surface's memory is committed when first drawn, and two usually suffice, the third only when the
    /// window server still holds the previous frame.
    private func drawFrame(at time: UInt64) {
        guard isShown, !surfaces.isEmpty else { return }
        var free = surfaces.indices.first { ($0 != front || frames == 0) && !surfaces[$0].isInUse }
        busyDraws = free == nil ? busyDraws + 1 : 0
        if free == nil, resizeFramePending || (busyDraws >= 2 && surfaces.count <= Self.surfaceCount), let model = surfaces.first {
            // The window server holds every surface and the resize needs its frame now, or it kept them a second tick:
            // one more, until the idle release.
            run { surfaces.append(try Self.makeSurface(width: model.width, height: model.height)) }
            presented.append(0)
            free = surfaces.count - 1
        }
        guard let back = free else { return }
        let age = presented[back] == 0 ? 0 : UInt32(frames + 1 - presented[back])
        var damage: StitchRect?
        run {
            guard let page else { return }
            try hostLayers?.lend(page: page)
            damage = try page.draw(into: surfaces[back], age: age, time: time)
        }
        guard let damage, let layer else {
            // The tabs the page stacks change without damage of its own, as when another tab takes a slot.
            updateEmbeds()
            return
        }
        frames += 1
        presented[back] = frames
        resizeFramePending = false
        // In the transaction of the bounds change, if any: the window's edge and its content move as one, and the frame
        // with the layers it leaves holes for.
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        if let hostLayers, let page { run { try hostLayers.update(page: page, bounds: layer.bounds, scale: layer.contentsScale) } }
        updateEmbeds()
        // An empty damage of the shown size under host layers: only the layers changed, the surface holds the frame shown.
        guard hostLayers == nil || (damage.width > 0 && damage.height > 0) || shownSize != pageSize else { return }
        front = back
        let surface = surfaces[back]
        layer.contents = surface
        layer.contentsRect = CGRect(
            x: 0, y: 0, width: CGFloat(pageSize.width) / CGFloat(surface.width), height: CGFloat(pageSize.height) / CGFloat(surface.height)
        )
        layer.contentsGravity = .topLeft
        layer.contentsCenter = CGRect(x: 0, y: 0, width: 1, height: 1)
        shownSize = pageSize
    }

    /// Shows `tab` in the page's `stitch-surface` named `name`, in place of any other: whether the page took it.
    func embed(_ name: String, tab: StitchHostedPage) -> Bool {
        guard let page else { return false }
        var embeds = false
        run {
            try page.embed(name, tab: tab)
            embeds = true
        }
        guard embeds else { return false }
        embedded = [tab.handle: tab]
        embedLayers = embedLayers ?? ChromeEmbeds(host: self)
        // Attached in this window at once: the tab draws its frames, the page's next draw places them.
        updateEmbeds()
        schedule()
        return true
    }

    /// Lets `tab` go from under `name`, if it still shows there.
    func unembed(_ name: String, tab: StitchHostedPage) {
        guard embedded[tab.handle] === tab, let page else { return }
        run { try page.unembed(name) }
        embedded = [:]
        embedLayers?.reset()
        schedule()
    }

    /// Gives the keys to the tab shown under `name`, or to the page itself for an empty name.
    func focusEmbedded(_ name: String) {
        guard !embedded.isEmpty, let page else { return }
        run { try page.focusEmbedded(name) }
    }

    /// Places the tabs the page's last draw lists.
    func updateEmbeds() {
        guard let page, let layer, let embedLayers, !embedded.isEmpty else { return }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        run { try embedLayers.update(page: page, tabs: embedded, bounds: layer.bounds, scale: layer.contentsScale) }
    }

    /// Turns the page's host layers on or off, its next frame drawn whole.
    private func applyHostLayers() {
        guard let page, let layer else { return }
        run { try page.setHostLayers(usesHostLayers) }
        hostLayers?.remove()
        hostLayers = usesHostLayers ? ChromeHostLayers(root: layer) : nil
        presented = presented.map { _ in 0 }
        // The engine asks no frame for the switch: the next one, drawn whole, comes now.
        if isShown { drawFrame(at: StitchScriptPage.now) }
    }

    /// The frame of the view's new size, drawn in the resize callback itself: its contents join the transaction of the
    /// bounds change, whenever AppKit commits it.
    private func drawResizeFrame() {
        if !defersResizeFrames { drawFrame(at: StitchScriptPage.now) }
        if resizeFramePending { extendShownFrame() }
        drain()
    }

    /// Without a frame of the new size: the shown one at 1:1 from the top left, cut to the new size, its last column
    /// and row stretched over what it leaves uncovered, until the frame comes.
    private func extendShownFrame() {
        guard let layer, let surface = layer.contents as? IOSurface, shownSize.width > 0, shownSize.height > 0 else { return }
        let kept = (width: min(shownSize.width, pageSize.width), height: min(shownSize.height, pageSize.height))
        extendedFrames += 1
        let width = CGFloat(kept.width), height = CGFloat(kept.height)
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        layer.contentsRect = CGRect(x: 0, y: 0, width: width / CGFloat(surface.width), height: height / CGFloat(surface.height))
        layer.contentsGravity = .resize
        layer.contentsCenter = CGRect(
            x: kept.width < pageSize.width ? (width - 1) / width : 0, y: kept.height < pageSize.height ? (height - 1) / height : 0,
            width: kept.width < pageSize.width ? 1 / width : 1, height: kept.height < pageSize.height ? 1 / height : 1
        )
        CATransaction.commit()
    }

    // MARK: Accessibility

    /// The tree, started at an assistive app's first question.
    private func askedTree() -> ChromeAccessibility? {
        accessibilityAsked = StitchScriptPage.now
        if accessibility == nil, let page, !failed {
            accessibility = ChromeAccessibility(view: self, page: page)
            updateAccessibility()
        }
        return accessibility
    }

    private func updateAccessibility() {
        accessibilityFrames = frames
        let idle = StitchScriptPage.now - accessibilityAsked > 60_000_000_000
        if idle, !NSWorkspace.shared.isVoiceOverEnabled, !NSWorkspace.shared.isSwitchControlEnabled {
            run { try accessibility?.stop() }
            accessibility = nil
            return
        }
        run { try accessibility?.update() }
    }

    /// An assistive app's action on the page, which then draws and reports as after an input.
    func runAccessibilityAction(_ call: () throws -> Void) {
        accessibilityAsked = StitchScriptPage.now
        run(call)
        drain()
    }

    override func accessibilityChildren() -> [Any]? { askedTree()?.root.map { [$0] } ?? [] }

    override func accessibilityHitTest(_ point: NSPoint) -> Any? {
        let hit = isolated(self) { view -> ChromeAccessibilityElement? in
            guard let tree = view.askedTree(), let window = unsafe view.window else { return nil }
            return tree.hitTest(view.convert(window.convertPoint(fromScreen: point), from: nil))
        }
        return hit ?? super.accessibilityHitTest(point)
    }

    override var accessibilityFocusedUIElement: Any? {
        isolated(self) { view -> Any? in
            let tree = view.askedTree()
            return tree?.focused ?? tree?.root ?? view
        }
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
        // The link goes with the window.
        if unsafe window == nil { frameLink.invalidate() }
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
        run { try page?.setColorScheme(dark: effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua) }
        systemColorsChanged()
    }

    /// The system's accent, not Chrome's fixed blue, and its selection colors, as this view's appearance resolves them.
    @objc private func systemColorsChanged() {
        func rgba(_ color: NSColor) -> UInt32 {
            guard let srgb = color.usingColorSpace(.sRGB) else { return 0 }
            return [srgb.redComponent, srgb.greenComponent, srgb.blueComponent, srgb.alphaComponent]
                .reduce(UInt32(0)) { $0 << 8 | UInt32(($1 * 255).rounded()) }
        }
        effectiveAppearance.performAsCurrentDrawingAppearance {
            run {
                try page?.setSystemColors(accent: rgba(.controlAccentColor), highlight: rgba(.selectedTextBackgroundColor),
                                          inactiveHighlight: rgba(.unemphasizedSelectedTextBackgroundColor))
            }
        }
        schedule()
    }

    /// Visible: surfaces, and a whole frame at once. Hidden or occluded: the shown frame stays, the other surfaces go,
    /// the page frees what it rebuilds on demand a minute later and its timers keep running, as the chrome follows the
    /// browser's state.
    private func updateVisibility() {
        let shown = unsafe !failed && !isHiddenOrHasHiddenAncestor && window.map { $0.occlusionState.contains(.visible) } == true
        guard shown != isShown else { return }
        isShown = shown
        if shown {
            run {
                try page?.setLifecycle(unsafe window?.isKeyWindow == true ? STITCH_LIFECYCLE_VISIBLE_FOCUSED : STITCH_LIFECYCLE_VISIBLE)
                while !surfaces.isEmpty, surfaces.count < Self.surfaceCount {
                    surfaces.append(try Self.makeSurface(width: surfaces[0].width, height: surfaces[0].height))
                    presented.append(0)
                }
            }
            viewDidChangeEffectiveAppearance()
            resizePage()
        } else {
            stopLink()
            releaseBack?.cancel()
            releaseBack = nil
            let kept = failed || !surfaces.indices.contains(front) ? [] : [surfaces[front]]
            (surfaces, presented, front) = (kept, kept.map { _ in 0 }, 0)
            if kept.isEmpty { layer?.contents = nil }
            run {
                if let page { try hostLayers?.reset(page: page) }
                try page?.setLifecycle(STITCH_LIFECYCLE_HIDDEN)
            }
        }
        schedule()
    }

    /// The viewport follows the view's size while hidden too: the page lays out and its script measures at that size
    /// before its first frame.
    private func resizePage() {
        guard let page, bounds.width >= 1, bounds.height >= 1 else { return }
        let backing = unsafe window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2
        // The tiles of another scale come whole with the next frame.
        if layer?.contentsScale != backing { run { try hostLayers?.reset(page: page) } }
        layer?.contentsScale = backing
        run {
            try page.resize(width: Int(bounds.width.rounded(.up)), height: Int(bounds.height.rounded(.up)), scale: backing)
            pageSize = try page.deviceSize()
            if isShown, surfaces.first.map({ $0.width < pageSize.width || $0.height < pageSize.height }) ?? true {
                // A live resize draws into surfaces of the whole screen: no surface is made or zero-filled per step.
                let screen = unsafe window?.screen.map { (width: Int($0.frame.width * backing), height: Int($0.frame.height * backing)) }
                let capacity = liveResizing ? (width: max(pageSize.width, screen?.width ?? 0), height: max(pageSize.height, screen?.height ?? 0)) : pageSize
                surfaces = try (0..<Self.surfaceCount).map { _ in try Self.makeSurface(width: capacity.width, height: capacity.height) }
            }
            // Every surface is drawn whole after a resize: with its age kept, a shrink at the same scale draws nothing
            // (no damage) and the view would show no frame of its new size.
            presented = Array(repeating: 0, count: surfaces.count)
        }
        guard isShown else { return schedule() }
        resizeFramePending = true
        drawResizeFrame()
    }

    override func viewWillStartLiveResize() {
        super.viewWillStartLiveResize()
        liveResizing = true
    }

    /// The surfaces of the whole screen go back to the window's size with the idle release.
    override func viewDidEndLiveResize() {
        super.viewDidEndLiveResize()
        liveResizing = false
        schedule()
    }

    /// A surface the page draws into. Its memory is committed when first drawn.
    static func makeSurface(width: Int, height: Int) throws -> IOSurface {
        guard let surface = IOSurface(properties: [.width: width, .height: height, .bytesPerElement: 4, .pixelFormat: 0x4247_5241 /* 'BGRA' */])
        else { throw StitchError(status: STITCH_STATUS_INVALID, message: "no IOSurface of \(width)x\(height)") }
        if let sRGB = CGColorSpace(name: CGColorSpace.sRGB)?.copyPropertyList() { IOSurfaceSetValue(surface, kIOSurfaceColorSpace, sRGB) }
        return surface
    }

    /// Once frames have stopped for a while, swaps the drawn surfaces behind the presented one for undrawn ones and drops
    /// the host layers' spares: an idle chrome holds the memory of one frame and its tiles, the next frame drawn whole.
    private func armBackRelease() {
        guard releaseBack == nil, surfaces.count > Self.surfaceCount || hostLayers?.hasSpares == true || surfaces.indices.contains(where: {
            $0 != front && (presented[$0] != 0 || surfaces[$0].width != pageSize.width || surfaces[$0].height != pageSize.height)
        }) else { return }
        let release = DispatchWorkItem { [weak self] in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.releaseBack = nil
                guard self.isShown, !self.isLinkRunning, !self.liveResizing else { return }
                self.hostLayers?.releaseSpares()
                if self.surfaces.count > Self.surfaceCount {
                    let kept = [self.front] + self.surfaces.indices.filter { $0 != self.front }.prefix(Self.surfaceCount - 1)
                    (self.surfaces, self.presented, self.front) = (kept.map { self.surfaces[$0] }, kept.map { self.presented[$0] }, 0)
                }
                self.run {
                    for index in self.surfaces.indices where index != self.front && (self.presented[index] != 0 || self.surfaces[index].width != self.pageSize.width
                        || self.surfaces[index].height != self.pageSize.height) {
                        self.surfaces[index] = try Self.makeSurface(width: self.pageSize.width, height: self.pageSize.height)
                        self.presented[index] = 0
                    }
                }
            }
        }
        releaseBack = release
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.backReleaseDelay, execute: release)
    }

    // MARK: Input

    override func hitTest(_ point: NSPoint) -> NSView? {
        // `point` is in the superview's coordinates.
        unsafe takesPoint(convert(point, from: superview)) ? self : nil
    }

    /// Whether the page takes `point`, in the view's coordinates, or lets it through to the content under it.
    func takesPoint(_ point: NSPoint) -> Bool {
        var takes = false
        run { takes = try page?.takesPoint(x: Float(point.x), y: Float(point.y)) ?? false }
        return takes
    }

    /// Hover in the key window only, as WebKit tracks it, but always with legacy scroll bars, which WebKit tracks always.
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        let active: NSTrackingArea.Options = NSScroller.preferredScrollerStyle == .legacy ? .activeAlways : .activeInKeyWindow
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .cursorUpdate, active, .inVisibleRect], owner: self))
    }

    @objc private func scrollerStyleChanged() { updateTrackingAreas() }

    override func becomeFirstResponder() -> Bool {
        guard let window = unsafe window, window.isKeyWindow else { return true }
        send(makeInput(STITCH_INPUT_WINDOW_FOCUS, nil))
        // Reached by Tab from the content: the page's next Tab focuses its first element, Shift+Tab its last.
        if window.keyViewSelectionDirection != .directSelection {
            var tab = makeInput(STITCH_INPUT_KEY_DOWN, nil)
            (tab.key, tab.code, tab.isHost) = ("Tab", "Tab", true)
            tab.modifiers = window.keyViewSelectionDirection == .selectingPrevious ? UInt32(STITCH_MODIFIER_SHIFT) : 0
            send(tab)
            tab.kind = STITCH_INPUT_KEY_UP
            send(tab)
        }
        return true
    }

    override func resignFirstResponder() -> Bool {
        unmarkText()
        resigning = true
        send(makeInput(STITCH_INPUT_WINDOW_BLUR, nil))
        resigning = false
        return true
    }

    @objc private func windowKeyChanged() {
        // The page shows its focus, caret and active selection only in the key window.
        if isShown { run { try page?.setLifecycle(unsafe window?.isKeyWindow == true ? STITCH_LIFECYCLE_VISIBLE_FOCUSED : STITCH_LIFECYCLE_VISIBLE) } }
        guard unsafe window?.firstResponder === self else { return schedule() }
        send(makeInput(unsafe window?.isKeyWindow == true ? STITCH_INPUT_WINDOW_FOCUS : STITCH_INPUT_WINDOW_BLUR, nil))
    }

    /// Where the page takes the pointer, its cursor, whatever the content under it asked for.
    override func cursorUpdate(with event: NSEvent) {
        if takesPoint(convert(event.locationInWindow, from: nil)) { cursor.set() } else { handCursorOn(event) }
    }

    override func mouseMoved(with event: NSEvent) {
        // Over content the chrome's :hover goes, as the pointer left it.
        if takesPoint(convert(event.locationInWindow, from: nil)) {
            if !pointerInside {
                pointerInside = true
                cursor.set()
            }
            send(makeInput(STITCH_INPUT_POINTER_MOVE, event))
        } else {
            leave(event)
        }
    }

    override func mouseExited(with event: NSEvent) { leave(event) }

    private func leave(_ event: NSEvent) {
        guard pointerInside else { return }
        pointerInside = false
        send(makeInput(STITCH_INPUT_POINTER_LEAVE, event))
        handCursorOn(event)
    }

    /// The cursor of the view under the page where the page lets the pointer through: the arrow, unless that view sets
    /// its own. AppKit sends the cursor update to this view, as its tracking area covers the window.
    private func handCursorOn(_ event: NSEvent) {
        NSCursor.arrow.set()
        guard let root = unsafe window?.contentView, let superview = unsafe root.superview else { return }
        root.hitTest(superview.convert(event.locationInWindow, from: nil))?.cursorUpdate(with: event)
    }

    override func mouseDown(with event: NSEvent) {
        lastMouseDownEvent = event
        press(STITCH_INPUT_POINTER_DOWN, event)
    }

    override func mouseDragged(with event: NSEvent) {
        send(makeInput(STITCH_INPUT_POINTER_MOVE, event))
        var waiting = false
        run { waiting = try page?.wake().drag != 0 }
        if waiting { beginPageDrag(event) }
    }

    /// Begins the session of the drag the page started, its image taken from the frame shown.
    private func beginPageDrag(_ event: NSEvent) {
        var taken: StitchScriptPage.DragRequest?
        run { taken = try page?.takeDrag() }
        guard let request = taken else { return }
        let item = NSPasteboardItem()
        for entry in request.items {
            switch entry.type {
            case "text/uri-list":
                // The first URL of the list; its lines starting with # are comments.
                if let url = entry.data.split(whereSeparator: \.isNewline).first(where: { !$0.hasPrefix("#") }) {
                    item.setString(String(url), forType: .URL)
                }
            case "text/plain": item.setString(entry.data, forType: .string)
            case "text/html": item.setString(entry.data, forType: .html)
            default: break
            }
        }
        let dragging = NSDraggingItem(pasteboardWriter: item)
        let at = convert(event.locationInWindow, from: nil)
        let frame = request.image.isEmpty ? CGRect(x: at.x - 8, y: at.y - 8, width: 16, height: 16) : request.image
        dragging.setDraggingFrame(frame, contents: dragImage(request.image))
        pageDragOperations = request.operations
        holdsPress = false
        let session = beginDraggingSession(with: [dragging], event: lastMouseDownEvent ?? event, source: self)
        session.animatesToStartingPositionsOnCancelOrFail = true
    }

    /// The page's image for the drag: its rect of the frame shown, as the engine renders no separate one. Under host
    /// layers the frame lacks them: a capture composes them in.
    private func dragImage(_ rect: CGRect) -> NSImage? {
        guard !rect.isEmpty, let shown = layer?.contents as? IOSurface, let scale = unsafe window?.backingScaleFactor else { return nil }
        var surface = shown
        if hostLayers?.isEmpty == false, let page {
            run {
                surface = try Self.makeSurface(width: pageSize.width, height: pageSize.height)
                try page.capture(into: surface, scale: scale)
            }
        }
        let pixels = CGRect(x: rect.minX * scale, y: rect.minY * scale, width: rect.width * scale, height: rect.height * scale)
        // Core Image counts rows from the bottom; the surface's go down.
        let image = CIImage(ioSurface: surface)
            .cropped(to: CGRect(x: pixels.minX, y: CGFloat(surface.height) - pixels.maxY, width: pixels.width, height: pixels.height))
        guard let cgImage = CIContext().createCGImage(image, from: image.extent) else { return nil }
        return NSImage(cgImage: cgImage, size: rect.size)
    }

    override func mouseUp(with event: NSEvent) { press(STITCH_INPUT_POINTER_UP, event) }
    override func rightMouseDown(with event: NSEvent) { press(STITCH_INPUT_POINTER_DOWN, event) }
    override func rightMouseDragged(with event: NSEvent) { send(makeInput(STITCH_INPUT_POINTER_MOVE, event)) }
    override func rightMouseUp(with event: NSEvent) { press(STITCH_INPUT_POINTER_UP, event) }
    override func otherMouseDown(with event: NSEvent) { press(STITCH_INPUT_POINTER_DOWN, event) }
    override func otherMouseDragged(with event: NSEvent) { send(makeInput(STITCH_INPUT_POINTER_MOVE, event)) }
    override func otherMouseUp(with event: NSEvent) { press(STITCH_INPUT_POINTER_UP, event) }

    private func press(_ kind: StitchInputKind, _ event: NSEvent) {
        holdsPress = NSEvent.pressedMouseButtons != 0 && kind == STITCH_INPUT_POINTER_DOWN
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
        let scale = Float(unsafe window?.backingScaleFactor ?? 2) * (event.hasPreciseScrollingDeltas ? 1 : 40)
        (input.dx, input.dy) = (-Float(event.scrollingDeltaX) * scale, -Float(event.scrollingDeltaY) * scale)
        input.wheelPhase = Self.wheelPhase(event)
        frameTrace?.wheel(input.wheelPhase, dx: input.dx, dy: input.dy)
        // A gesture an embedded tab's page leaves swipes between its pages, as the system setting allows WebKit's.
        send(input, swipingIn: NSEvent.isSwipeTrackingFromScrollEventsEnabled ? self : nil)
    }

    /// A trackpad pinch: the tab under the pointer zooms about it, unless its page takes the gesture.
    override func magnify(with event: NSEvent) { send(Self.magnifyInput(makeInput(STITCH_INPUT_MAGNIFY, event), event)) }
    override func smartMagnify(with event: NSEvent) { send(makeInput(STITCH_INPUT_SMART_MAGNIFY, event)) }

    /// `input` carrying the pinch's change of scale and its place in the gesture.
    static func magnifyInput(_ input: StitchScriptPage.Input, _ event: NSEvent) -> StitchScriptPage.Input {
        var input = input
        input.dy = Float(event.magnification)
        input.wheelPhase = switch event.phase {
        case .began: STITCH_WHEEL_PHASE_BEGAN
        case .changed: STITCH_WHEEL_PHASE_CHANGED
        case .ended, .cancelled: STITCH_WHEEL_PHASE_ENDED
        default: STITCH_WHEEL_PHASE_UNKNOWN
        }
        return input
    }

    /// Where the wheel is in the trackpad gesture: the fingers' phase, then the momentum after them; a mouse wheel has neither.
    static func wheelPhase(_ event: NSEvent) -> StitchWheelPhase {
        switch event.momentumPhase {
        case .began: return STITCH_WHEEL_PHASE_MOMENTUM_BEGAN
        case .changed: return STITCH_WHEEL_PHASE_MOMENTUM_CHANGED
        case .ended, .cancelled: return STITCH_WHEEL_PHASE_MOMENTUM_ENDED
        default: break
        }
        switch event.phase {
        // mayBegin: fingers rest on the trackpad, which stops a running snap as it stops momentum.
        case .began, .mayBegin: return STITCH_WHEEL_PHASE_BEGAN
        case .changed: return STITCH_WHEEL_PHASE_CHANGED
        case .ended, .cancelled: return STITCH_WHEEL_PHASE_ENDED
        // No gesture: a notched mouse wheel's notch, or a precise device without phases.
        default: return event.hasPreciseScrollingDeltas ? STITCH_WHEEL_PHASE_UNKNOWN : STITCH_WHEEL_PHASE_NOTCH
        }
    }

    /// The system's key bindings run first: the key down carries the editor commands they give, and the text they type
    /// or mark goes to the page after it, in order.
    override func keyDown(with event: NSEvent) {
        keyCommands = []
        interpretKeyEvents([event])
        let commands = keyCommands ?? []
        let textCalls = keyTextCalls
        (keyCommands, keyTextCalls) = (nil, [])
        traceTextInput("keyDown \(event.keyCode) commands \(commands) text calls \(textCalls.count)")
        key(event, down: true, commands: commands.joined(separator: ","))
        for call in textCalls { call() }
    }
    override func keyUp(with event: NSEvent) { key(event, down: false) }

    private func key(_ event: NSEvent, down: Bool, commands: String = "") {
        var input = makeInput(down ? STITCH_INPUT_KEY_DOWN : STITCH_INPUT_KEY_UP, event)
        input.commands = commands
        input.isRepeat = event.isARepeat
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        // The DOM's `key` is the character typed, or the unmodified one under Command or Control, or the key's name.
        let typed = flags.contains(.command) || flags.contains(.control) ? event.charactersIgnoringModifiers : event.characters
        input.key = Self.keyNames[event.keyCode] ?? typed ?? ""
        input.code = Self.codes[event.keyCode] ?? ""
        send(input)
    }

    private func makeInput(_ kind: StitchInputKind, _ event: NSEvent?) -> StitchScriptPage.Input {
        var input = StitchScriptPage.Input(kind: kind, timestamp: event.map { UInt64($0.timestamp * 1_000_000_000) } ?? StitchScriptPage.now)
        guard let event else { return input }
        if event.type != .keyDown, event.type != .keyUp {
            let point = convert(event.locationInWindow, from: nil)
            (input.x, input.y) = (Float(point.x), Float(point.y))
            // The buttons held at the event, not at its handling: a queued drag still holds its button, a queued up does not.
            var buttons = NSEvent.pressedMouseButtons
            switch event.type {
            case .leftMouseDown, .leftMouseDragged, .rightMouseDown, .rightMouseDragged, .otherMouseDown, .otherMouseDragged:
                buttons |= 1 << event.buttonNumber
            case .leftMouseUp, .rightMouseUp, .otherMouseUp: buttons &= ~(1 << event.buttonNumber)
            default: break
            }
            // AppKit's bits are the DOM's but for a Control-click, whose left button is the page's right one.
            if controlClick, buttons & 1 != 0 { buttons = buttons & ~1 | 2 }
            input.buttons = UInt32(buttons & 0x1F)
        }
        input.modifiers = Self.modifierBits(event.modifierFlags)
        return input
    }

    static func modifierBits(_ flags: NSEvent.ModifierFlags) -> UInt32 {
        (flags.contains(.shift) ? UInt32(STITCH_MODIFIER_SHIFT) : 0)
            | (flags.contains(.control) ? UInt32(STITCH_MODIFIER_CONTROL) : 0)
            | (flags.contains(.option) ? UInt32(STITCH_MODIFIER_ALT) : 0)
            | (flags.contains(.command) ? UInt32(STITCH_MODIFIER_META) : 0)
    }

    private func send(_ input: StitchScriptPage.Input, swipingIn view: NSView? = nil) {
        lastModifiers = input.modifiers
        let start = frameTrace == nil ? 0 : StitchScriptPage.now
        run { try page?.input(input, swipingIn: view) }
        drain()
        frameTrace?.input(since: start)
    }

    // MARK: Drag and drop

    /// The view covers the window, so AppKit hands it every drag: the page's part goes to the page, the rest to the
    /// content view under the point, as its hitTest lets the point through there.
    override func wantsPeriodicDraggingUpdates() -> Bool { false }

    override func draggingEntered(_ sender: any NSDraggingInfo) -> NSDragOperation { routeDrag(sender, ending: false) }
    override func draggingUpdated(_ sender: any NSDraggingInfo) -> NSDragOperation { routeDrag(sender, ending: false) }

    override func draggingExited(_ sender: (any NSDraggingInfo)?) {
        if overPage { leavePage(sender) }
        contentDrag?.draggingExited(sender)
        contentDrag = nil
    }

    override func prepareForDragOperation(_ sender: any NSDraggingInfo) -> Bool {
        _ = routeDrag(sender, ending: true)
        return overPage ? pageOperation != 0 : contentDrag?.prepareForDragOperation(sender) ?? false
    }

    override func performDragOperation(_ sender: any NSDraggingInfo) -> Bool {
        guard overPage else { return contentDrag?.performDragOperation(sender) ?? false }
        let (items, files) = Self.dragData(sender.draggingPasteboard, values: true)
        let done = pageDragStep(STITCH_DRAG_DROP, sender, items: items, files: files)
        overPage = false
        chromeDragChanged?(nil)
        return done != 0
    }

    override func concludeDragOperation(_ sender: (any NSDraggingInfo)?) {
        contentDrag?.concludeDragOperation(sender)
        contentDrag = nil
    }

    /// Sends this step to the page or to the content view under the pointer, leaving the other as the drag crosses.
    /// `ending` (prepare) only switches sides, without a step: AppKit's prepare is no move.
    private func routeDrag(_ sender: any NSDraggingInfo, ending: Bool) -> NSDragOperation {
        let point = convert(sender.draggingLocation, from: nil)
        if takesPoint(point) || routesDragToChrome?(sender) == true {
            if let content = contentDrag {
                content.draggingExited(sender)
                contentDrag = nil
            }
            if !overPage {
                overPage = true
                chromeDragChanged?(sender)
                let (items, files) = Self.dragData(sender.draggingPasteboard, values: false)
                return Self.dragOperation(pageDragStep(STITCH_DRAG_ENTER, sender, items: items, files: files))
            }
            return ending ? Self.dragOperation(pageOperation) : Self.dragOperation(pageDragStep(STITCH_DRAG_OVER, sender))
        }
        if overPage { leavePage(sender) }
        let under = unsafe window?.contentView.flatMap { root in
            unsafe root.superview.flatMap { root.hitTest($0.convert(sender.draggingLocation, from: nil)) }
        }
        let types = Set(sender.draggingPasteboard.types ?? [])
        var destination = under
        while let view = destination, types.isDisjoint(with: view.registeredDraggedTypes) { destination = unsafe view.superview }
        if contentDrag !== destination {
            contentDrag?.draggingExited(sender)
            contentDrag = destination
            return ending ? [] : destination?.draggingEntered(sender) ?? []
        }
        return ending ? [] : destination?.draggingUpdated(sender) ?? []
    }

    private func leavePage(_ sender: (any NSDraggingInfo)?) {
        _ = pageDragStep(STITCH_DRAG_LEAVE, sender)
        overPage = false
        chromeDragChanged?(nil)
    }

    private func pageDragStep(_ kind: StitchDragKind, _ sender: (any NSDraggingInfo)?,
                              items: [StitchScriptPage.DragItem] = [], files: [String] = []) -> UInt32 {
        let point = sender.map { convert($0.draggingLocation, from: nil) } ?? .zero
        let mask = sender.map { Self.stitchOperations($0.draggingSourceOperationMask) } ?? 0
        var operation: UInt32 = 0
        run {
            operation = try page?.drag(kind, x: Float(point.x), y: Float(point.y), modifiers: Self.modifierBits(NSEvent.modifierFlags),
                                       operations: mask, items: items, files: files) ?? 0
        }
        pageOperation = operation
        drain()
        return operation
    }

    /// The pasteboard as drag data: the types only at the enter (script reads no data before the drop), the values at
    /// the drop; file paths at both, for `types` to hold "Files".
    private static func dragData(_ pasteboard: NSPasteboard, values: Bool) -> ([StitchScriptPage.DragItem], [String]) {
        let urls = (pasteboard.readObjects(forClasses: [NSURL.self]) as? [NSURL] ?? []).map { $0.filePathURL ?? $0 as URL }
        let links = urls.filter { !$0.isFileURL }.map(\.absoluteString)
        let types = pasteboard.types ?? []
        var items: [StitchScriptPage.DragItem] = []
        if !links.isEmpty { items.append(.init(type: "text/uri-list", data: values ? links.joined(separator: "\r\n") : "")) }
        if types.contains(.string) { items.append(.init(type: "text/plain", data: values ? pasteboard.string(forType: .string) ?? "" : "")) }
        if types.contains(.html) { items.append(.init(type: "text/html", data: values ? pasteboard.string(forType: .html) ?? "" : "")) }
        return (items, urls.filter(\.isFileURL).map(\.path))
    }

    fileprivate static func stitchOperations(_ mask: NSDragOperation) -> UInt32 {
        (mask.contains(.copy) ? UInt32(STITCH_DRAG_COPY) : 0) | (mask.contains(.link) ? UInt32(STITCH_DRAG_LINK) : 0)
            | (mask.contains(.move) || mask.contains(.generic) ? UInt32(STITCH_DRAG_MOVE) : 0)
    }

    private static func dragOperation(_ operation: UInt32) -> NSDragOperation {
        switch operation {
        case UInt32(STITCH_DRAG_COPY): .copy
        case UInt32(STITCH_DRAG_LINK): .link
        case UInt32(STITCH_DRAG_MOVE): .move
        default: []
        }
    }

    // MARK: Edit menu

    /// The page copies its selection: its write request comes back to `drain`.
    @objc func copy(_ sender: Any?) { send(makeInput(STITCH_INPUT_COPY, nil)) }
    @objc func cut(_ sender: Any?) { send(makeInput(STITCH_INPUT_CUT, nil)) }

    /// The only place the pasteboard is read: the user's paste.
    @objc func paste(_ sender: Any?) {
        var input = makeInput(STITCH_INPUT_PASTE, nil)
        input.key = pasteboard.string(forType: .string) ?? ""
        pastedText = input.key
        send(input)
        pastedText = nil
    }

    @objc func pasteAsPlainText(_ sender: Any?) { paste(sender) }

    override func selectAll(_ sender: Any?) { send(makeInput(STITCH_INPUT_SELECT_ALL, nil)) }
    /// The focused field's own steps: the page keeps them, a typed run being one.
    @objc func undo(_ sender: Any?) { send(makeInput(STITCH_INPUT_UNDO, nil)) }
    @objc func redo(_ sender: Any?) { send(makeInput(STITCH_INPUT_REDO, nil)) }
    @objc func delete(_ sender: Any?) { send(makeInput(STITCH_INPUT_DELETE, nil)) }

    /// A link the user followed opens in a tab, in the background with Command as the chrome's own links do. The page
    /// itself never leaves Lilo's UI.
    private func follow(_ navigation: StitchScriptPage.Navigation) {
        guard navigation.isUser, navigation.kind == STITCH_NAVIGATION_LINK || navigation.kind == STITCH_NAVIGATION_OPEN,
              let url = URL(string: navigation.url), ["http", "https"].contains(url.scheme?.lowercased()) else {
            return Self.logger.error("refused a chrome page navigation away from Lilo's UI")
        }
        openURL?(url, lastModifiers & UInt32(STITCH_MODIFIER_META) != 0 && lastModifiers & UInt32(STITCH_MODIFIER_SHIFT) == 0)
    }

    private static func cursor(_ cursor: StitchCursor) -> NSCursor {
        switch cursor {
        case STITCH_CURSOR_POINTER: .pointingHand
        case STITCH_CURSOR_TEXT: .iBeam
        case STITCH_CURSOR_VERTICAL_TEXT: .iBeamCursorForVerticalLayout
        case STITCH_CURSOR_CROSSHAIR, STITCH_CURSOR_CELL: .crosshair
        case STITCH_CURSOR_CONTEXT_MENU: .contextualMenu
        case STITCH_CURSOR_ALIAS: .dragLink
        case STITCH_CURSOR_COPY: .dragCopy
        case STITCH_CURSOR_NO_DROP, STITCH_CURSOR_NOT_ALLOWED: .operationNotAllowed
        case STITCH_CURSOR_GRAB: .openHand
        case STITCH_CURSOR_GRABBING: .closedHand
        case STITCH_CURSOR_E_RESIZE, STITCH_CURSOR_W_RESIZE, STITCH_CURSOR_EW_RESIZE, STITCH_CURSOR_COL_RESIZE: .columnResize
        case STITCH_CURSOR_N_RESIZE, STITCH_CURSOR_S_RESIZE, STITCH_CURSOR_NS_RESIZE, STITCH_CURSOR_ROW_RESIZE: .rowResize
        case STITCH_CURSOR_NE_RESIZE, STITCH_CURSOR_SW_RESIZE, STITCH_CURSOR_NESW_RESIZE: .frameResize(position: .topRight, directions: .all)
        case STITCH_CURSOR_NW_RESIZE, STITCH_CURSOR_SE_RESIZE, STITCH_CURSOR_NWSE_RESIZE: .frameResize(position: .topLeft, directions: .all)
        case STITCH_CURSOR_ZOOM_IN: .zoomIn
        case STITCH_CURSOR_ZOOM_OUT: .zoomOut
        // AppKit has no public cursor for none, help, progress, wait, move and all-scroll.
        default: .arrow
        }
    }

    /// Runs a Stitch call; a failure, a panic included, stops the page, its last frame still shown, and asks for a new one.
    private func run(_ call: () throws -> Void) {
        guard !failed else { return }
        do {
            try call()
        } catch {
            Self.logger.fault("chrome page failed: \(String(describing: error), privacy: .public)")
            if (error as? StitchError)?.status == STITCH_STATUS_DEAD { StitchContextRef.shared = nil }
            failed = true
            stopFrames()
            // Not from inside the failed call's caller, which may still hold the page.
            DispatchQueue.main.async { [weak self] in MainActor.assumeIsolated { self?.onFailure?() } }
        }
    }

    /// Replaces a failed page with a new one of the same bundle, drawn whole into the surfaces of the last frame.
    func reload(bootstrap: String) throws {
        page = nil
        failed = false
        (focus, markedText, holdsPress, controlClick, pageDragOperations) = (StitchFocus(), "", false, false, nil)
        presented = presented.map { _ in 0 }
        try load(bootstrap: bootstrap)
    }

    /// Ends the page, its frames and its timers.
    func close() {
        failed = true
        stopFrames()
        frameLink.invalidate()
        updateVisibility()
        page = nil
    }

    @objc nonisolated private func powerStateChanged() {
        let target = wakeTarget
        DispatchQueue.main.async {
            MainActor.assumeIsolated {
                guard let view = target.view else { return }
                view.run { try view.page?.setLowPower(ProcessInfo.processInfo.isLowPowerModeEnabled) }
                view.schedule()
            }
        }
    }

    @objc private func accessibilityDisplayChanged() {
        run {
            try page?.setReducedMotion(NSWorkspace.shared.accessibilityDisplayShouldReduceMotion)
            try page?.setContrast(more: NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast)
        }
        schedule()
    }

    /// The DOM `key` of the keys that type no character.
    static let keyNames: [UInt16: String] = [
        36: "Enter", 76: "Enter", 48: "Tab", 51: "Backspace", 53: "Escape", 117: "Delete", 115: "Home", 119: "End",
        116: "PageUp", 121: "PageDown", 123: "ArrowLeft", 124: "ArrowRight", 125: "ArrowDown", 126: "ArrowUp"
    ]

    /// The DOM `code` of each key of an ANSI keyboard, by macOS virtual key code.
    static let codes: [UInt16: String] = {
        var codes: [UInt16: String] = [
            36: "Enter", 76: "NumpadEnter", 48: "Tab", 49: "Space", 51: "Backspace", 53: "Escape", 117: "Delete", 115: "Home",
            119: "End", 116: "PageUp", 121: "PageDown", 123: "ArrowLeft", 124: "ArrowRight", 125: "ArrowDown", 126: "ArrowUp",
            24: "Equal", 27: "Minus", 30: "BracketRight", 33: "BracketLeft", 39: "Quote", 41: "Semicolon", 42: "Backslash",
            43: "Comma", 44: "Slash", 47: "Period", 50: "Backquote"
        ]
        let letters: [(UInt16, Character)] = [
            (0, "A"), (1, "S"), (2, "D"), (3, "F"), (4, "H"), (5, "G"), (6, "Z"), (7, "X"), (8, "C"), (9, "V"), (11, "B"),
            (12, "Q"), (13, "W"), (14, "E"), (15, "R"), (16, "Y"), (17, "T"), (31, "O"), (32, "U"), (34, "I"), (35, "P"),
            (37, "L"), (38, "J"), (40, "K"), (45, "N"), (46, "M")
        ]
        for (code, letter) in letters { codes[code] = "Key\(letter)" }
        let digits: [(UInt16, Int)] = [(29, 0), (18, 1), (19, 2), (20, 3), (21, 4), (23, 5), (22, 6), (26, 7), (28, 8), (25, 9)]
        for (code, digit) in digits { codes[code] = "Digit\(digit)" }
        return codes
    }()
}

extension ChromeView: NSDraggingSource {
    func draggingSession(_ session: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext) -> NSDragOperation {
        let allowed = pageDragOperations ?? 0
        var mask: NSDragOperation = []
        if allowed & UInt32(STITCH_DRAG_COPY) != 0 { mask.insert(.copy) }
        if allowed & UInt32(STITCH_DRAG_LINK) != 0 { mask.insert(.link) }
        if allowed & UInt32(STITCH_DRAG_MOVE) != 0 { mask.formUnion([.move, .generic]) }
        return mask
    }

    /// The page's `dragend`, owed whatever became of the session; AppKit reports the operation done.
    func draggingSession(_ session: NSDraggingSession, endedAt screenPoint: NSPoint, operation: NSDragOperation) {
        let point = convert(unsafe window?.convertPoint(fromScreen: screenPoint) ?? .zero, from: nil)
        run {
            _ = try page?.drag(STITCH_DRAG_END, x: Float(point.x), y: Float(point.y), modifiers: 0, operations: Self.stitchOperations(operation))
        }
        pageDragOperations = nil
        drain()
    }
}

extension ChromeView: NSMenuItemValidation {
    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        let editing = [#selector(copy(_:)), #selector(cut(_:)), #selector(delete(_:)), #selector(paste(_:)), #selector(pasteAsPlainText(_:)),
                       #selector(undo(_:)), #selector(redo(_:))]
        guard let action = item.action, editing.contains(action) else { return !failed }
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

/// Typed and committed text goes to the page as text, after its key; marked text goes to the focused field until the
/// input method commits it. Ranges are UTF-16 code units of the focused field's value, as the page reports them.
extension ChromeView: @MainActor NSTextInputClient {
    func insertText(_ string: Any, replacementRange: NSRange) {
        // Copied now: the input method may reuse its string once the call returns.
        let text = (string as? NSAttributedString)?.string ?? string as? String ?? ""
        traceTextInput("insertText \(type(of: string)) of \(text.utf16.count) range \(replacementRange) in key down \(keyCommands != nil)")
        guard keyCommands == nil else { return keyTextCalls.append { [weak self] in self?.insertText(text, replacementRange: replacementRange) } }
        if page == nil || failed, !text.isEmpty, !loggedTextDrop {
            loggedTextDrop = true
            Self.logger.error("chrome: typed text dropped, the page is \(self.failed ? "failed" : "not loaded", privacy: .public)")
        }
        let ending = !markedText.isEmpty
        markedText = ""
        if replacementRange.location != NSNotFound, !ending { run { try page?.selectText(replacementRange) } }
        guard !text.isEmpty else {
            if ending { run { try page?.markText("", selected: NSRange(location: 0, length: 0)) } }
            return drain()
        }
        var input = makeInput(STITCH_INPUT_TEXT, nil)
        input.key = text
        send(input)
    }

    /// A key down's editor commands, named as Chrome names them. Enter and Tab (the insert commands) and noop: are the
    /// key's own; outside a key down there is nothing to run.
    override func doCommand(by selector: Selector) {
        let name = String(NSStringFromSelector(selector).dropLast())
        traceTextInput("doCommand \(name) in key down \(keyCommands != nil)")
        guard keyCommands != nil, name != "noop", !name.hasPrefix("insert") else { return }
        let renamed = ["pageDown": "MovePageDown", "pageUp": "MovePageUp", "pageDownAndModifySelection": "MovePageDownAndModifySelection",
                       "pageUpAndModifySelection": "MovePageUpAndModifySelection"]
        keyCommands?.append(renamed[name] ?? name)
    }

    func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
        let text = (string as? NSAttributedString)?.string ?? string as? String ?? ""
        traceTextInput("setMarkedText \(type(of: string)) of \(text.utf16.count) selected \(selectedRange) range \(replacementRange) in key down \(keyCommands != nil)")
        guard keyCommands == nil else {
            return keyTextCalls.append { [weak self] in self?.setMarkedText(text, selectedRange: selectedRange, replacementRange: replacementRange) }
        }
        guard !text.isEmpty || !markedText.isEmpty else { return }
        if replacementRange.location != NSNotFound, markedText.isEmpty { run { try page?.selectText(replacementRange) } }
        let length = text.utf16.count
        markedText = text
        let start = min(selectedRange.location, length)
        run { try page?.markText(text, selected: NSRange(location: start, length: min(selectedRange.length, length - start))) }
        drain()
    }

    /// The input method is done with its text as it stands: it is committed.
    func unmarkText() {
        guard !markedText.isEmpty else { return }
        insertText(markedText, replacementRange: NSRange(location: NSNotFound, length: 0))
        inputContext?.discardMarkedText()
    }

    func hasMarkedText() -> Bool { !markedText.isEmpty }

    private func traceTextInput(_ message: @autoclosure () -> String) {
        guard Self.tracesTextInput else { return }
        let message = message()
        Self.logger.log("text input: \(message, privacy: .public)")
    }

    private var textInput: (text: String, selected: NSRange, marked: NSRange?)? {
        var state: (text: String, selected: NSRange, marked: NSRange?)?
        run { state = try page?.textInput() }
        return state
    }

    func markedRange() -> NSRange { textInput?.marked ?? NSRange(location: NSNotFound, length: 0) }

    func selectedRange() -> NSRange { textInput?.selected ?? NSRange(location: NSNotFound, length: 0) }

    func attributedSubstring(forProposedRange range: NSRange, actualRange: NSRangePointer?) -> NSAttributedString? {
        guard let text = textInput?.text as NSString?, let shown = range.intersection(NSRange(location: 0, length: text.length)) else { return nil }
        unsafe actualRange?.pointee = shown
        return NSAttributedString(string: text.substring(with: shown))
    }

    func validAttributesForMarkedText() -> [NSAttributedString.Key] { [] }

    func characterIndex(for point: NSPoint) -> Int {
        guard let window = unsafe window else { return NSNotFound }
        let local = convert(window.convertPoint(fromScreen: point), from: nil)
        var index: Int?
        run { index = try page?.textIndex(x: Float(local.x), y: Float(local.y)) }
        return index ?? NSNotFound
    }

    func firstRect(forCharacterRange range: NSRange, actualRange: NSRangePointer?) -> NSRect {
        guard let window = unsafe window else { return .zero }
        var found: (rect: CGRect, lineEnd: Int)?
        run { found = try page?.textRect(range) }
        guard let found else { return .zero }
        unsafe actualRange?.pointee = NSRange(location: range.location, length: max(0, found.lineEnd - range.location))
        return window.convertToScreen(convert(found.rect, to: nil))
    }
}
