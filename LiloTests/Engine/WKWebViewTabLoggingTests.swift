import WebKit
import XCTest
@testable import Lilo

/// Private browsing leaves no line in the navigation log, whose hosts are private data anyway.
@MainActor
final class WKWebViewTabLoggingTests: XCTestCase {
    func testPrivateBrowsingLeavesNoNavigationLine() async throws {
        let server = try await TinyHTTPServer(index: "<p>visited</p>")
        let url = try XCTUnwrap(URL(string: "http://127.0.0.1:\(server.port)/"))
        let factory = WKEngineFactory()
        let log = try LogStream(category: "navigation")
        _ = try await log.mark()

        let tab = factory.createTab(configuration: .init(dataStore: factory.createDataStore(persistent: false, identifier: nil)))
        tab.loadURL(url)
        _ = await pollUntil { tab.wkWebView.url != nil && !tab.wkWebView.isLoading }
        tab.teardown()
        let visited = try await log.mark()

        XCTAssertFalse(visited.contains("host="), "private browsing logs no navigation")
    }
}
