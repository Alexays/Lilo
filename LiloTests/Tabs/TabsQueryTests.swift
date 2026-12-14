import AppKit
import XCTest
@testable import Lilo

@MainActor
final class TabsQueryTests: XCTestCase {
    private var tabManager: TabManager!
    private var spaceId: UUID!

    override func setUp() {
        super.setUp()
        let engineFactory = WKEngineFactory()
        tabManager = TabManager(engineFactory: engineFactory)
        spaceId = UUID()
        tabManager.currentSpaceId = spaceId
    }

    override func tearDown() {
        tabManager.stitchTabs.views.keys.forEach(tabManager.stitchTabs.forget)
        tabManager = nil
        spaceId = nil
        super.tearDown()
    }

    private func makeTab(
        url: URL? = nil,
        title: String? = nil,
        isPinned: Bool = false,
        isBookmarked: Bool = false,
        isClosed: Bool = false,
        groupId: UUID? = nil
    ) -> Tab {
        Tab(
            url: url,
            title: title ?? Tab.fallbackTitle(for: url),
            isPinned: isPinned,
            isBookmarked: isBookmarked,
            isClosed: isClosed,
            groupId: groupId,
            spaceId: spaceId
        )
    }

    private func installTabs(_ inputTabs: [Tab], activeTabId: UUID? = nil) {
        let treeItems = inputTabs.enumerated().compactMap { index, tab -> TabTreeItem? in
            guard !tab.isBookmarked, !tab.isClosed || tab.isPinned else { return nil }
            let section: TabTreeItem.Section = tab.isPinned ? .pinned : .unpinned
            return TabTreeItem(
                spaceId: spaceId,
                kind: .tab,
                itemId: tab.id,
                parentFolderId: tab.groupId,
                section: section,
                sortOrder: index
            )
        }
        let state = try! BrowserStateFixture(
            spaceId: spaceId,
            activeTabId: activeTabId,
            tabs: inputTabs,
            folders: [],
            treeItems: treeItems
        )
        tabManager.installSidebarForTests(state)
    }

    private func installRuntimeTabs(_ tabs: [Tab], activeTabId: UUID? = nil) {
        installTabs(tabs, activeTabId: activeTabId)
        if let activeTabId {
            tabManager.activateTabRuntime(id: activeTabId)
        }
    }

    private func makeRuntimeTab(url: URL? = nil, isPinned: Bool = false) -> Tab {
        tabManager.prepareTabRuntime(url: url, isPinned: isPinned)
    }

    private func makeServer() async throws -> TinyHTTPServer {
        XCTAssertTrue(StitchSessionRef.isAvailable, "the build ships the hosted library and its helper")
        return try await TinyHTTPServer { _ in ("200 OK", ["Content-Type: text/html"], Data("<title>Page</title>".utf8)) }
    }

    private func url(_ server: TinyHTTPServer, _ path: String) -> URL { URL(string: "http://127.0.0.1:\(server.port)\(path)")! }

    private func closeWithBrowserStateStore(_ tabId: UUID) throws {
        try tabManager.browserStateStore!.mutate(.closeTab(spaceId: spaceId, tabId: tabId))
    }

