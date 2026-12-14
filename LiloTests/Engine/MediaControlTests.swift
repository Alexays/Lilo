import WebKit
import XCTest
@testable import Lilo

@MainActor
final class MediaControlTests: XCTestCase {

    func testALiveConnectionKeepsATabInACall() {
        let tab = WKWebViewTab(configuration: WKWebViewConfiguration())
        defer { tab.teardown() }
        XCTAssertFalse(tab.isInCall)

        tab.callControls.hasLiveConnection = true

        XCTAssertTrue(tab.isInCall, "Meet's companion mode: no capture and no Media Session action, a live connection")
    }

    func testACallOrAnAgentRunsAtFullSpeedWhileItsTabIsHidden() throws {
        let tab = WKWebViewTab(configuration: WKWebViewConfiguration())
        defer { tab.teardown() }
        let preferences = tab.wkWebView.configuration.preferences
        let keys = ["pageVisibilityBasedProcessSuppressionEnabled", "hiddenPageDOMTimerThrottlingEnabled"]
        guard keys.allSatisfy({ preferences.responds(to: NSSelectorFromString("_\($0)")) }) else {
            throw XCTSkip("This WebKit has no hidden page throttling preferences")
        }
        let throttled = { keys.map { preferences.value(forKey: $0) as? Bool } }
        XCTAssertEqual(throttled(), [true, true])

        tab.callControls.hasLiveConnection = true
        XCTAssertEqual(throttled(), [false, false], "a call left for another tab or app keeps its process and timers at full speed")

        tab.callControls = WKWebViewTab.CallControls()
        XCTAssertEqual(throttled(), [true, true])

        tab.isAgentControlled = true
        XCTAssertEqual(throttled(), [false, false], "what an agent measures in its hidden tab is not hidden-page throttling")

        tab.isAgentControlled = false
        XCTAssertEqual(throttled(), [true, true])
    }

    private func loadedTab(_ html: String, factory: WKEngineFactory? = nil) async throws -> WKWebViewTab {
        let tab = (factory ?? WKEngineFactory()).createTab(configuration: WKEngineFactory.Configuration())
        tab.wkWebView.loadHTMLString(html, baseURL: URL(string: "https://example.com/"))
        // The initial about:blank already reads complete, without the user scripts: wait for this page.
        let loaded = await pollUntil(timeout: 5) {
            let condition = "location.href === 'https://example.com/' && document.readyState === 'complete'"
            return ((try? await tab.wkWebView.evaluateJavaScript(condition)) as? Bool) == true
        }
        XCTAssertTrue(loaded)
        let hasSession = (try? await tab.wkWebView.evaluateJavaScript("'mediaSession' in navigator")) as? Bool ?? false
        if !hasSession {
            tab.teardown()
            throw XCTSkip("This WebKit has no Media Session API")
        }
        return tab
    }
}
