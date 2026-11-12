import AppKit
import WebKit

/// Private WebKit SPI reaching `_impl` past `WKMouseTrackingObserver`'s topmost gate: WKWebView does not override
/// mouseExited, so this selector is the only native way to clear a page's hover. _simulateMouseExit: needs 14.0+.
@objc private protocol WKMouseSimSPI {
    @objc(_simulateMouseExit:) func _simulateMouseExit(_ event: NSEvent)
}

/// The one thing the chrome host asks of the tab content under it, the seam a non-WebKit content view implements.
@MainActor
protocol ChromeCoveredContent: AnyObject {
    /// The chrome now covers the pointer: the content drops the hover it holds.
    func liloClearPageHover()
}

extension WKWebView: ChromeCoveredContent {
    /// Clears stuck :hover by re-hit-testing at `windowPoint` (WebKit maps the exit to a buttonless move).
    func liloSimulateMouseExit(atWindowPoint windowPoint: NSPoint) {
        guard let window = unsafe window,
              let event = unsafe NSEvent.enterExitEvent(
                with: .mouseExited, location: windowPoint, modifierFlags: [],
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                context: nil, eventNumber: 0, trackingNumber: 0, userData: nil)
        else { return }
        let sel = #selector(WKMouseSimSPI._simulateMouseExit(_:))
        guard responds(to: sel) else { return }
        unsafe unsafeBitCast(self, to: WKMouseSimSPI.self)._simulateMouseExit(event)
    }

    /// Clears all stale :hover by re-hit-testing a point outside the viewport: an edge point rounds back onto an
    /// edge-spanning element, while 200pt past the top-left corner is far enough that WebKit does not clamp it in.
    func liloClearPageHover() {
        liloSimulateMouseExit(atWindowPoint: convert(NSPoint(x: -200, y: -200), to: nil))
    }
}

/// Native source of truth for chrome-owned interactive rects.
final class ChromeInteractiveZoneStore {
    private var zones: [String: NSRect] = [:]
    var onZonesChanged: (([String: NSRect]) -> Void)?

    /// One frame's worth of moved zones (a window or sidebar resize moves them all): one fanout.
    func registerZones(_ batch: [(id: String, rect: NSRect)]) {
        assert(Thread.isMainThread)
        var changed = false
        for zone in batch where zones[zone.id] != zone.rect {
            zones[zone.id] = zone.rect
            changed = true
        }
        if changed { onZonesChanged?(zones) }
    }

    func removeZone(id: String) {
        assert(Thread.isMainThread)
        zones.removeValue(forKey: id)
        onZonesChanged?(zones)
    }

    func currentZones() -> [String: NSRect] {
        assert(Thread.isMainThread)
        return zones
    }

    func isInteractive(_ point: NSPoint, in bounds: NSRect, isFlipped: Bool = false) -> Bool {
        assert(Thread.isMainThread)
        let viewportPoint = viewportPoint(from: point, in: bounds, isFlipped: isFlipped)
        // O(zones): ~6 rects, linear contains. Deliberately not spatially indexed
        // (YAGNI at this size). Do not "optimize" blindly.
        return zones.values.contains { $0.contains(viewportPoint) }
    }

    func zoneId(at point: NSPoint, in bounds: NSRect, isFlipped: Bool = false) -> String? {
        assert(Thread.isMainThread)
        let viewportPoint = viewportPoint(from: point, in: bounds, isFlipped: isFlipped)
        return zones.first { $0.value.contains(viewportPoint) }?.key
    }

    @MainActor
    func isInteractive(windowPoint: NSPoint, in chromeView: NSView) -> Bool {
        isInteractive(chromeView.convert(windowPoint, from: nil), in: chromeView.bounds, isFlipped: chromeView.isFlipped)
    }

    func viewportPoint(from point: NSPoint, in bounds: NSRect, isFlipped: Bool) -> NSPoint {
        isFlipped ? point : NSPoint(x: point.x, y: bounds.height - point.y)
    }
}

@MainActor
final class TrackingAreaSuspender {
    enum RestoreBehavior {
        case reattach
        case reattachNonTooltipAreas
    }

    private struct SuspendedTrackingArea {
        weak var view: NSView?
        let area: NSTrackingArea
    }

    private weak var rootView: NSView?
    private var suspendedTrackingAreas: [SuspendedTrackingArea] = []
    private var restoreBehavior: RestoreBehavior = .reattach

