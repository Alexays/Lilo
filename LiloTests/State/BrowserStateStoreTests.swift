import XCTest
@testable import Lilo

/// The store runs each command in the space's lilo-core and applies what it changed; the model's own rules are lilo-core's tests.
@MainActor
final class BrowserStateStoreTests: XCTestCase {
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

    private func makeWindow() throws -> (MainWindowController, Space) {
        let context = browserContext.context
        let profileId = try context.profileManager!.createProfile(name: "P").id
        let space = try context.spaceManager!.createSpace(name: "S", profileId: profileId)
        return (makeTestWindow(context, showing: space.id), space)
    }

    func testACommandLandsInTheSpaceAndSelectsItsTabInTheWindowThatRanIt() throws {
        let (window, space) = try makeWindow()
        let tab = Tab(url: URL(string: "https://a.example/"), title: "A")

        try window.applyBrowserCommand(.createTab(spaceId: space.id, tab: tab, activate: true))

        XCTAssertTrue(window.context.browserState.tabs(inSpace: space.id).contains { $0.id == tab.id })
        XCTAssertEqual(window.tabManager.activeTabId, tab.id)
        XCTAssertEqual(window.context.browserState.sidebar(of: space.id, window: window.coreWindowNumber)?.active, tab.id)
    }

    func testTheWindowShowingTheSpaceHearsItsSidebarPatch() throws {
        let (window, space) = try makeWindow()
        let recorder = BridgeEventRecorder(window.bridgeRouter)
        let tab = Tab(url: URL(string: "https://a.example/"), title: "A")

        try window.applyBrowserCommand(.createTab(spaceId: space.id, tab: tab, activate: false))

        let patches = recorder.events.filter { $0.name == "browserStatePatch" }.map(\.data)
        XCTAssertTrue(patches.contains { ($0["changedSpaceId"] as? String) == space.id.uuidString })
    }

    func testATabGoneForGoodTakesItsRuntimeAlong() throws {
        let (window, space) = try makeWindow()
        let store = window.context.browserState
        let tab = Tab(url: URL(string: "https://a.example/"), title: "A")
        try window.applyBrowserCommand(.createTab(spaceId: space.id, tab: tab, activate: false))
        var loading = try XCTUnwrap(window.tabManager.tab(for: tab.id))
        loading.isLoading = true
        store.runtimeOverlay.setRuntimeState(from: loading)

        try window.applyBrowserCommand(.closeTab(spaceId: space.id, tabId: tab.id))

        XCTAssertNil(store.durableTab(for: tab.id))
        XCTAssertFalse(store.runtimeOverlay.applied(to: Tab(id: tab.id)).isLoading)
    }

    func testATabMovesToASpaceOfAnotherProfile() throws {
        let (window, space) = try makeWindow()
        let context = browserContext.context
        let otherProfileId = try context.profileManager!.createProfile(name: "Q").id
        let target = try context.spaceManager!.createSpace(name: "T", profileId: otherProfileId)
        let tab = Tab(url: URL(string: "https://a.example/"), title: "A")
        try window.applyBrowserCommand(.createTab(spaceId: space.id, tab: tab, activate: false))

        try context.browserState.mutate(
            .moveTabToSpace(tabId: tab.id, sourceSpaceId: space.id, targetSpaceId: target.id, allowsPinnedTabs: true),
            window: window.coreWindowNumber
        )

        XCTAssertFalse(context.browserState.tabs(inSpace: space.id).contains { $0.id == tab.id })
        XCTAssertEqual(context.browserState.tabs(inSpace: target.id).map(\.url), [tab.url])
        XCTAssertEqual(context.browserState.owningSpaceId(forTab: tab.id), target.id)
    }

    func testAFolderCommandBumpsTheSpaceStructureVersion() throws {
        let (window, space) = try makeWindow()
        let store = window.context.browserState
        let before = store.structureVersion(of: space.id)

        try window.applyBrowserCommand(.createFolder(spaceId: space.id, folder: TabFolder(spaceId: space.id, name: "F", color: "#5865f2"),
                                                     section: .unpinned))

        XCTAssertGreaterThan(store.structureVersion(of: space.id), before)
        XCTAssertEqual(store.sidebar(of: space.id)?.projection.folders.map(\.name), ["F"])
    }
}
