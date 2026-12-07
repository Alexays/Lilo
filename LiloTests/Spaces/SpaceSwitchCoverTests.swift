import AppKit
import WebKit
import XCTest
@testable import Lilo

/// A Space switch never shows a blank page: the leaving page covers the content until the shown one has a frame, for as
/// long as its engine can tell when.
@MainActor
final class SpaceSwitchCoverTests: XCTestCase {
    private var browserContext: TemporaryBrowserContext!
    private var hostWindow: NSWindow!

    override func setUp() async throws {
        try await super.setUp()
        browserContext = try await TemporaryBrowserContext()
    }

    override func tearDown() {
        hostWindow?.close()
        hostWindow = nil
        browserContext.tearDown()
        browserContext = nil
        super.tearDown()
    }

    /// A window on screen showing the first of two Spaces.
    private func makeWindow() throws -> (MainWindowController, first: UUID, second: UUID) {
        let context = browserContext.context
        let profileId = try context.profileManager!.createProfile(name: "P").id
        let first = try context.spaceManager!.createSpace(name: "A", profileId: profileId, isPrivate: false)
        let second = try context.spaceManager!.createSpace(name: "B", profileId: profileId, isPrivate: false)
        let window = makeTestWindow(context, showing: first.id)
        hostWindow = NSWindow(contentRect: NSRect(x: -20000, y: -20000, width: 800, height: 600), styleMask: [.titled], backing: .buffered, defer: false)
        hostWindow.isReleasedWhenClosed = false
        hostWindow.contentView = window.contentContainerView
        hostWindow.orderFrontRegardless()
        return (window, first.id, second.id)
    }

    private func committedWebKitTab(_ window: MainWindowController, color: String) async throws -> WKWebViewTab {
        let tab = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "data:text/html,<body style='background:\(color)'>")))
        let engine = try XCTUnwrap(window.tabManager.engineTab(for: tab.id))
        let committed = await pollUntil { engine.hasCommittedContent }
        XCTAssertTrue(committed)
        return engine
    }

    func testTheLeavingPageCoversAWebKitTabUntilItHasDrawn() async throws {
        let (window, first, second) = try makeWindow()
        let shown = try await committedWebKitTab(window, color: "navy")
        window.switchToSpace(second)
        let leaving = try await committedWebKitTab(window, color: "maroon")

        window.switchToSpace(first)
        let container = try XCTUnwrap(window.contentContainerView)
        XCTAssertTrue(window.tabManager.activeEngineTab === shown)
        XCTAssertTrue(shown.view.superview === container)
        XCTAssertTrue(container.subviews.last === leaving.view, "the leaving page stays on top until the shown one draws")

        // Presentation callbacks run in the order they were queued: the cover's runs before this one.
        let drawn = expectation(description: "the shown page drew")
        XCTAssertTrue(shown.afterNextFrame { drawn.fulfill() })
        await fulfillment(of: [drawn], timeout: 10)
        XCTAssertNil(leaving.view.superview, "the cover leaves once the shown page has drawn")
        XCTAssertTrue(shown.view.superview === container)
    }

    /// A Stitch page that kept its frame shows it at once; one whose frame the system took cannot tell yet when it draws.
    /// Either way no cover stays over it.
    func testNoCoverStaysOverAStitchTab() async throws {
        XCTAssertTrue(StitchSessionRef.isAvailable, "the build ships the hosted library and its helper")
        let (window, first, second) = try makeWindow()
        window.setupBridgeLate()
        let leaving = try await committedWebKitTab(window, color: "maroon")
        window.switchToSpace(second)
        browserContext.context.settingsStore?.set("stitchWebTabs", value: "true")
        let server = try await TinyHTTPServer(index: "<title>Shown</title>")
        let tab = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "http://127.0.0.1:\(server.port)/")))
        XCTAssertNotNil(window.tabManager.stitchTabs.view(for: tab.id))
        let loaded = await pollUntil { window.tabManager.tab(for: tab.id)?.title == "Shown" }
        XCTAssertTrue(loaded)
        window.switchToSpace(first)
        window.switchToSpace(second)

        XCTAssertEqual(window.tabManager.activeTab?.id, tab.id)
        XCTAssertNil(leaving.view.superview, "the leaving page never stays over a Stitch tab")
    }
}
