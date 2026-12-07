import AppKit
import Stitch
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
        // On screen: a Stitch page in a window no one sees stays hidden and draws nothing.
        hostWindow = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.borderless], backing: .buffered, defer: false)
        hostWindow.level = .floating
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

    /// A Stitch tab of a Space never shown gets its page as the Space shows: the leaving page covers it until its first frame.
    func testTheLeavingPageCoversAStitchTabWithoutAFrameUntilItHasDrawn() async throws {
        XCTAssertTrue(StitchSessionRef.isAvailable, "the build ships the hosted library and its helper")
        let (window, _, second) = try makeWindow()
        window.setupBridgeLate()
        let leaving = try await committedWebKitTab(window, color: "maroon")
        browserContext.context.settingsStore?.set("stitchWebTabs", value: "true")
        let server = try await TinyHTTPServer(index: "<title>Shown</title><body style='background:navy'>")
        let tab = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "http://127.0.0.1:\(server.port)/"), activate: false, inSpace: second))
        XCTAssertNil(window.tabManager.stitchTabs.view(for: tab.id))

        window.switchToSpace(second)
        let container = try XCTUnwrap(window.contentContainerView)
        XCTAssertEqual(window.tabManager.activeTab?.id, tab.id)
        let shown = try XCTUnwrap(window.tabManager.stitchTabs.view(for: tab.id))
        XCTAssertTrue(shown.page.map { unsafe stitch_page_surface($0.handle.raw) == nil } ?? true, "a page just asked for has no frame yet")
        XCTAssertTrue(container.subviews.last === leaving.view, "the leaving page stays on top until the shown one draws")

        // Callbacks run in the order they were queued: the cover's runs before this one.
        let drawn = expectation(description: "the shown page drew")
        XCTAssertTrue(shown.afterNextFrame { drawn.fulfill() })
        await fulfillment(of: [drawn], timeout: 15)
        XCTAssertNil(leaving.view.superview, "the cover leaves once the shown page has drawn")
    }
}
