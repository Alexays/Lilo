import XCTest
@testable import Lilo

/// A pinned tab's own name, set from the chrome's rename editor, and the cue of a saved tab away from its home page.
@MainActor
final class TabRenameTests: XCTestCase {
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

    private func makePinnedTab(home: URL? = URL(string: "https://mail.example/inbox")) throws -> (MainWindowController, TabBridgeHandler, UUID, Tab) {
        let context = browserContext.context
        let profileId = try context.profileManager!.createProfile(name: "P").id
        let space = try context.spaceManager!.createSpace(name: "S", profileId: profileId)
        let window = makeTestWindow(context, showing: space.id)
        let handler = TabBridgeHandler(tabManager: window.tabManager, windowController: window, stateCommandHandler: window.applyBrowserCommand)
        let tab = Tab(url: home, title: "Inbox (3)", isPinned: true, homeURL: home, homeTitle: "Inbox (3)")
        try window.applyBrowserCommand(.createTab(spaceId: space.id, tab: tab, activate: false))
        return (window, handler, profileId, tab)
    }

    /// Serves each path as a page titled with it.
    private func makeServer() async throws -> TinyHTTPServer {
        try await TinyHTTPServer { request in
            let path = request.split(separator: " ").dropFirst().first.map(String.init) ?? ""
            return ("200 OK", ["Content-Type: text/html"], Data("<title>\(path)</title>".utf8))
        }
    }

    private func url(_ server: TinyHTTPServer, _ path: String) -> URL { URL(string: "http://127.0.0.1:\(server.port)\(path)")! }

    /// Posts a chrome message as the window routes it: one the handler takes there, any other to lilo-core.
    private func send(_ window: MainWindowController, _ handler: TabBridgeHandler, _ action: String, _ payload: [String: Any]) async throws {
        let message = try XCTUnwrap(BridgeMessage(dictionary: ["action": action, "payload": payload]))
        guard handler.handledActions.contains(action) else { return window.receiveSidebarAction(action, message.json) }
        _ = await handler.handle(message: message)
    }

    func testANameOutlivesTitleChangesNavigationsAndARelaunch() async throws {
        let (window, handler, profileId, tab) = try makePinnedTab()

        try await send(window, handler, "renameTab", ["id": tab.id.uuidString, "title": "  Mail  "])
        window.updateRuntimeTab(id: tab.id) { $0.title = "Inbox (4)" }
        window.updateRuntimeTab(id: tab.id) {
            $0.url = URL(string: "https://docs.other.example/file")
            $0.title = "A shared file"
        }

        let renamed = try XCTUnwrap(window.tabManager.tab(for: tab.id))
        XCTAssertEqual(renamed.customTitle, "Mail")
        XCTAssertEqual(renamed.title, "A shared file", "the window title, history and extensions keep the page title")
        XCTAssertEqual(renamed.homeURL?.absoluteString, "https://mail.example/inbox", "renaming leaves the home page alone")
        XCTAssertEqual(renamed.bridgeData["customTitle"] as? String, "Mail")
        XCTAssertEqual(renamed.bridgeData["homeTitle"] as? String, "Inbox (3)", "away from home, the row shows the slash")

        let spaceId = try XCTUnwrap(renamed.spaceId)
        XCTAssertEqual(window.context.browserState.durableTab(for: tab.id)?.tab.customTitle, "Mail", "lilo-core keeps the name")
    }

    func testAnEmptyNameGivesThePageTitleBack() async throws {
        let (window, handler, _, tab) = try makePinnedTab()
        try await send(window, handler, "renameTab", ["id": tab.id.uuidString, "title": "Mail"])

        try await send(window, handler, "renameTab", ["id": tab.id.uuidString, "title": " "])

        let named = try XCTUnwrap(window.tabManager.tab(for: tab.id))
        XCTAssertNil(named.customTitle)
        XCTAssertEqual(named.bridgeData["customTitle"] as? String, "")
        XCTAssertEqual(named.title, "Inbox (3)")
    }

