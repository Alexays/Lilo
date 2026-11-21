import AppKit
import IOSurface
import StitchC
import XCTest
@testable import Lilo

/// Web tabs on Stitch: with the setting on, a new tab's page runs in a Stitch helper, never in WebKit, and the window
/// follows it as it follows a WebKit page.
@MainActor
final class StitchTabTests: XCTestCase {
    private var browserContext: TemporaryBrowserContext!
    private var server: TinyHTTPServer!

    override func setUp() async throws {
        try await super.setUp()
        browserContext = try await TemporaryBrowserContext()
        server = try await TinyHTTPServer { request in
            let html = if request.hasPrefix("GET /b ") {
                "<title>Second</title><body style='margin:0;background:rgb(255,0,0)'>"
            } else if request.hasPrefix("GET /popup ") {
                "<title>Popup</title><body style='margin:0;background:rgb(255,0,0)'>"
            } else {
                "<title>First</title><body style='margin:0'><a id=next href='/b' style='display:block;height:50vh'>next</a>"
                    + "<a href='/popup' target=_blank style='display:block;height:50vh'>popup</a>"
            }
            return ("200 OK", ["Content-Type: text/html"], Data(html.utf8))
        }
    }

    override func tearDown() {
        browserContext.tearDown()
        browserContext = nil
        server = nil
        super.tearDown()
    }

    private func url(_ path: String) -> URL { URL(string: "http://127.0.0.1:\(server.port)\(path)")! }

    private func makeWindow(stitch: Bool) throws -> MainWindowController {
        XCTAssertTrue(StitchSessionRef.isAvailable, "the build ships the hosted library and its helper")
        let context = browserContext.context
        if stitch { context.settingsStore?.set("stitchWebTabs", value: "true") }
        let profileId = try context.profileManager!.createProfile(name: "P").id
        let space = try context.spaceManager!.createSpace(name: "S", profileId: profileId, isPrivate: false)
        let window = makeTestWindow(context, showing: space.id)
        window.setupBridgeLate()
        return window
    }

    private func click(_ view: StitchTabView, x: Float, y: Float) throws {
        let page = try XCTUnwrap(view.page)
        for kind in [STITCH_INPUT_POINTER_DOWN, STITCH_INPUT_POINTER_UP] {
            var input = StitchScriptPage.Input(kind: kind, x: x, y: y, timestamp: StitchScriptPage.now)
            input.clickCount = 1
            input.buttons = kind == STITCH_INPUT_POINTER_DOWN ? 1 : 0
            try page.input(input)
        }
    }

    func testTheSettingOffKeepsNewTabsOnWebKit() async throws {
        let window = try makeWindow(stitch: false)
        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/")))
        XCTAssertNil(window.tabManager.stitchTabs.view(for: tab.id))
        XCTAssertNotNil(window.tabManager.engineTab(for: tab.id))
    }

    func testAStitchTabLoadsNavigatesOpensPopupsAsTabsAndCloses() async throws {
        let window = try makeWindow(stitch: true)
        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/")))
        XCTAssertNil(window.tabManager.engineTab(for: tab.id), "no WebKit page for a Stitch tab")
        let view = try XCTUnwrap(window.tabManager.stitchTabs.view(for: tab.id))

        var loaded = await pollUntil { window.tabManager.tab(for: tab.id)?.title == "First" && window.tabManager.tab(for: tab.id)?.isLoading == false }
        XCTAssertTrue(loaded, "the tab shows the page's title once loaded")
        XCTAssertEqual(window.tabManager.tab(for: tab.id)?.url, url("/"))

        try click(view, x: 10, y: 10)
        loaded = await pollUntil { window.tabManager.tab(for: tab.id)?.title == "Second" }
        XCTAssertTrue(loaded, "a link for the page itself loads in its tab")
        XCTAssertEqual(window.tabManager.tab(for: tab.id)?.url, url("/b"))
        XCTAssertEqual(window.tabManager.tab(for: tab.id)?.canGoBack, true)

        view.goBack()
        loaded = await pollUntil { window.tabManager.tab(for: tab.id)?.title == "First" }
        XCTAssertTrue(loaded, "back returns to the first page")
        XCTAssertEqual(window.tabManager.tab(for: tab.id)?.canGoForward, true)

        let before = Set(window.tabManager.openTabs.map(\.id))
        try click(view, x: 10, y: Float(view.bounds.height) * 0.75)
        let opened = await pollUntil { window.tabManager.openTabs.contains { !before.contains($0.id) && $0.title == "Popup" } }
        XCTAssertTrue(opened, "a link for a new window opens a Lilo tab")
        let popup = try XCTUnwrap(window.tabManager.openTabs.first { !before.contains($0.id) })
        XCTAssertEqual(popup.url, url("/popup"))
        XCTAssertNotNil(window.tabManager.stitchTabs.view(for: popup.id), "the opened page runs on Stitch too")

        window.closeTabStateFirst(id: popup.id, undoable: false, askingPage: false)
        XCTAssertNil(window.tabManager.stitchTabs.view(for: popup.id), "closing the tab ends its page")
    }

    func testAHostedPageDrawsItsFrame() async throws {
        XCTAssertTrue(StitchSessionRef.isAvailable, "the build ships the hosted library and its helper")
        let session = try StitchSessionRef.shared(identifier: "test-\(UUID().uuidString)", directory: nil)
        let page = try StitchHostedPage(session: session, url: url("/b").absoluteString, width: 64, height: 48, scale: 1)
        try page.setLifecycle(STITCH_LIFECYCLE_VISIBLE)
        let surface = try ChromeView.makeSurface(width: 64, height: 48)
        var pixel: (UInt8, UInt8, UInt8)?
        let drawn = await pollUntil {
            guard (try? page.title()) == "Second", (try? page.draw(into: surface, age: 0, time: StitchScriptPage.now)) != nil else { return false }
            unsafe surface.lock(options: .readOnly, seed: nil)
            defer { unsafe surface.unlock(options: .readOnly, seed: nil) }
            let row = unsafe surface.baseAddress.advanced(by: 24 * surface.bytesPerRow).assumingMemoryBound(to: UInt8.self)
            pixel = unsafe (row[32 * 4], row[32 * 4 + 1], row[32 * 4 + 2])
            return pixel! == (0, 0, 255)
        }
        XCTAssertTrue(drawn, "the page's red background reaches the surface, got \(String(describing: pixel))")
    }
}