    func testTabQueriesReflectLiveDurableStore() throws {
        let otherSpaceId = UUID()
        let currentTab = makeTab(url: URL(string: "https://current.example"), title: "Current")
        let otherTab = Tab(url: URL(string: "https://other.example"), title: "Other", spaceId: otherSpaceId)
        let currentState = try BrowserStateFixture(
            spaceId: spaceId,
            activeTabId: currentTab.id,
            tabs: [currentTab],
            folders: [],
            treeItems: [
                TabTreeItem(spaceId: spaceId, kind: .tab, itemId: currentTab.id, parentFolderId: nil, section: .unpinned, sortOrder: 0)
            ]
        )
        let otherState = try BrowserStateFixture(
            spaceId: otherSpaceId,
            activeTabId: otherTab.id,
            tabs: [otherTab],
            folders: [],
            treeItems: [
                TabTreeItem(spaceId: otherSpaceId, kind: .tab, itemId: otherTab.id, parentFolderId: nil, section: .unpinned, sortOrder: 0)
            ]
        )
        tabManager.installSidebarForTests(currentState)
        tabManager.installSidebarForTests(otherState)

        let replacementOtherTab = Tab(url: URL(string: "https://replacement.example"), title: "Replacement", spaceId: otherSpaceId)
        let replacementOtherState = try BrowserStateFixture(
            spaceId: otherSpaceId,
            activeTabId: replacementOtherTab.id,
            tabs: [replacementOtherTab],
            folders: [],
            treeItems: [
                TabTreeItem(spaceId: otherSpaceId, kind: .tab, itemId: replacementOtherTab.id, parentFolderId: nil, section: .unpinned, sortOrder: 0)
            ]
        )
        tabManager.installSidebarForTests(replacementOtherState)

        // The runtime tab projection is a live view of the durable store: replacing the other
        // space's durable state (above) is reflected immediately, with no manual index rebuild.
        XCTAssertEqual(tabManager.currentTabs.map(\.id), [currentTab.id])
        XCTAssertEqual(Set(tabManager.allTabs.map(\.id)), [currentTab.id, replacementOtherTab.id])
        XCTAssertNil(tabManager.tab(for: otherTab.id))
        XCTAssertEqual(tabManager.tab(for: replacementOtherTab.id)?.id, replacementOtherTab.id)
        XCTAssertEqual(tabManager.tabIndex(for: currentTab.id), 0)
    }

    /// Chrome lists every tab, loaded or not: a restored tab has its extension tab before any engine, and its
    /// engine joins that same tab later.
    func testRestoredUnloadedTabIsListedToExtensions() throws {
        let windowAdapter = WindowExtensionAdapter(nsWindow: NSWindow())
        tabManager.windowAdapter = windowAdapter
        let active = makeRuntimeTab(url: URL(string: "https://example.com"))
        let unloaded = makeRuntimeTab(url: URL(string: "https://example.net"))
        installRuntimeTabs([active, unloaded], activeTabId: active.id)
        let snapshot = tabManager.parkCurrentSpaceRuntimeForSwitch()

        tabManager.restoreVisibleRuntime(snapshot.tabs, activeTabId: active.id)

        XCTAssertNil(tabManager.engineTab(for: unloaded.id))
        let adapter = try XCTUnwrap(tabManager.tabAdapter(for: unloaded.id))
        XCTAssertNil(adapter.engineTab)
        XCTAssertTrue(windowAdapter.extensionTabs.contains { $0 as AnyObject === adapter })

        tabManager.activateTabRuntime(id: unloaded.id)

        XCTAssertTrue(tabManager.tabAdapter(for: unloaded.id) === adapter)
        XCTAssertTrue(adapter.engineTab === tabManager.engineTab(for: unloaded.id))
    }

    func testRestoreTabsCreatesTheActivePage() async throws {
        let server = try await makeServer()
        let first = makeRuntimeTab(url: url(server, "/first"))
        let second = makeRuntimeTab(url: url(server, "/second"))
        installRuntimeTabs([first, second], activeTabId: first.id)
        let snapshot = tabManager.parkCurrentSpaceRuntimeForSwitch()

        tabManager.restoreVisibleRuntime(snapshot.tabs, activeTabId: first.id)

        XCTAssertEqual(tabManager.activeOpenTabId, first.id)
        XCTAssertNotNil(tabManager.stitchTabs.view(for: first.id))
    }

