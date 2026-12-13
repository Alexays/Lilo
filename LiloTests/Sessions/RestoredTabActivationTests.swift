import XCTest
@testable import Lilo

/// The restored active tab's web view is built only once the chrome reports it applied its initial
/// state: built during the restore, its content process launch delays the chrome's first paint.
@MainActor
final class RestoredTabActivationTests: XCTestCase {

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

    private func makeRestoredController() throws -> (MainWindowController, UUID) {
        let windowController = MainWindowController(context: browserContext.context)
        // Startup is skipped under XCTest, so what showing a tab needs is wired by hand.
        windowController.contentContainerView = NSView(frame: NSRect(x: 0, y: 0, width: 200, height: 200))
        windowController.window?.contentView?.addSubview(windowController.contentContainerView)
        let spaceId = UUID()
        let tab = Tab(url: URL(string: "https://restored.example"), spaceId: spaceId)
        let state = try BrowserStateFixture(
            spaceId: spaceId,
            activeTabId: tab.id,
            tabs: [tab],
            folders: [],
            treeItems: [TabTreeItem(spaceId: spaceId, kind: .tab, itemId: tab.id, parentFolderId: nil, section: .unpinned, sortOrder: 0)]
        )
        windowController.tabManager.installSidebarForTests(state)
        windowController.tabManager.currentSpaceId = spaceId
        windowController.tabManager.activeTabId = tab.id
        return (windowController, tab.id)
    }

    func testARestoredStitchTabLoadsAtTheRestoreAndShowsWithTheChromesFirstPaint() async throws {
        let (windowController, tabId) = try makeRestoredController()
        let tabs = windowController.tabManager.stitchTabs
        defer { tabs.forget(tabId) }

        windowController.finishSessionRestore()

        let view = try XCTUnwrap(tabs.view(for: tabId), "the page starts beside the chrome and the extensions")
        XCTAssertEqual(view.url, URL(string: "https://restored.example"))
        XCTAssertTrue(view.isLoading)
        XCTAssertNil(view.superview ?? view.embedder, "shown only once the chrome painted")
        windowController.restoreExtensionsThenActiveTab()
        XCTAssertNotNil(view.superview ?? view.embedder, "the tab shows without waiting for the extensions")
    }
}
