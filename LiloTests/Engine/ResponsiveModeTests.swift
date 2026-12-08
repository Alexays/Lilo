import WebKit
import XCTest
@testable import Lilo

@MainActor
final class ResponsiveModeTests: XCTestCase {
    func testLayoutKeepsAViewportThatFitsAtFullSize() {
        let bounds = NSRect(x: 0, y: 0, width: 1440, height: 900)
        let (frame, zoom) = ResponsiveMode(size: NSSize(width: 375, height: 667)).layout(in: bounds)
        XCTAssertEqual(zoom, 1)
        XCTAssertEqual(frame.size, NSSize(width: 375, height: 667))
        XCTAssertEqual(frame.maxY, bounds.maxY - ResponsiveMode.margin - ResponsiveMode.toolbarRoom, "the preview sits under the toolbar")
        XCTAssertEqual(frame.midX, bounds.midX, accuracy: 1)
    }

    func testLayoutShrinksALargerViewportToTheRoomLeft() {
        let bounds = NSRect(x: 0, y: 0, width: 800, height: 600)
        let (frame, zoom) = ResponsiveMode(size: NSSize(width: 1440, height: 900)).layout(in: bounds)
        XCTAssertLessThan(zoom, 1)
        XCTAssertLessThanOrEqual(frame.width, 800 - 2 * ResponsiveMode.margin)
        XCTAssertLessThanOrEqual(frame.height, 600 - 2 * ResponsiveMode.margin - ResponsiveMode.toolbarRoom)
        XCTAssertEqual(frame.width / zoom, 1440, accuracy: 0.001, "the zoom keeps the chosen CSS width")
    }

    func testPhoneSizeLaysOutAtItsOwnViewport() async throws {
        let (tab, container) = try await loadedTab(width: 1200, height: 900)
        defer { tab.teardown() }
        tab.responsiveMode = ResponsiveMode(size: NSSize(width: 375, height: 667), deviceScaleFactor: 3)
        tab.fitView(in: container.bounds)
        try await assertViewport(of: tab, is: NSSize(width: 375, height: 667))
        let ratio = try await tab.wkWebView.evaluateJavaScript("window.devicePixelRatio") as? Double
        XCTAssertEqual(ratio, 3, "the page sees the chosen device pixel ratio")
    }

    func testDesktopLargerThanTheWindowLaysOutAtItsOwnViewport() async throws {
        let (tab, container) = try await loadedTab(width: 800, height: 600)
        defer { tab.teardown() }
        tab.responsiveMode = ResponsiveMode(size: NSSize(width: 1440, height: 900))
        tab.fitView(in: container.bounds)
        XCTAssertLessThan(tab.view.frame.width, 1440, "the preview is drawn scaled down")
        try await assertViewport(of: tab, is: NSSize(width: 1440, height: 900))

        container.setFrameSize(NSSize(width: 1000, height: 700))
        XCTAssertGreaterThan(tab.view.frame.width, 800 - 2 * ResponsiveMode.margin, "a larger window refits the preview")
        try await assertViewport(of: tab, is: NSSize(width: 1440, height: 900))
    }

    func testExitRestoresFrameZoomAndUserAgent() async throws {
        let (tab, container) = try await loadedTab(width: 1200, height: 900)
        defer { tab.teardown() }
        tab.setPageZoom(1.25)
        tab.fitView(in: container.bounds)
        let userAgent = try await tab.wkWebView.evaluateJavaScript("navigator.userAgent") as? String

        tab.responsiveMode = ResponsiveMode(size: NSSize(width: 375, height: 667), mobileUserAgent: true)
        tab.fitView(in: container.bounds)
        tab.setPageZoom(1.5)
        XCTAssertEqual(tab.pageZoom, 1, accuracy: 0.001, "the user's zoom does not break the preview's viewport")

        tab.responsiveMode = nil
        tab.fitView(in: container.bounds)
        XCTAssertEqual(tab.view.frame, container.bounds)
        XCTAssertEqual(tab.pageZoom, 1.5, accuracy: 0.001, "the zoom set meanwhile comes back")
        XCTAssertTrue(tab.wkWebView.customUserAgent?.isEmpty ?? true)
        let restored = await pollUntil(timeout: 5) {
            (try? await tab.wkWebView.evaluateJavaScript("navigator.userAgent") as? String) == userAgent
        }
        XCTAssertTrue(restored, "the page gets its own user agent back")
    }

    func testMobileUserAgentSurvivesANavigation() async throws {
        let (tab, container) = try await loadedTab(width: 1200, height: 900)
        defer { tab.teardown() }
        tab.responsiveMode = ResponsiveMode(size: NSSize(width: 375, height: 667), mobileUserAgent: true)
        tab.fitView(in: container.bounds)
        tab.wkWebView.loadHTMLString("<p>next</p>", baseURL: URL(string: "https://example.com/next"))
        let isPhone = await pollUntil(timeout: 5) {
            guard tab.wkWebView.url?.path == "/next", !tab.wkWebView.isLoading else { return false }
            let userAgent = try? await tab.wkWebView.evaluateJavaScript("navigator.userAgent") as? String
            return userAgent?.contains("iPhone") == true
        }
        XCTAssertTrue(isPhone, "the next page still reads the phone's user agent")
    }

    func testTheChromeFollowsThePreviewOfTheShownTabAcrossTabSwitches() async throws {
        let browserContext = try await TemporaryBrowserContext()
        defer { browserContext.tearDown() }
        let context = browserContext.context
        let profileId = try context.profileManager!.createProfile(name: "P").id
        let space = try context.spaceManager!.createSpace(name: "S", profileId: profileId)
        let window = makeTestWindow(context, showing: space.id)
        let plain = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "about:blank"))).id
        let other = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "about:blank"))).id
        let previewed = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "about:blank"))).id
        let mode = ResponsiveMode(size: NSSize(width: 375, height: 667))
        window.setResponsiveMode(mode)
        XCTAssertEqual(window.sentResponsiveMode, mode)

        window.activateTabStateFirst(id: plain)
        XCTAssertNil(window.sentResponsiveMode, "a tab without a preview turns the toolbar off")
        window.activateTabStateFirst(id: other)
        XCTAssertNil(window.sentResponsiveMode)
        window.activateTabStateFirst(id: previewed)
        XCTAssertEqual(window.sentResponsiveMode, mode, "the previewed tab brings its toolbar back")
    }

    private func loadedTab(width: CGFloat, height: CGFloat) async throws -> (WKWebViewTab, NSView) {
        let factory = WKEngineFactory()
        let tab = factory.createTab(configuration: .init(dataStore: factory.defaultDataStore()))
        let container = NSView(frame: NSRect(x: 0, y: 0, width: width, height: height))
        container.addSubview(tab.view)
        tab.wkWebView.loadHTMLString("<p>page</p>", baseURL: URL(string: "https://example.com/"))
        _ = await pollUntil(timeout: 5) { tab.wkWebView.url != nil && !tab.wkWebView.isLoading }
        return (tab, container)
    }

    private func assertViewport(of tab: WKWebViewTab, is size: NSSize, line: UInt = #line) async throws {
        var seen = NSSize.zero
        let matches = await pollUntil(timeout: 5) {
            let values = try? await tab.wkWebView.evaluateJavaScript("[innerWidth, innerHeight]") as? [Double]
            seen = NSSize(width: values?.first ?? 0, height: values?.last ?? 0)
            return abs(seen.width - size.width) <= 1 && abs(seen.height - size.height) <= 1
        }
        XCTAssertTrue(matches, "the page's CSS viewport is \(size), not \(seen)", line: line)
    }
}
