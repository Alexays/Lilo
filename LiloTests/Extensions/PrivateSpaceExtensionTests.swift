import XCTest
@testable import Lilo

/// Extensions stay out of private spaces unless the user allows one there, as Chrome's incognito.
@MainActor
final class PrivateSpaceExtensionTests: XCTestCase {
    private var browserContext: TemporaryBrowserContext!
    private var server: TinyHTTPServer!

    override func setUp() async throws {
        try await super.setUp()
        browserContext = try await TemporaryBrowserContext()
        server = try await TinyHTTPServer(index: "<title>Page</title><p>page</p>")
    }

    override func tearDown() {
        browserContext.tearDown()
        browserContext = nil
        server = nil
        super.tearDown()
    }

    /// An extension whose content script titles the page with whether it knows it is incognito.
    private func loadMarkingExtension(in registry: ProfileExtensionRegistry) async throws -> String {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("private-space-ext-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: folder) }
        let manifest: [String: Any] = [
            "manifest_version": 3, "name": "Marker", "version": "1.0", "host_permissions": ["<all_urls>"],
            "content_scripts": [["matches": ["http://127.0.0.1/*"], "js": ["content.js"]]]
        ]
        try JSONSerialization.data(withJSONObject: manifest).write(to: folder.appendingPathComponent("manifest.json"))
        try "document.title = 'injected:' + chrome.extension.inIncognitoContext"
            .write(to: folder.appendingPathComponent("content.js"), atomically: true, encoding: .utf8)
        try await registry.load(from: folder)
        return try XCTUnwrap(registry.loadedExtensions.first?.id)
    }

    /// Opens the page in a new private space and returns its tab.
    private func openPrivatePage(in window: MainWindowController) throws -> UUID {
        window.newPrivateSpace(nil)
        let tab = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "http://127.0.0.1:\(server.port)/")))
        XCTAssertNotNil(window.tabManager.stitchTabs.view(for: tab.id), "the private page runs on Stitch")
        return tab.id
    }

    func testAnExtensionNotAllowedInPrivateSpacesNeverSeesThem() async throws {
        let (window, registry) = try browserContext.makeExtensionWindow()
        _ = try await loadMarkingExtension(in: registry)

        let tab = try openPrivatePage(in: window)
        let loaded = await pollUntil { window.tabManager.tab(for: tab)?.title == "Page" }
        XCTAssertTrue(loaded, "the private page loads")
        try await Task.sleep(for: .milliseconds(500))

        XCTAssertEqual(window.tabManager.tab(for: tab)?.title, "Page", "no content script in a private page")
    }

}
