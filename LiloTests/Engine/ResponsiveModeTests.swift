import WebKit
import XCTest
@testable import Lilo

@MainActor
final class ResponsiveModeTests: XCTestCase {
    func testScaleKeepsAViewportThatFitsAtFullSize() {
        let bounds = NSRect(x: 0, y: 0, width: 1440, height: 900)
        XCTAssertEqual(WKWebViewTab.responsiveScale(viewport: NSSize(width: 375, height: 667), in: bounds), 1)
        XCTAssertEqual(WKWebViewTab.responsiveScale(viewport: NSSize(width: 1440, height: 900), in: bounds), 1)
    }

    func testScaleShrinksALargerViewportToFit() {
        let bounds = NSRect(x: 0, y: 0, width: 720, height: 450)
        XCTAssertEqual(WKWebViewTab.responsiveScale(viewport: NSSize(width: 1440, height: 900), in: bounds), 0.5)
    }

    func testScaleHandlesAnEmptyContainer() {
        XCTAssertEqual(WKWebViewTab.responsiveScale(viewport: NSSize(width: 375, height: 667), in: .zero), 1)
    }

    func testMobileUserAgentIsAnIPhone() {
        XCTAssertTrue(ResponsiveMode.mobileUserAgent.contains("iPhone"))
        XCTAssertTrue(ResponsiveMode.mobileUserAgent.contains("Mobile/"))
    }

    func testApplyingAModeSetsThePagesViewportAndUserAgent() async throws {
        let factory = WKEngineFactory()
        let tab = factory.createTab(configuration: .init(dataStore: factory.defaultDataStore()))
        defer { tab.teardown() }
        let webView = tab.wkWebView
        // The preview scales to the window's content area, so the view needs one.
        let container = NSView(frame: NSRect(x: 0, y: 0, width: 1440, height: 900))
        container.addSubview(tab.view)
        webView.loadHTMLString("<p>page</p>", baseURL: URL(string: "https://example.com/"))
        _ = await pollUntil(timeout: 5) { webView.url != nil && !webView.isLoading }

        tab.responsiveMode = ResponsiveMode(size: NSSize(width: 375, height: 667), deviceScaleFactor: 2, mobileUserAgent: true)
        tab.applyResponsiveMode()
        tab.fitView(in: container.bounds)

        let width = await pollUntil(timeout: 5) {
            ((try? await webView.evaluateJavaScript("window.innerWidth")) as? Double ?? 0) == 375
        }
        XCTAssertTrue(width, "the page's CSS viewport is the chosen width")
        let ratio = try await webView.evaluateJavaScript("window.devicePixelRatio") as? Double ?? 0
        XCTAssertEqual(ratio, 2, "the page sees the chosen device pixel ratio")
        XCTAssertTrue(webView.customUserAgent?.contains("iPhone") ?? false)

        tab.responsiveMode = nil
        tab.applyResponsiveMode()
        XCTAssertTrue(webView.customUserAgent?.isEmpty ?? true, "clearing the preview gives the page its own user agent back")
    }
}