    func testRuntimeSnapshotDoesNotDetachTabsOrPages() async throws {
        let server = try await makeServer()
        let first = makeRuntimeTab(url: url(server, "/first"))
        let second = makeRuntimeTab(url: url(server, "/second"))
        installRuntimeTabs([first, second], activeTabId: first.id)
        let page = try XCTUnwrap(tabManager.stitchTabs.view(for: first.id))

        let snapshot = tabManager.runtimeSnapshot()

        XCTAssertEqual(snapshot.tabs.map(\.id), [first.id, second.id])
        XCTAssertEqual(snapshot.activeTabId, first.id)
        XCTAssertEqual(tabManager.currentTabs.map(\.id), [first.id, second.id])
        XCTAssertTrue(tabManager.stitchTabs.view(for: first.id) === page)
    }

    func testActivatingAColdTabMakesItsPageWithoutTabLifecycleState() async throws {
        let server = try await makeServer()
        let tab = makeTab(url: url(server, "/"))
        installTabs([tab])
        tabManager.restoreVisibleRuntime(tabManager.currentTabs, engines: [:], activeTabId: nil)

        tabManager.activateTabRuntime(id: tab.id)

        XCTAssertNotNil(tabManager.stitchTabs.view(for: tab.id))
        XCTAssertNil(tabManager.currentTabs.first(where: { $0.id == tab.id })?.bridgeData["lifecycleState"])
    }

    func testDetachTabForTransferKeepsTheCarriedEnginesRuntimeState() throws {
        let tab = makeRuntimeTab(url: URL(string: "https://example.com"))
        installTabs([tab], activeTabId: tab.id)
        tabManager.mutateTab(id: tab.id) { $0.isAudioPlaying = true }

        _ = try XCTUnwrap(tabManager.detachTabForTransfer(id: tab.id))

        XCTAssertEqual(tabManager.tab(for: tab.id)?.isAudioPlaying, true)
    }

    func testRestoreVisibleRuntimeReplacesSavedInteractionStates() throws {
        let staleTab = makeRuntimeTab(url: URL(string: "https://stale.example"))
        let restoredTab = makeRuntimeTab(url: URL(string: "https://restored.example"))
        installTabs([staleTab, restoredTab], activeTabId: staleTab.id)
        tabManager.restoreVisibleRuntime(
            [staleTab],
            savedInteractionStates: [staleTab.id: "stale-state"],
            activeTabId: staleTab.id,
            activateRestoredTab: false
        )

        tabManager.restoreVisibleRuntime(
            [restoredTab],
            savedInteractionStates: [restoredTab.id: "restored-state"],
            activeTabId: restoredTab.id,
            activateRestoredTab: false
        )

        XCTAssertNil(tabManager.engineHost.consumeSavedInteractionState(for: staleTab.id))
        XCTAssertEqual(tabManager.engineHost.consumeSavedInteractionState(for: restoredTab.id) as? String, "restored-state")
    }

    func testCurrentSpaceAccessorsIgnoreTabsFromOtherSpaces() throws {
        let currentSpaceId = UUID()
        let otherSpaceId = UUID()
        let currentTabId = UUID()
        let otherTabId = UUID()
        let currentState = try BrowserStateFixture(
            spaceId: currentSpaceId,
            activeTabId: currentTabId,
            tabs: [
                Tab(id: currentTabId, url: URL(string: "https://current.example"), title: "Current", spaceId: currentSpaceId)
            ],
            folders: [],
            treeItems: [
                TabTreeItem(spaceId: currentSpaceId, kind: .tab, itemId: currentTabId, parentFolderId: nil, section: .unpinned, sortOrder: 0)
            ]
        )
        let otherState = try BrowserStateFixture(
            spaceId: otherSpaceId,
            activeTabId: otherTabId,
            tabs: [
                Tab(id: otherTabId, url: URL(string: "https://other.example"), title: "Other", spaceId: otherSpaceId)
            ],
            folders: [],
            treeItems: [
                TabTreeItem(spaceId: otherSpaceId, kind: .tab, itemId: otherTabId, parentFolderId: nil, section: .unpinned, sortOrder: 0)
            ]
        )

        tabManager.currentSpaceId = currentSpaceId
        tabManager.installSidebarForTests(currentState)
        tabManager.installSidebarForTests(otherState)
        tabManager.activeTabId = otherTabId

        XCTAssertEqual(tabManager.currentTabs.map(\.id), [currentTabId])
        XCTAssertEqual(tabManager.openTabs.map(\.id), [currentTabId])
        XCTAssertNil(tabManager.activeTab)
    }

