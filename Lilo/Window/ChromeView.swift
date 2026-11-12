import AppKit
import IOSurface
import OSLog
import QuartzCore
import StitchC

/// The browser chrome: Lilo's Svelte bundle running in a Stitch page in this process, drawn into IOSurfaces the layer
/// shows as they are (no copy). It owns the pixels of the chrome's interactive zones: everywhere else `hitTest`
/// answers nil, so AppKit hands the event to the content underneath. The page is driven by what its wake asks for
/// only: a display link while it wants frames, one timer for its next task, nothing at idle.
@MainActor
final class ChromeView: NSView {
    var maximizeWindow: (() -> Void)?
    var performWindowDrag: ((NSEvent) -> Void)?
    /// A message the chrome posted to the `lilo` channel, as JSON.
    var onMessage: ((Data) -> Void)?
    /// The most recent left-mouse-down: a window drag starts from it.
    private(set) var lastMouseDownEvent: NSEvent?
    let zoneStore: ChromeInteractiveZoneStore

    private var page: StitchScriptPage?
    /// Reached by the engine's waker from V8's threads; holds the view weakly, and outlives the page.
    private let wakeTarget: WakeTarget
    private(set) var surfaces: [IOSurface] = []
    /// The frame each surface last presented, 0 for none, from which its age follows.
    private var presented: [Int] = []
    private var frames = 0
    private var front = 0
    private(set) var link: CADisplayLink?
    private(set) var timer: DispatchSourceTimer?
    private(set) var isShown = false
    private(set) var failed = false
    private var pointerInside = false
    /// A press that began in the chrome is held: Escape belongs to its drag, wherever key focus is.
    private(set) var holdsPress = false
    private static let surfaceCount = 3
    private static let logger = Logger(liloCategory: "chrome")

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

    init(frame: NSRect, zoneStore: ChromeInteractiveZoneStore) {
        self.zoneStore = zoneStore
        wakeTarget = WakeTarget()
        super.init(frame: frame)
        wakeTarget.view = self
        wantsLayer = true
        layerContentsRedrawPolicy = .never
        layer?.contentsGravity = .topLeft
        layer?.isOpaque = false
    }

    /// Loads the chrome bundle the app ships in `chrome-ui` in a viewport of the view's size, `bootstrap` running
    /// before it.
    func load(bootstrap: String) throws {
        guard let directory = Bundle.main.url(forResource: "chrome-ui", withExtension: nil) else {
            throw StitchError(status: STITCH_ERROR_NOT_FOUND, message: "the app has no chrome-ui folder")
        }
        let waker: StitchWakeFn = { user in
            guard let user = unsafe user else { return }
            let target = unsafe Unmanaged<WakeTarget>.fromOpaque(user).takeUnretainedValue()
            DispatchQueue.main.async { MainActor.assumeIsolated { target.view?.schedule() } }
        }
        let page = try unsafe StitchScriptPage(
            directory: directory, entry: "index.html", scripts: [("lilo-host.js", Self.hostScript), ("lilo-bootstrap.js", bootstrap)], channels: ["lilo"],
            width: Int(bounds.width), height: Int(bounds.height),
            scale: unsafe window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2,
            waker: waker, wakerUser: unsafe Unmanaged.passUnretained(wakeTarget).toOpaque()
        )
        try page.startClock()
        try page.setLifecycle(STITCH_LIFECYCLE_HIDDEN)
        self.page = page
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
        run { try page?.callGlobal("__liloHost.\(function)", json: json) }
        drain()
    }

    /// Takes what the page's script posted: after every call that ran script.
    private func drain() {
        var messages: [StitchScriptPage.Message] = []
        var errors: [String] = []
        run {
            messages = try page?.takeMessages() ?? []
            errors = try page?.takeErrors() ?? []
        }
        for error in errors { Self.logger.error("chrome: \(error, privacy: .public)") }
        if let onMessage { for message in messages where message.channel == 0 { onMessage(message.json) } }
        schedule()
    }

    // MARK: Frames

    /// Arms exactly what the page's wake asks for: the display link for a frame while shown, one timer for its next
    /// task, or nothing.
    func schedule() {
        guard !failed else { return stopFrames() }
        var wake: StitchWake?
        run { wake = try page?.wake() }
        guard let wake, !failed else { return stopFrames() }
        if wake.kind == STITCH_WAKE_NEXT_FRAME, isShown {
            cancelTimer()
            startLink()
        } else if wake.kind == STITCH_WAKE_AT {
            stopLink()
            armTimer(at: wake.at_ns)
        } else {
            stopFrames()
        }
    }

