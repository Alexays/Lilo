import AppKit
import XCTest
@testable import Lilo

/// The suspender strips a hierarchy's tracking areas to freeze hover behind chrome, but a tooltip's
/// area belongs to the shared NSToolTipManager: removing it corrupts bookkeeping the manager only
/// recomputes on structural updates (a window zoom is one), which crashed as a dangling message send.
@MainActor
final class TrackingAreaSuspenderTests: XCTestCase {
    private var window: NSWindow!

    override func setUp() async throws {
        try await super.setUp()
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
    }

    override func tearDown() {
        window.close()
        window = nil
        super.tearDown()
    }

    private func isTooltipArea(_ area: NSTrackingArea) -> Bool {
        guard let owner = area.owner else { return false }
        return String(describing: type(of: owner)).range(of: "tooltip", options: .caseInsensitive) != nil
    }

    /// A button with a tooltip inside a plain container, the tooltip materialized by a layout pass.
    private func makeHierarchy() -> (root: NSView, button: NSButton) {
        let root = NSView(frame: window.contentView?.bounds ?? .zero)
        window.contentView?.addSubview(root)
        let button = NSButton(frame: NSRect(x: 10, y: 10, width: 100, height: 30))
        button.toolTip = "Tooltip"
        root.addSubview(button)
        window.orderFrontRegardless()
        window.display()
        root.updateTrackingAreas()
        button.updateTrackingAreas()
        // The manager materializes its areas on a run loop turn, not on the layout pass itself.
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.3))
        return (root, button)
    }

    func testSuspendNeverStripsTooltipAreas() throws {
        let (root, button) = makeHierarchy()
        let tooltipAreas = button.trackingAreas.filter(isTooltipArea)
        XCTAssertFalse(tooltipAreas.isEmpty, "The windowed button must materialize its tooltip areas for the test to mean anything")

        let suspender = TrackingAreaSuspender()
        suspender.setSuspended(true, in: root)

        XCTAssertEqual(button.trackingAreas.filter(isTooltipArea).count, tooltipAreas.count, "Tooltip areas are the manager's own: stripping them corrupts its bookkeeping")
    }

    func testSuspendStripsAndRestoreReattachesPlainAreas() throws {
        let (root, button) = makeHierarchy()
        let plain = NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: button)
        button.addTrackingArea(plain)

        let suspender = TrackingAreaSuspender()
        suspender.setSuspended(true, in: root)
        XCTAssertFalse(button.trackingAreas.contains(plain), "Ordinary areas are the churn the suspender exists to freeze")

        suspender.setSuspended(false, in: root)
        XCTAssertTrue(button.trackingAreas.contains(plain), "What was stripped is what comes back, object for object")
    }

    func testSuspendRestoreCycleLeavesTooltipAreasUntouched() throws {
        let (root, button) = makeHierarchy()
        let before = button.trackingAreas.filter(isTooltipArea)

        let suspender = TrackingAreaSuspender()
        suspender.setSuspended(true, in: root)
        suspender.setSuspended(false, in: root)

        XCTAssertEqual(button.trackingAreas.filter(isTooltipArea), before, "Neither dropped nor duplicated: the manager's areas never cycle through the suspender")
    }
}