    func testClosingPinnedTabRestoresHomeURLAndColor() throws {
        let homeURL = URL(string: "https://example.com")!
        let currentURL = URL(string: "https://example.org/news")!
        let homeTitle = "Example Home"
        let currentTitle = "News"
        var tab = makeTab(url: currentURL)
        tab.isPinned = true
        tab.title = currentTitle
        tab.faviconDominantColor = "#222222"
        tab.homeURL = homeURL
        tab.homeTitle = homeTitle
        tab.homeFaviconDominantColor = "#111111"
        installTabs([tab])

        try closeWithBrowserStateStore(tab.id)

        let closedTab = tabManager.currentTabs.first { $0.id == tab.id }
        XCTAssertNotNil(closedTab)
        XCTAssertEqual(closedTab?.url, homeURL)
        XCTAssertEqual(closedTab?.title, homeTitle)
        XCTAssertEqual(closedTab?.faviconDominantColor, "#111111")
        XCTAssertTrue(closedTab?.isClosed ?? false)
    }

    func testClosingBookmarkedTabRestoresHomeURLAndColor() throws {
        let homeURL = URL(string: "https://example.com/docs")!
        let currentURL = URL(string: "https://example.net")!
        let homeTitle = "Docs Home"
        let currentTitle = "Repository"
        var tab = makeTab(url: currentURL)
        tab.isBookmarked = true
        tab.title = currentTitle
        tab.faviconDominantColor = "#FAFAFA"
        tab.homeURL = homeURL
        tab.homeTitle = homeTitle
        tab.homeFaviconDominantColor = "#0A0A0A"
        installTabs([tab])

        try closeWithBrowserStateStore(tab.id)

        let closedTab = tabManager.currentTabs.first { $0.id == tab.id }
        XCTAssertNotNil(closedTab)
        XCTAssertEqual(closedTab?.url, homeURL)
        XCTAssertEqual(closedTab?.title, homeTitle)
        XCTAssertEqual(closedTab?.faviconDominantColor, "#0A0A0A")
        XCTAssertTrue(closedTab?.isClosed ?? false)
    }

    func testClosingPinnedTabRestoresHomeMetadataFromSameHostDifferentPath() throws {
        let homeURL = URL(string: "https://example.com")!
        let currentURL = URL(string: "https://example.com/news")!
        var tab = makeTab(url: currentURL)
        tab.isPinned = true
        tab.title = "Example News"
        tab.faviconDominantColor = "#EFEFEF"
        tab.homeURL = homeURL
        tab.homeTitle = "Example Home"
        tab.homeFaviconDominantColor = "#101010"
        installTabs([tab])

        try closeWithBrowserStateStore(tab.id)

        let closedTab = tabManager.currentTabs.first { $0.id == tab.id }
        XCTAssertNotNil(closedTab)
        XCTAssertEqual(closedTab?.url, homeURL)
        XCTAssertEqual(closedTab?.title, "Example Home")
        XCTAssertEqual(closedTab?.faviconDominantColor, "#101010")
    }

    func testMatchesHomeURLDoesNotMatchDifferentPathOnSameHost() {
        let tab = Tab(url: URL(string: "https://example.com")!, homeURL: URL(string: "https://example.com")!)
        XCTAssertFalse(tab.matchesHomeURL(URL(string: "https://example.com/news")!))
    }

    func testMatchesHomeURLMatchesEquivalentRootURLs() {
        let tab = Tab(url: URL(string: "https://example.com")!, homeURL: URL(string: "https://example.com")!)
        XCTAssertTrue(tab.matchesHomeURL(URL(string: "https://example.com/")!))
    }
}
