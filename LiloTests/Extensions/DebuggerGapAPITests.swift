import WebKit
import XCTest
@testable import Lilo

/// chrome.debugger's restrictions on the pages an extension may attach to, as Chrome's.
@MainActor
final class DebuggerGapAPITests: XCTestCase {
    private var registry: ProfileExtensionRegistry!
    private var extensionId: String!
    private var directory: URL!

    override func setUp() async throws {
        try await super.setUp()
        directory = FileManager.default.temporaryDirectory.appendingPathComponent("debugger-gap-\(UUID().uuidString)", isDirectory: true)
        let folder = directory.appendingPathComponent("extension", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let manifest: [String: Any] = ["manifest_version": 3, "name": "Debugger", "version": "1.0", "permissions": ["debugger"]]
        try JSONSerialization.data(withJSONObject: manifest).write(to: folder.appendingPathComponent("manifest.json"))
        registry = try makeTestExtensionRegistry(in: directory)
        try await registry.load(from: folder)
        extensionId = try XCTUnwrap(registry.loadedExtensions.first?.id)
    }

    override func tearDown() async throws {
        registry?.teardown()
        registry = nil
        try? FileManager.default.removeItem(at: directory)
        try await super.tearDown()
    }

    func testRestrictedPagesFollowChrome() throws {
        let context = try XCTUnwrap(registry.context(for: extensionId))
        let restriction = { (url: String) in DebuggerBridgeHandler.restriction(of: URL(string: url), for: context) }
        XCTAssertNil(restriction("https://example.com/"))
        XCTAssertNil(restriction("about:blank"))
        XCTAssertEqual(restriction("https://chromewebstore.google.com/detail/x"), "The extensions gallery cannot be scripted.")
        XCTAssertEqual(restriction("lilo-chrome://ui/index.html"), "Cannot access a chrome:// URL")
        XCTAssertEqual(restriction("chrome-extension://other/page.html"), "Cannot access a chrome-extension:// URL of different extension")
        XCTAssertNil(restriction(context.baseURL.appendingPathComponent("page.html").absoluteString))
        XCTAssertEqual(restriction("file:///tmp/a.html"), "Cannot attach to this target.")
    }
}