    // Removing tracking areas is the only reliable way to stop a WKWebView's hover and cursor churn under the chrome:
    // WebKit tracks every point of its view, chrome zones included.
    func setSuspended(_ suspended: Bool, in rootView: NSView?, restoreBehavior: RestoreBehavior = .reattach) {
        guard let rootView else {
            restore()
            return
        }

        if self.rootView !== rootView {
            restore()
        }

        switch (suspended, suspendedTrackingAreas.isEmpty) {
        case (true, true):
            self.rootView = rootView
            self.restoreBehavior = restoreBehavior
            suspend(from: rootView)
        case (false, false):
            restore()
        default:
            break
        }
    }

    private func suspend(from view: NSView) {
        for area in view.trackingAreas {
            view.removeTrackingArea(area)
            suspendedTrackingAreas.append(SuspendedTrackingArea(view: view, area: area))
        }

        for subview in view.subviews {
            suspend(from: subview)
        }
    }

    private func restore() {
        let suspended = suspendedTrackingAreas
        suspendedTrackingAreas.removeAll(keepingCapacity: true)

        var restoredAny = false
        for item in suspended {
            if restoreBehavior == .reattach || (restoreBehavior == .reattachNonTooltipAreas && !item.area.isTooltipTrackingArea) {
                item.view?.addTrackingArea(item.area)
                restoredAny = true
            }
        }

        // Nothing reattached means no tracking state changed, so the recursive update +
        // window-wide cursor invalidation would be pure churn.
        if restoredAny, let rootView {
            updateTrackingAreasRecursively(in: rootView)
            unsafe rootView.window?.invalidateCursorRects(for: rootView)
            unsafe rootView.window?.resetCursorRects()
        }

        rootView = nil
        restoreBehavior = .reattach
    }

    private func updateTrackingAreasRecursively(in view: NSView) {
        view.updateTrackingAreas()
        for subview in view.subviews {
            updateTrackingAreasRecursively(in: subview)
        }
    }
}

private extension NSTrackingArea {
    var isTooltipTrackingArea: Bool {
        guard let owner else { return false }
        return String(describing: type(of: owner)).range(of: "tooltip", options: .caseInsensitive) != nil
    }
}

/// The window's keyboard shortcuts and pointer bookkeeping around the chrome. AppKit routes each event between the
/// chrome and the content itself, from `ChromeView.hitTest`; what remains here exists because tab content is a WKWebView,
/// which hovers every point of its view, those under chrome zones too.
@MainActor
final class ChromeInputController {
    enum Surface: Equatable {
        case chrome
        case content
        case none
    }

    unowned let controller: MainWindowController
    /// What the content area shows (a page, a terminal, a diff); nil between tabs.
    private weak var contentView: NSView?
    private let contentHoverSuspender = TrackingAreaSuspender()
    private var keyMonitor: Any?
    private var hoverMonitor: Any?
    private var pointerOverChrome = false

    init(controller: MainWindowController) {
        self.controller = controller
    }