    private func startLink() {
        guard link == nil else { return }
        // Every refresh: the pace's 60 Hz cap matters only to a host in low power, which Lilo does not set.
        let link = displayLink(target: self, selector: #selector(tick))
        link.add(to: .main, forMode: .common)
        self.link = link
    }

    private func armTimer(at time: UInt64) {
        cancelTimer()
        let timer = DispatchSource.makeTimerSource(queue: .main)
        timer.schedule(deadline: DispatchTime(uptimeNanoseconds: max(time, StitchScriptPage.now)), leeway: .milliseconds(2))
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

    private func stopLink() {
        link?.invalidate()
        link = nil
    }

    private func cancelTimer() {
        timer?.cancel()
        timer = nil
    }

    private func stopFrames() {
        stopLink()
        cancelTimer()
    }

    @objc private func tick(_ link: CADisplayLink) {
        // The time the frame shows: transitions and animation frames follow the display, not this callback.
        drawFrame(at: UInt64(link.targetTimestamp * 1_000_000_000))
        drain()
    }

    /// Draws into the least recently presented surface the window server no longer reads, else waits for the next tick.
    private func drawFrame(at time: UInt64) {
        guard isShown, !surfaces.isEmpty else { return }
        let free = surfaces.indices
            .filter { $0 != front || frames == 0 }
            .sorted { presented[$0] < presented[$1] }
            .first { !surfaces[$0].isInUse }
        guard let back = free else { return }
        let age = presented[back] == 0 ? 0 : UInt32(frames + 1 - presented[back])
        var drawn = false
        run { drawn = try page?.draw(into: surfaces[back], age: age, time: time) ?? false }
        guard drawn else { return }
        frames += 1
        presented[back] = frames
        front = back
        layer?.contents = surfaces[back]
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

    override func viewDidMoveToWindow() { updateVisibility() }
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
        schedule()
    }

    /// Visible: surfaces, and a whole frame at once. Hidden or occluded: the surfaces go and the page frees what it
    /// rebuilds on demand; its timers keep running, as the chrome follows the browser's state while hidden.
    private func updateVisibility() {
        let shown = unsafe !failed && !isHiddenOrHasHiddenAncestor && window.map { $0.occlusionState.contains(.visible) } == true
        guard shown != isShown else { return }
        isShown = shown
        if shown {
            run { try page?.setLifecycle(unsafe window?.isKeyWindow == true ? STITCH_LIFECYCLE_VISIBLE_FOCUSED : STITCH_LIFECYCLE_VISIBLE) }
            viewDidChangeEffectiveAppearance()
            resizePage()
            drawFrame(at: StitchScriptPage.now)
            drain()
        } else {
            stopLink()
            surfaces = []
            presented = []
            layer?.contents = nil
            run {
                try page?.setLifecycle(STITCH_LIFECYCLE_HIDDEN)
                try page?.trim(STITCH_TRIM_FRAME)
            }
            schedule()
        }
    }

    private func resizePage() {
        guard isShown, let page, let window = unsafe window, bounds.width >= 1, bounds.height >= 1 else { return }
        let backing = window.backingScaleFactor
        layer?.contentsScale = backing
        run {
            try page.resize(width: Int(bounds.width.rounded(.up)), height: Int(bounds.height.rounded(.up)), scale: backing)
            // After a resize every surface's pixels are unknown to the engine: each is drawn whole next.
            presented = Array(repeating: 0, count: Self.surfaceCount)
            let size = try page.deviceSize()
            guard surfaces.first.map({ ($0.width, $0.height) != (size.width, size.height) }) ?? true else { return }
            let sRGB = CGColorSpace(name: CGColorSpace.sRGB)?.copyPropertyList()
            surfaces = try (0..<Self.surfaceCount).map { _ in
                guard let surface = IOSurface(properties: [
                    .width: size.width, .height: size.height, .bytesPerElement: 4, .pixelFormat: 0x4247_5241 // 'BGRA'
                ]) else { throw StitchError(status: STITCH_ERROR_TOO_LARGE, message: "no IOSurface of \(size.width)x\(size.height)") }
                if let sRGB { IOSurfaceSetValue(surface, kIOSurfaceColorSpace, sRGB) }
                return surface
            }
        }
        schedule()
    }

    // MARK: Input

    override func hitTest(_ point: NSPoint) -> NSView? {
        // `point` is in the superview's coordinates.
        guard unsafe zoneStore.isInteractive(windowPoint: superview?.convert(point, to: nil) ?? point, in: self) else { return nil }
        return self
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(NSTrackingArea(
            rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .cursorUpdate, .activeInKeyWindow, .inVisibleRect], owner: self
        ))
    }

    override func becomeFirstResponder() -> Bool {
        if unsafe window?.isKeyWindow == true { send(makeInput(STITCH_INPUT_WINDOW_FOCUS, nil)) }
        return true
    }

    override func resignFirstResponder() -> Bool {
        send(makeInput(STITCH_INPUT_WINDOW_BLUR, nil))
        return true
    }

    @objc private func windowKeyChanged() {
        guard unsafe window?.firstResponder === self else { return }
        send(makeInput(unsafe window?.isKeyWindow == true ? STITCH_INPUT_WINDOW_FOCUS : STITCH_INPUT_WINDOW_BLUR, nil))
    }

    /// The engine sets no cursor yet: the chrome's zones show the arrow, whatever the page under them asked for.
    override func cursorUpdate(with event: NSEvent) {
        if zoneStore.isInteractive(windowPoint: event.locationInWindow, in: self) { NSCursor.arrow.set() } else { super.cursorUpdate(with: event) }
    }

    override func mouseMoved(with event: NSEvent) {
        // Over content the chrome's :hover goes, as the pointer left it.
        if zoneStore.isInteractive(windowPoint: event.locationInWindow, in: self) {
            pointerInside = true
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
    }

    override func mouseDown(with event: NSEvent) {
        lastMouseDownEvent = event
        if event.clickCount == 2, isContentInsetZone(event) {
            if let maximizeWindow { maximizeWindow() } else { unsafe window?.zoom(nil) }
            return
        }
        press(STITCH_INPUT_POINTER_DOWN, event)
    }

    override func mouseDragged(with event: NSEvent) {
        if let lastMouseDownEvent, lastMouseDownEvent.clickCount == 1, isContentInsetZone(lastMouseDownEvent) {
            if let performWindowDrag { performWindowDrag(lastMouseDownEvent) } else { unsafe window?.performDrag(with: lastMouseDownEvent) }
            return
        }
        send(makeInput(STITCH_INPUT_POINTER_MOVE, event))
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
        var input = makeInput(kind, event)
        // The DOM's `button`: AppKit numbers the right button 1 and the middle 2, the DOM the other way round.
        input.button = UInt32([0: 0, 1: 2, 2: 1][event.buttonNumber] ?? min(event.buttonNumber, 255))
        input.clickCount = UInt32(min(event.clickCount, 255))
        send(input)
    }

    override func scrollWheel(with event: NSEvent) {
        var input = makeInput(STITCH_INPUT_WHEEL, event)
        // Device pixels, as the DOM's deltaMode 0; AppKit's deltas point the other way, and a notched wheel counts lines.
        let scale = Float(unsafe window?.backingScaleFactor ?? 2) * (event.hasPreciseScrollingDeltas ? 1 : 40)
        (input.dx, input.dy) = (-Float(event.scrollingDeltaX) * scale, -Float(event.scrollingDeltaY) * scale)
        send(input)
    }

    override func keyDown(with event: NSEvent) { key(event, down: true) }
    override func keyUp(with event: NSEvent) { key(event, down: false) }

    private func key(_ event: NSEvent, down: Bool) {
        var input = makeInput(down ? STITCH_INPUT_KEY_DOWN : STITCH_INPUT_KEY_UP, event)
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
            input.buttons = UInt32(NSEvent.pressedMouseButtons & 0x1F)
        }
        let flags = event.modifierFlags
        input.modifiers = (flags.contains(.shift) ? UInt32(STITCH_MODIFIER_SHIFT) : 0)
            | (flags.contains(.control) ? UInt32(STITCH_MODIFIER_CONTROL) : 0)
            | (flags.contains(.option) ? UInt32(STITCH_MODIFIER_ALT) : 0)
            | (flags.contains(.command) ? UInt32(STITCH_MODIFIER_META) : 0)
        return input
    }

    private func send(_ input: StitchScriptPage.Input) {
        run { try page?.input(input) }
        drain()
    }

    private func isContentInsetZone(_ event: NSEvent) -> Bool {
        zoneStore.zoneId(at: convert(event.locationInWindow, from: nil), in: bounds, isFlipped: isFlipped) == "content-inset-zone"
    }

    /// Runs a Stitch call; a failure, a panic included, stops the page: main, on WebKit, is this branch's fallback.
    private func run(_ call: () throws -> Void) {
        guard !failed else { return }
        do {
            try call()
        } catch {
            Self.logger.fault("chrome page failed: \(String(describing: error), privacy: .public)")
            failed = true
            stopFrames()
        }
    }

    /// Ends the page, its frames and its timers.
    func close() {
        failed = true
        stopFrames()
        updateVisibility()
        page = nil
    }

    /// The DOM `key` of the keys that type no character.
    private static let keyNames: [UInt16: String] = [
        36: "Enter", 76: "Enter", 48: "Tab", 51: "Backspace", 53: "Escape", 117: "Delete", 115: "Home", 119: "End",
        116: "PageUp", 121: "PageDown", 123: "ArrowLeft", 124: "ArrowRight", 125: "ArrowDown", 126: "ArrowUp"
    ]

    /// The DOM `code` of each key of an ANSI keyboard, by macOS virtual key code.
    private static let codes: [UInt16: String] = {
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
