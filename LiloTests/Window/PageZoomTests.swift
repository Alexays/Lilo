import AppKit
import XCTest
@testable import Lilo

/// View > Zoom In, Zoom Out and Actual Size on the active page, and the levels kept per site.
@MainActor
final class PageZoomTests: XCTestCase {
    private var browserContext: TemporaryBrowserContext!
    private var profileId: UUID!
    private var server: TinyHTTPServer!

    override func setUp() async throws {
        try await super.setUp()
        browserContext = try await TemporaryBrowserContext()
        profileId = try browserContext.context.profileManager!.createProfile(name: "P").id
        server = try await TinyHTTPServer { _ in ("200 OK", ["Content-Type: text/html"], Data("<p>page</p>".utf8)) }
    }

    override func tearDown() {
        browserContext.context.settingsStore!.defaultZoom = 1
        browserContext.tearDown()
        browserContext = nil
        server = nil
        super.tearDown()
    }

    private func url(_ path: String) -> String { "http://127.0.0.1:\(server.port)\(path)" }
    private let host = "127.0.0.1"

    /// The zoom the page shows: its own, else the default one.
    private func pageZoom(_ view: StitchTabView) -> Double { view.zoom ?? browserContext.context.settingsStore!.defaultZoom }

    private var zoomLevels: [String: Double] {
        get throws { try browserContext.context.profileContexts.context(for: profileId).history.zoomLevels() }
    }

    private func makeWindow(isPrivate: Bool = false) throws -> MainWindowController {
        let space = try browserContext.context.spaceManager!.createSpace(name: "S", profileId: profileId, isPrivate: isPrivate)
        return makeTestWindow(browserContext.context, showing: space.id)
    }

    /// Loads `url` in the window's active tab, opening one first if needed.
    @discardableResult
    private func load(_ url: String, in window: MainWindowController) async throws -> StitchTabView {
        if window.tabManager.activeStitchView == nil { _ = try XCTUnwrap(window.createTabStateFirst(url: nil)) }
        let id = try XCTUnwrap(window.tabManager.activeTabId)
        window.tabManager.load(try XCTUnwrap(URL(string: url)), inTab: id)
        let view = try XCTUnwrap(window.tabManager.stitchTabs.view(for: id))
        let loaded = await pollUntil(timeout: 5) { view.url?.absoluteString == url && !view.isLoading }
        XCTAssertTrue(loaded, "\(url) never loaded")
        return view
    }

    func testZoomStepsThroughChromesLevels() async throws {
        let window = try makeWindow()
        let view = try await load(url("/"), in: window)

        window.zoomInCurrentPage(nil)
        XCTAssertEqual(pageZoom(view), 1.1, accuracy: 0.001)
        window.zoomInCurrentPage(nil)
        XCTAssertEqual(pageZoom(view), 1.25, accuracy: 0.001)
        for _ in 0..<20 { window.zoomInCurrentPage(nil) }
        XCTAssertEqual(pageZoom(view), 5, accuracy: 0.001)
        for _ in 0..<20 { window.zoomOutCurrentPage(nil) }
        XCTAssertEqual(pageZoom(view), 0.25, accuracy: 0.001)
        window.zoomInCurrentPage(nil)
        XCTAssertEqual(pageZoom(view), 1 / 3, accuracy: 0.001)
    }

    func testAPageWithoutAHostZoomsWithoutKeepingALevel() async throws {
        let window = try makeWindow()
        let view = try await load("about:blank", in: window)

        window.zoomInCurrentPage(nil)

        XCTAssertEqual(pageZoom(view), 1.1, accuracy: 0.001)
        XCTAssertTrue(try zoomLevels.isEmpty)
    }

    func testActualSizeIsTheDefaultZoomAndOnlyOtherLevelsAreKept() async throws {
        browserContext.context.settingsStore!.defaultZoom = 1.25
        let window = try makeWindow()
        let view = try await load(url("/"), in: window)
        XCTAssertEqual(pageZoom(view), 1.25, accuracy: 0.001)

        window.zoomInCurrentPage(nil)
        XCTAssertEqual(try zoomLevels[host] ?? 0, 1.5, accuracy: 0.001)
        window.resetCurrentPageZoom(nil)

        XCTAssertEqual(pageZoom(view), 1.25, accuracy: 0.001)
        XCTAssertNil(try zoomLevels[host])

        window.zoomOutCurrentPage(nil)
        window.zoomOutCurrentPage(nil)
        try await load(url("/next"), in: window)

        XCTAssertEqual(pageZoom(view), 1, accuracy: 0.001)
        XCTAssertEqual(try zoomLevels[host] ?? 0, 1, accuracy: 0.001)
    }

    func testAPrivateSpaceKeepsItsZoomInMemoryOverTheProfiles() async throws {
        let window = try makeWindow()
        try await load(url("/"), in: window)
        window.zoomInCurrentPage(nil)
        let privateWindow = try makeWindow(isPrivate: true)

        let view = try await load(url("/"), in: privateWindow)
        XCTAssertEqual(pageZoom(view), 1.1, accuracy: 0.001)
        privateWindow.zoomInCurrentPage(nil)
        try await load(url("/next"), in: privateWindow)

        XCTAssertEqual(pageZoom(view), 1.25, accuracy: 0.001)
        XCTAssertEqual(try zoomLevels, [host: 1.1])
    }
}