    /// Hands every key to the window's shortcuts and every mouse move and press to `updatePointer(for:)`.
    /// Local monitors run on the main thread.
    func startMonitoring() {
        keyMonitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .keyUp, .flagsChanged]) { [weak self] event in
            MainActor.assumeIsolated { self?.controller.handleMonitoredKeyboardEvent(event) == true } ? nil : event
        }
        controller.window?.acceptsMouseMovedEvents = true
        hoverMonitor = NSEvent.addLocalMonitorForEvents(
            matching: [.mouseMoved, .leftMouseDown, .rightMouseDown, .otherMouseDown, .leftMouseUp, .otherMouseUp]
        ) { [weak self] event in
            MainActor.assumeIsolated {
                // Every window sees each move: reject other windows' events before allocating anything.
                guard let self, event.window === self.controller.window else { return }
                if event.type == .otherMouseUp, event.buttonNumber == 3 || event.buttonNumber == 4 {
                    // A mouse's back and forward buttons: WebKit leaves them to the app on macOS, as Chrome handles them on release.
                    if event.buttonNumber == 3 { self.controller.goBackInHistory(nil) } else { self.controller.goForwardInHistory(nil) }
                } else if event.type == .leftMouseUp || event.type == .otherMouseUp {
                    // Seen before WebKit's own handling, so a page's click handler always runs after it is recorded.
                    self.controller.lastClick = WKWebViewTab.Click(
                        uptime: event.timestamp, buttonNumber: event.buttonNumber,
                        modifierFlags: event.modifierFlags.intersection(.deviceIndependentFlagsMask)
                    )
                } else {
                    self.updatePointer(for: event)
                }
            }
            return event
        }
    }

    func stop() {
        for monitor in [keyMonitor, hoverMonitor].compactMap({ $0 }) { NSEvent.removeMonitor(monitor) }
        (keyMonitor, hoverMonitor) = (nil, nil)
        contentHoverSuspender.setSuspended(false, in: nil)
    }

    func setContentView(_ contentView: NSView?) {
        self.contentView = contentView
    }

    func currentContentView() -> NSView? { contentView }

    func containsContentResponder(_ responder: NSResponder?) -> Bool {
        guard let responder = responder as? NSView, let contentView else { return false }
        return responder === contentView || responder.isDescendant(of: contentView)
    }

    /// A key no view took while focus is nowhere goes to the content.
    func routeUnhandledGlobalEvent(_ event: NSEvent) -> Bool {
        guard let contentView else { return false }
        // A page under its tab-modal dialog takes no keys.
        if contentView.subviews.contains(where: { $0 is TabModalDialogView }) { return false }
        switch event.type {
        case .keyDown: contentView.keyDown(with: event)
        case .keyUp: contentView.keyUp(with: event)
        case .flagsChanged: contentView.flagsChanged(with: event)
        default: return false
        }
        return true
    }

    /// Over a chrome zone the pages under it keep no hover and no hovered link; a press on content tells the chrome,
    /// which blurs its focused element, and makes that pane's tab the active one.
    func updatePointer(for event: NSEvent) {
        controller.sidePanel.pointerMoved(to: event.locationInWindow)
        let overChrome = controller.chromeInteractiveZones.isInteractive(windowPoint: event.locationInWindow, in: controller.chromeView)
        // A drag holds its page's hover wherever the pointer goes, as AppKit holds the drag's view.
        if overChrome != pointerOverChrome, NSEvent.pressedMouseButtons == 0 {
            pointerOverChrome = overChrome
            contentHoverSuspender.setSuspended(overChrome, in: controller.contentContainerView, restoreBehavior: .reattachNonTooltipAreas)
            // Removing the tracking areas freezes the page's :hover rather than clearing it, so the clear is explicit.
            if overChrome {
                for id in controller.displayedTabIds {
                    (controller.tabManager.engineTab(for: id)?.view as? ChromeCoveredContent)?.liloClearPageHover()
                }
                controller.sendHoveredLink("")
            }
        }
        guard event.isMouseDown, !overChrome else { return }
        _ = controller.splitPanes.view(for: event)
        controller.tabManager.activeEngineTab?.logUserInteraction()
        controller.bridgeRouter.send(event: "contentInteraction", data: ["isMouseDown": true])
    }
}

extension MainWindowController {
    /// Which surface owns keyboard focus, read from `window.firstResponder`; never read on a hover move.
    var focusOwner: ChromeInputController.Surface {
        if isFirstResponderInsideChromeUI() { return .chrome }
        if isFirstResponderInsideContentView() { return .content }
        return .none
    }

    func isFirstResponderInsideChromeUI() -> Bool {
        contains(responder: window?.firstResponder)
    }

    func isFirstResponderInsideContentView() -> Bool {
        chromeInput.containsContentResponder(window?.firstResponder)
    }

    /// True if `responder` is the chrome view.
    func contains(responder: NSResponder?) -> Bool {
        responder === chromeView
    }

    /// Click-less request to give the chrome keyboard focus (command bar, new tab, history).
    func focusChrome() {
        guard focusOwner != .chrome else { return }
        window?.makeFirstResponder(chromeView)
    }

    /// Gives `contentView` keyboard focus (tab activation), and always blurs the chrome DOM, which may
    /// still hold `activeElement` from a prior chrome visit (`blurChromeFocus` in App.svelte).
    func focusContent(_ contentView: NSView) {
        if focusOwner != .content {
            window?.makeFirstResponder(contentView)
        }
        bridgeRouter.send(event: "contentInteraction", data: ["isMouseDown": true])
    }

    /// Hands the keyboard back to what the content area shows (a shown peek, the terminal or the page)
    /// when a chrome bar closes. A blank tab has no page to take it.
    func focusPage() {
        if let peek = pagePopups.values.first(where: { unsafe $0.peekView?.superview != nil }) {
            focusContent(peek.engine.wkWebView)
        } else if let terminal = activeTerminalView {
            focusContent(terminal)
        } else if tabManager.activeTab?.url != nil, let engine = tabManager.activeEngineTab {
            focusContent(engine.view)
        }
    }
}

private extension NSEvent {
    var isMouseDown: Bool {
        switch type {
        case .leftMouseDown, .rightMouseDown, .otherMouseDown:
            return true
        default:
            return false
        }
    }
}
