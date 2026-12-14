import WebKit
import XCTest
@testable import Lilo

@MainActor
final class WKWebViewTabTeardownTests: XCTestCase {
    func testTeardownCanRunMoreThanOnce() {
        let tab = WKWebViewTab(configuration: WKWebViewConfiguration())

        tab.teardown()
        tab.teardown()
    }

    func testTeardownStopsThePageEvenWhileTheWebViewIsStillHeld() async throws {
        let tab = WKWebViewTab(configuration: WKWebViewConfiguration())
        let webView = tab.wkWebView
        webView.loadHTMLString("<p>live</p>", baseURL: nil)
        // The initial about:blank already reads complete: wait for this page's own content.
        try await waitForJavaScript(tab, "document.readyState === 'complete' && document.body?.textContent === 'live'")

        tab.teardown()

        // The page closes once its beforeunload handler ran, a round trip later.
        let stopped = await pollUntil(timeout: 5) { (try? await webView.evaluateJavaScript("1")) == nil }
        XCTAssertTrue(stopped, "A torn-down page must not run scripts")
    }

    /// A page stuck in a loop, flagged hung as WebKit flags it, and its content process id.
    private func hungTab() async throws -> (WKWebViewTab, pid_t) {
        let tab = WKWebViewTab(configuration: WKWebViewConfiguration())
        tab.wkWebView.loadHTMLString("<p>live</p>", baseURL: nil)
        try await waitForJavaScript(tab, "document.body?.textContent === 'live'")
        let pid = try XCTUnwrap(WebViewPrivateAccessors(tab.wkWebView).pid("_webProcessIdentifier"))
        _ = try await tab.wkWebView.evaluateJavaScript("setTimeout(() => { while (true) {} }, 0); 1")
        tab.webViewWebProcessDidBecomeUnresponsive(tab.wkWebView)
        await pollUntil { tab.isUnresponsive }
        return (tab, pid_t(pid))
    }

    func testTeardownOfAHungPageEndsItsContentProcess() async throws {
        let (tab, pid) = try await hungTab()

        tab.teardown()

        let ended = await pollUntil(timeout: 5) { kill(pid, 0) != 0 }
        XCTAssertTrue(ended, "a hung process outlives its closed tab and takes the site's next pages")
    }

    func testAHiddenPageHungTooLongLosesItsProcess() async throws {
        let limit = WKWebViewTab.hiddenHangLimit
        WKWebViewTab.hiddenHangLimit = .milliseconds(300)
        defer { WKWebViewTab.hiddenHangLimit = limit }
        let (tab, pid) = try await hungTab()
        defer { tab.teardown() }

        let ended = await pollUntil(timeout: 5) { kill(pid, 0) != 0 }

        XCTAssertTrue(ended, "a background page spinning in a loop burns a core until its tab closes")
        let answered = await pollUntil(timeout: 5) { !tab.isUnresponsive }
        XCTAssertTrue(answered, "a dead process is no longer hung: the sidebar would count its seconds forever")
    }

    func testAShownHungPageKeepsItsProcess() async throws {
        let limit = WKWebViewTab.hiddenHangLimit
        WKWebViewTab.hiddenHangLimit = .milliseconds(300)
        defer { WKWebViewTab.hiddenHangLimit = limit }
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        defer { window.close() }
        let tab = WKWebViewTab(configuration: WKWebViewConfiguration())
        defer { tab.teardown() }
        window.contentView?.addSubview(tab.view)
        tab.wkWebView.loadHTMLString("<p>live</p>", baseURL: nil)
        try await waitForJavaScript(tab, "document.body?.textContent === 'live'")
        let pid = try XCTUnwrap(WebViewPrivateAccessors(tab.wkWebView).pid("_webProcessIdentifier"))
        tab.webViewWebProcessDidBecomeUnresponsive(tab.wkWebView)
        await pollUntil { tab.isUnresponsive }

        try await Task.sleep(nanoseconds: 1_000_000_000)

        XCTAssertEqual(kill(pid_t(pid), 0), 0, "on screen, the user decides: the hung card offers a reload")
    }

    func testAPageAnsweringAgainLeavesCoreImageCompositing() async {
        let tab = WKWebViewTab(configuration: WKWebViewConfiguration())
        defer { tab.teardown() }

        tab.webViewWebProcessDidBecomeUnresponsive(tab.wkWebView)
        await pollUntil { tab.isUnresponsive }
        XCTAssertTrue(tab.wkWebView.layerUsesCoreImageFilters)

        tab.webViewWebProcessDidBecomeResponsive(tab.wkWebView)
        await pollUntil { !tab.isUnresponsive }
        XCTAssertFalse(tab.wkWebView.layerUsesCoreImageFilters, "a live page composites directly, its video included")
        XCTAssertTrue(tab.wkWebView.contentFilters.isEmpty)
    }

    func testFactoryTurnsVideoPictureInPictureOff() throws {
        let tab = WKEngineFactory().createTab(configuration: WKEngineFactory.Configuration())
        defer { tab.teardown() }

        guard let allowsPictureInPicture = Self.boolPreference("allowsPictureInPictureMediaPlayback", in: tab.wkWebView.configuration.preferences) else {
            throw XCTSkip("WKPreferences does not expose Picture-in-Picture playback state")
        }
        XCTAssertFalse(allowsPictureInPicture, "Lilo keeps no tab alive for a picture in picture window")
    }

    func testFactoryEnablesMediaDevicesForContentTabs() throws {
        let tab = WKEngineFactory().createTab(configuration: WKEngineFactory.Configuration())
        defer { tab.teardown() }

        guard let mediaDevicesEnabled = Self.boolPreference("mediaDevicesEnabled", in: tab.wkWebView.configuration.preferences) else {
            throw XCTSkip("WKPreferences does not expose media devices playback state")
        }
        XCTAssertTrue(mediaDevicesEnabled)
    }

    func testSyntheticWarmPoolAboutBlankDoesNotOverwritePendingNavigation() {
        let tab = WKWebViewTab(configuration: WKWebViewConfiguration())
        defer { tab.teardown() }

        let spy = WKWebViewTabDelegateSpy()
        tab.delegate = spy

        let targetURL = URL(string: "https://example.com/page")!
        let aboutBlank = URL(string: "about:blank")!
        let aboutBlankUpdate = expectation(description: "about:blank update should be ignored")
        aboutBlankUpdate.isInverted = true

        spy.onUpdateURL = { url in
            if url == aboutBlank {
                aboutBlankUpdate.fulfill()
            }
        }

        tab.loadURL(targetURL)
        tab.wkWebView.load(URLRequest(url: aboutBlank))

        wait(for: [aboutBlankUpdate], timeout: 0.2)

        XCTAssertFalse(spy.updatedURLs.contains(aboutBlank))
        XCTAssertEqual(tab.currentURL, targetURL)
    }

    private static func boolPreference(_ key: String, in preferences: WKPreferences) -> Bool? {
        let selector = NSSelectorFromString("_\(key)")
        let object = preferences as NSObject
        guard object.responds(to: selector) else { return nil }
        typealias BoolMethod = @convention(c) (NSObject, Selector) -> Bool
        return unsafeBitCast(object.method(for: selector), to: BoolMethod.self)(object, selector)
    }

    private func waitForJavaScript(_ tab: WKWebViewTab, _ condition: String, timeout: TimeInterval = 5) async throws {
        let met = await pollUntil(timeout: timeout) {
            ((try? await tab.wkWebView.evaluateJavaScript(condition)) as? Bool) == true
        }
        if !met { XCTFail("Timed out waiting for JavaScript condition: \(condition)") }
    }
}
