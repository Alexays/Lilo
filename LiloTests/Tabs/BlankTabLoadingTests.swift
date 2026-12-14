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

    /// What the interface was told of each tab, in order: the fields of every tab update and upsert.
    private func shownTabs(_ chrome: ChromeEventTap) -> [[String: Any]] {
        chrome.events.flatMap { $0["operations"] as? [[String: Any]] ?? [] }.flatMap { operation in
            [operation["tab"] as? [String: Any]].compactMap { $0 } + (operation["upsertTabs"] as? [[String: Any]] ?? [])
        }
    }

    /// A tab whose engine goes while it loads stops loading in the interface too, or its row would spin forever.
    func testDiscardingALoadingTabTellsTheInterfaceItStopped() throws {
        let window = try makeWindow()
        let chrome = try ChromeEventTap(window: window.coreWindowNumber)
        var shownLoading: [String: Bool] {
            var shown: [String: Bool] = [:]
            for tab in shownTabs(chrome) {
                if let id = tab["id"] as? String, let loading = tab["isLoading"] as? Bool { shown[id] = loading }
            }
            return shown
        }
        window.createTabStateFirst(url: nil)
        let tab = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "http://127.0.0.1:9/"), activate: false))
        XCTAssertTrue(try isLoading(window, tab.id))
        let first = shownTabs(chrome).lazy.compactMap { $0["id"] as? String == tab.id.uuidString ? $0["isLoading"] as? Bool : nil }.first
        XCTAssertEqual(first, true, "the interface shows the tab loading from the ask, before the engine starts it")

        // In the turn that started the load: the engine goes before it could report an end.
        window.tabManager.discardEngines([tab.id])
        let deadline = Date().addingTimeInterval(2)
        while shownLoading[tab.id.uuidString] != false, Date() < deadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        }

        XCTAssertFalse(try isLoading(window, tab.id))
        XCTAssertEqual(shownLoading[tab.id.uuidString], false, "the interface still shows the discarded tab loading")
    }

    /// A tab whose page the engine cannot make shows the error page for its URL, not a blank one.
    func testATabWhosePageCannotBeMadeShowsTheErrorPage() throws {
        let window = try makeWindow()
        let chrome = try ChromeEventTap(window: window.coreWindowNumber)
        let url = "data:text/html,unhosted"
        let tab = try XCTUnwrap(window.createTabStateFirst(url: URL(string: url)))
        var failure: [String: Any]? {
            shownTabs(chrome).last { $0["id"] as? String == tab.id.uuidString && $0["hasNavigationError"] as? Bool == true }
        }
        let deadline = Date().addingTimeInterval(2)
        while failure == nil, Date() < deadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        }
        XCTAssertEqual(failure?["hasNavigationError"] as? Bool, true)
        XCTAssertEqual(failure?["isLoading"] as? Bool, false)
        XCTAssertEqual(failure?["navigationErrorURL"] as? String, url)
        XCTAssertFalse(try isLoading(window, tab.id))
    }
}