    func testOnlySavedTabsTakeAName() async throws {
        let (window, handler, _, tab) = try makePinnedTab()
        let spaceId = try XCTUnwrap(window.tabManager.currentSpaceId)
        let plain = Tab(url: URL(string: "https://plain.example/"), title: "Plain")
        try window.applyBrowserCommand(.createTab(spaceId: spaceId, tab: plain, activate: false))
        try await send(window, handler, "renameTab", ["id": plain.id.uuidString, "title": "Nope"])
        XCTAssertNil(window.tabManager.tab(for: plain.id)?.customTitle)

        try await send(window, handler, "renameTab", ["id": tab.id.uuidString, "title": "Mail"])
        try window.applyBrowserCommand(.setPinned(spaceId: spaceId, tabId: tab.id, isPinned: false))
        XCTAssertNil(window.tabManager.tab(for: tab.id)?.customTitle, "an unpinned tab has no rename entry to change it back")
    }

    func testSetAsPinnedPageMovesHomeAndTheSlashGoes() throws {
        let (window, _, _, tab) = try makePinnedTab()
        let spaceId = try XCTUnwrap(window.tabManager.currentSpaceId)
        window.updateRuntimeTab(id: tab.id) {
            $0.url = URL(string: "https://mail.example/sent")
            $0.title = "Sent"
        }
        XCTAssertEqual(window.tabManager.tab(for: tab.id)?.bridgeData["homeTitle"] as? String, "Inbox (3)")

        try window.applyBrowserCommand(.setTabHomeURL(spaceId: spaceId, tabId: tab.id, url: URL(string: "https://mail.example/sent")))

        let moved = try XCTUnwrap(window.tabManager.tab(for: tab.id))
        XCTAssertEqual(moved.homeURL?.absoluteString, "https://mail.example/sent")
        XCTAssertEqual(moved.bridgeData["homeTitle"] as? String, "")
    }

    func testReturningHomeLoadsTheHomePage() async throws {
        let server = try await makeServer()
        let (window, handler, _, tab) = try makePinnedTab(home: url(server, "/inbox"))
        window.updateRuntimeTab(id: tab.id) { $0.url = url(server, "/other") }

        try await send(window, handler, "returnTabHome", ["id": tab.id.uuidString])

        let view = try XCTUnwrap(window.tabManager.stitchTabs.view(for: tab.id), "the home page loads in the tab")
        let loaded = await pollUntil(timeout: 10) { view.url?.path == "/inbox" && view.title == "/inbox" }
        XCTAssertTrue(loaded)
        window.updateRuntimeTab(id: tab.id) { $0.url = tab.homeURL }
        XCTAssertEqual(window.tabManager.tab(for: tab.id)?.bridgeData["homeTitle"] as? String, "", "back home, the slash goes")
    }

    func testATypedHomeURLTakesATabAtHomeThereWithoutThePreviousTitle() async throws {
        let server = try await makeServer()
        let (window, handler, _, tab) = try makePinnedTab(home: url(server, "/inbox"))
        let week = url(server, "/week")

        try await send(window, handler, "setTabHomeURL", ["id": tab.id.uuidString, "url": week.absoluteString])

        let moved = try XCTUnwrap(window.tabManager.tab(for: tab.id))
        XCTAssertEqual(moved.homeURL, week)
        XCTAssertNil(moved.homeTitle, "the inbox's title does not name the calendar")
        let view = try XCTUnwrap(window.tabManager.stitchTabs.view(for: tab.id), "the tab follows its home")
        let loaded = await pollUntil(timeout: 10) { view.url?.path == "/week" && view.title == "/week" }
        XCTAssertTrue(loaded)
    }

    func testATypedHomeURLLeavesATabAwayFromHomeOnItsPage() async throws {
        let (window, handler, _, tab) = try makePinnedTab()
        window.updateRuntimeTab(id: tab.id) { $0.url = URL(string: "https://other.example/") }

        try await send(window, handler, "setTabHomeURL", ["id": tab.id.uuidString, "url": "https://calendar.example/week"])

        XCTAssertEqual(window.tabManager.tab(for: tab.id)?.homeURL?.absoluteString, "https://calendar.example/week")
        XCTAssertNil(window.tabManager.stitchTabs.view(for: tab.id), "nothing loads")
    }

    func testAHomeURLMustBeAWebOrFileAddress() async throws {
        let (window, handler, _, tab) = try makePinnedTab()

        try await send(window, handler, "setTabHomeURL", ["id": tab.id.uuidString, "url": "javascript:alert(1)"])

        XCTAssertEqual(window.tabManager.tab(for: tab.id)?.homeURL, tab.homeURL)
    }
}
