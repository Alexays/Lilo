import AppKit
import XCTest
@testable import Lilo

/// A tab reports loading only while its web view loads: a blank tab never does.
@MainActor
final class BlankTabLoadingTests: XCTestCase {
    private var browserContext: TemporaryBrowserContext!

    override func setUp() async throws {
        try await super.setUp()
        browserContext = try await TemporaryBrowserContext()
    }

    override func tearDown() {
        browserContext.tearDown()
        browserContext = nil
        super.tearDown()
    }

    private func makeWindow() throws -> MainWindowController {
        let context = browserContext.context
        let profileId = try context.profileManager!.createProfile(name: "P").id
        let space = try context.spaceManager!.createSpace(name: "S", profileId: profileId, isPrivate: false)
        let window = makeTestWindow(context, showing: space.id)
        return window
    }

    private func isLoading(_ window: MainWindowController, _ id: UUID) throws -> Bool {
        _ = try XCTUnwrap(window.tabManager.tab(for: id))
        return window.tabManager.stitchTabs.view(for: id)?.isLoading ?? false
    }

    func testANewBlankTabIsNotLoading() throws {
        let window = try makeWindow()
        let tab = try XCTUnwrap(window.createTabStateFirst(url: nil))

        XCTAssertFalse(tab.isLoading)
        XCTAssertFalse(try isLoading(window, tab.id))
    }

    func testAFailedNavigationLeavesTheTabNotLoading() throws {
        let window = try makeWindow()
        let tab = try XCTUnwrap(window.createTabStateFirst(url: nil))
        // The discard port on the loopback refuses the connection at once.
        window.tabManager.load(try XCTUnwrap(URL(string: "http://127.0.0.1:9/")), inTab: tab.id)
        XCTAssertTrue(try isLoading(window, tab.id))

        let deadline = Date().addingTimeInterval(10)
        while try isLoading(window, tab.id), Date() < deadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        }

        XCTAssertFalse(try isLoading(window, tab.id))
    }

    /// A tab whose engine goes while it loads stops loading in the interface too, or its row would spin forever.
    func testDiscardingALoadingTabTellsTheInterfaceItStopped() throws {
        let window = try makeWindow()
        let chrome = try ChromeEventTap(window: window.coreWindowNumber)
        var shownLoading: [String: Bool] {
            var shown: [String: Bool] = [:]
            for operation in chrome.events.flatMap({ $0["operations"] as? [[String: Any]] ?? [] }) {
                for tab in [operation["tab"] as? [String: Any]].compactMap({ $0 }) + (operation["upsertTabs"] as? [[String: Any]] ?? []) {
                    if let id = tab["id"] as? String, let loading = tab["isLoading"] as? Bool { shown[id] = loading }
                }
            }
            return shown
        }
        window.createTabStateFirst(url: nil)
        let tab = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "http://127.0.0.1:9/"), activate: false))
        XCTAssertTrue(try isLoading(window, tab.id))

        // In the turn that started the load: the engine goes before it could report an end.
        window.tabManager.discardEngines([tab.id])
        let deadline = Date().addingTimeInterval(2)
        while shownLoading[tab.id.uuidString] != false, Date() < deadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        }

        XCTAssertFalse(try isLoading(window, tab.id))
        XCTAssertEqual(shownLoading[tab.id.uuidString], false, "the interface still shows the discarded tab loading")
    }
}
