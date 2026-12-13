import AppKit
import WebKit
import XCTest
@testable import Lilo

@MainActor
final class SplitPanesControllerTests: XCTestCase {
    private var browser: TemporaryBrowserContext!
    private var controller: MainWindowController!
    private var server: TinyHTTPServer!

    override func setUp() async throws {
        browser = try await TemporaryBrowserContext()
        server = try await TinyHTTPServer(index: "<title>Pane</title>")
        let context = browser.context
        let space = try context.spaceManager!.createSpace(name: "Work", profileId: try context.profileManager!.createProfile(name: "Test").id)
        // Wide enough for DevTools to dock in half of it.
        controller = makeTestWindow(context, showing: space.id, size: NSSize(width: 1400, height: 800))
    }

    override func tearDown() async throws {
        browser.tearDown()
        server = nil
    }

    private func openTab(_ name: String) throws -> UUID {
        try XCTUnwrap(controller.createTabStateFirst(url: URL(string: "http://127.0.0.1:\(server.port)/\(name)"), activate: false)).id
    }

    private func view(_ id: UUID) throws -> NSView {
        try XCTUnwrap(controller.tabManager.loadedContentView(forTabId: id))
    }

    func testDevToolsDockInsideTheirPane() async throws {
        let inspected = try openTab("inspected"), other = try openTab("other")
        controller.activateTabStateFirst(id: inspected)
        controller.dropTab(other, at: nil, side: .edge(vertical: false, before: false))
        controller.activateTabStateFirst(id: inspected)
        let page = try XCTUnwrap(controller.tabManager.stitchTabs.view(for: inspected))
        let loaded = await pollUntil { page.page != nil }
        XCTAssertTrue(loaded)
        let pane = page.frame

        controller.showWebInspector(nil)
        let devTools = try XCTUnwrap(page.devTools)
        addTeardownBlock { @MainActor in devTools.close() }
        XCTAssertTrue(devTools.isDocked)
        let container: NSView = controller.contentContainerView
        let docked = try XCTUnwrap(container.subviews.first { $0 is WKWebView }, "DevTools dock in the window's content")
        XCTAssertEqual(docked.frame, pane, "DevTools take the pane's frame, under its page")
        XCTAssertTrue(pane.contains(page.frame))
        XCTAssertFalse(try view(other).frame.intersects(docked.frame))

        controller.closeSplitView(nil)

        XCTAssertTrue(unsafe docked.superview === container, "DevTools stay docked in the tab once the split closes")
        XCTAssertEqual(docked.frame, container.bounds, "the tab's frame is the whole container again")
        XCTAssertTrue(container.bounds.contains(page.frame))
    }

    func testCloseSplitPaneDissolvesATwoPaneSplitOnTheOtherPane() throws {
        let left = try openTab("left"), right = try openTab("right")
        controller.activateTabStateFirst(id: left)
        controller.dropTab(right, at: nil, side: .edge(vertical: false, before: false))
        controller.activateTabStateFirst(id: left)
        XCTAssertNotNil(controller.tabManager.activeSplit)

        controller.closeActiveSplitPane(nil)

        XCTAssertNil(controller.tabManager.activeSplit)
        XCTAssertEqual(controller.tabManager.activeOpenTabId, right)
        XCTAssertNotNil(controller.tabManager.tab(for: left))
    }

    func testCloseSplitPaneKeepsTheRestOfTheSplitOnScreen() throws {
        let first = try openTab("first"), second = try openTab("second"), third = try openTab("third")
        controller.activateTabStateFirst(id: first)
        controller.dropTab(second, at: nil, side: .edge(vertical: false, before: false))
        controller.dropTab(third, at: first, side: .edge(vertical: true, before: false))
        controller.activateTabStateFirst(id: second)
        XCTAssertEqual(controller.tabManager.activeSplit?.layout.paneIds.count, 3)

        controller.closeActiveSplitPane(nil)

        let remaining = try XCTUnwrap(controller.tabManager.activeSplit).layout.paneIds
        XCTAssertEqual(Set(remaining), [first, third])
        XCTAssertEqual(controller.splitPanes.split?.layout.paneIds.count, 2)
        XCTAssertTrue(remaining.contains(try XCTUnwrap(controller.tabManager.activeOpenTabId)))
        XCTAssertNotNil(controller.tabManager.tab(for: second))
    }

    func testMaximizeSplitPaneLeavesItAsTheOnlyTab() throws {
        let first = try openTab("first"), second = try openTab("second"), third = try openTab("third")
        controller.activateTabStateFirst(id: first)
        controller.dropTab(second, at: nil, side: .edge(vertical: false, before: false))
        controller.dropTab(third, at: first, side: .edge(vertical: true, before: false))
        XCTAssertEqual(controller.tabManager.activeSplit?.layout.paneIds.count, 3)

        controller.activateTabStateFirst(id: second)
        controller.maximizeActiveSplitPane(nil)

        XCTAssertNil(controller.tabManager.activeSplit)
        XCTAssertEqual(controller.tabManager.activeOpenTabId, second)
        for id in [first, second, third] { XCTAssertNotNil(controller.tabManager.tab(for: id)) }
    }

    func testPanesKeepAMarginOffTheContainerEdges() throws {
        let left = try openTab("left"), right = try openTab("right")
        controller.activateTabStateFirst(id: left)
        controller.dropTab(right, at: nil, side: .edge(vertical: false, before: false))
        let bounds = controller.contentContainerView.bounds
        let inner = bounds.insetBy(dx: SplitMarginView.width, dy: SplitMarginView.width)

        var tiled = try XCTUnwrap(controller.splitPanes.dividers.values.first?.frame)
        for id in [left, right] { tiled = tiled.union(try view(id).frame) }
        XCTAssertEqual(tiled, inner, "the panes and the divider tile the container inside the margin")

        controller.closeSplitView(nil)

        let active = try XCTUnwrap(controller.tabManager.activeOpenTabId)
        XCTAssertEqual(try view(active).frame, bounds, "a single page keeps the whole container")
    }
}
