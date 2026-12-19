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
        XCTAssertEqual(window.context.browserState.core(space.id)?.activity(of: space.id, window: window.coreWindowNumber)?.active, tab.id)
    }

    func testTheWindowShowingTheSpaceHearsItsSidebarPatch() throws {
        let (window, space) = try makeWindow()
        let chrome = try ChromeEventTap(window: window.coreWindowNumber)
        let tab = Tab(url: URL(string: "https://a.example/"), title: "A")

        try window.applyBrowserCommand(.createTab(spaceId: space.id, tab: tab, activate: false))

        let patches = chrome.events.filter { $0["event"] as? String == "browserStatePatch" }
        XCTAssertTrue(patches.contains { ($0["changedSpaceId"] as? String) == space.id.uuidString })
    }

    func testAHiddenChromeSkipsSidebarEventsAndGetsTheWholeStateOnceShown() throws {
        let (window, space) = try makeWindow()
        let chrome = try ChromeEventTap(window: window.coreWindowNumber)
        window.emitSpaceBrowserChange(spaceId: space.id)
        window.bridgeRouter.isHidden = true
        try window.applyBrowserCommand(.createTab(spaceId: space.id, tab: Tab(url: URL(string: "https://a.example/")), activate: false))
        XCTAssertEqual(chrome.events.map { $0["event"] as? String }, ["browserStateChanged"], "a hidden chrome posts nothing")

        window.bridgeRouter.isHidden = false
        window.bridgeRouter.isHidden = true
        window.bridgeRouter.isHidden = false
        let events = chrome.events
        XCTAssertEqual(events.map { $0["event"] as? String }, ["browserStateChanged", "browserStateChanged"], "once")
        XCTAssertEqual(events.map { $0["stateSeq"] as? Int }, [1, 2], "numbered without a gap")
    }

    func testATabGoneForGoodTakesItsRuntimeAlong() throws {
        let (window, space) = try makeWindow()
        let store = window.context.browserState
        let tab = Tab(url: URL(string: "https://a.example/"), title: "A")
        try window.applyBrowserCommand(.createTab(spaceId: space.id, tab: tab, activate: false))
        var playing = try XCTUnwrap(window.tabManager.tab(for: tab.id))
        playing.isAudioPlaying = true
        store.runtimeOverlay.setRuntimeState(from: playing)

        try window.applyBrowserCommand(.closeTab(spaceId: space.id, tabId: tab.id))

        XCTAssertNil(store.durableTab(for: tab.id))
        XCTAssertFalse(store.runtimeOverlay.applied(to: Tab(id: tab.id)).isAudioPlaying)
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

    func testEachTabResolvesInTheProfileHoldingItNow() throws {
        let (window, space) = try makeWindow()
        let context = browserContext.context
        let store = context.browserState
        let otherProfileId = try context.profileManager!.createProfile(name: "Q").id
        let target = try context.spaceManager!.createSpace(name: "T", profileId: otherProfileId)
        let other = makeTestWindow(context, showing: target.id)
        let staying = Tab(url: URL(string: "https://a.example/"), title: "A")
        let moving = Tab(url: URL(string: "https://b.example/"), title: "B")
        try window.applyBrowserCommand(.createTab(spaceId: space.id, tab: staying, activate: false))
        try window.applyBrowserCommand(.createTab(spaceId: space.id, tab: moving, activate: false))
        XCTAssertEqual(store.durableTab(for: staying.id)?.spaceId, space.id)
        XCTAssertEqual(store.owningSpaceId(forTab: moving.id), space.id)
        let allTabIdsFullScan = { Set(store.cores().flatMap { $0.tabs(inSpace: nil) }.map(\.id)) }
        XCTAssertEqual(store.allTabIds(), allTabIdsFullScan())

        // Into the space the other window shows, of the other profile: the target adopts it before the source lets it go.
        try store.mutate(.moveTabToSpace(tabId: moving.id, sourceSpaceId: space.id, targetSpaceId: target.id, allowsPinnedTabs: true),
                         window: other.coreWindowNumber)
        XCTAssertEqual(store.durableTab(for: moving.id)?.spaceId, target.id)
        XCTAssertEqual(store.durableTab(for: moving.id)?.tab.title, "B")
        XCTAssertEqual(store.allTabIds(), allTabIdsFullScan())
        other.tabManager.activateTabRuntime(id: moving.id)
        XCTAssertEqual(other.tabManager.activeTabId, moving.id)
        XCTAssertEqual(other.tabManager.activeOpenTabId, moving.id, "read from the profile now holding it")

        // And back: the source's release after the adopt must not drop the tab from the profile now holding it.
        try store.mutate(.moveTabToSpace(tabId: moving.id, sourceSpaceId: target.id, targetSpaceId: space.id, allowsPinnedTabs: true),
                         window: window.coreWindowNumber)
        XCTAssertEqual(store.owningSpaceId(forTab: moving.id), space.id)
        XCTAssertNil(other.tabManager.activeOpenTabId, "the tab left the space this window shows")

        try window.applyBrowserCommand(.closeTab(spaceId: space.id, tabId: staying.id))
        XCTAssertNil(store.durableTab(for: staying.id))
        XCTAssertNil(store.owningSpaceId(forTab: staying.id))
        XCTAssertEqual(store.owningSpaceId(forTab: moving.id), space.id)
        XCTAssertEqual(store.allTabIds(), allTabIdsFullScan())

        // A context built again reads its core's tabs.
        try store.mutate(.moveTabToSpace(tabId: moving.id, sourceSpaceId: space.id, targetSpaceId: target.id, allowsPinnedTabs: true),
                         window: other.coreWindowNumber)
        context.profileContexts.removeContext(for: otherProfileId)
        XCTAssertNil(store.durableTab(for: moving.id))
        XCTAssertEqual(store.allTabIds(), allTabIdsFullScan())
        _ = try context.profileContexts.context(for: otherProfileId)
        XCTAssertEqual(store.durableTab(for: moving.id)?.spaceId, target.id)
        XCTAssertEqual(store.allTabIds(), allTabIdsFullScan())
    }

    func testAFolderCommandBumpsTheSpaceStructureVersion() throws {
        let (window, space) = try makeWindow()
        let store = window.context.browserState
        let before = store.structureVersion(of: space.id)

        try window.applyBrowserCommand(.createFolder(spaceId: space.id, folder: TabFolder(spaceId: space.id, name: "F", color: "#5865f2"),
                                                     section: .unpinned))

        XCTAssertGreaterThan(store.structureVersion(of: space.id), before)
        XCTAssertEqual(store.folders(of: space.id).map(\.name), ["F"])
    }

    func testUpdateRuntimeStateUpdatesOverlayWithoutTouchingCore() throws {
        let (window, space) = try makeWindow()
        let store = window.context.browserState
        let tab = Tab(url: URL(string: "https://a.example/"), title: "A")
        try window.applyBrowserCommand(.createTab(spaceId: space.id, tab: tab, activate: true))
        let chrome = try ChromeEventTap(window: window.coreWindowNumber)
        let core = try XCTUnwrap(store.core(space.id))
        let generationBefore = core.generation

        let changed = try XCTUnwrap(store.updateRuntimeState(id: tab.id) {
            $0.isAudioPlaying = true
            $0.isNotSecure = true
            $0.hasBlockedPopup = true
            $0.project = "lilo"
        })
        XCTAssertFalse(changed.old.isAudioPlaying)
        XCTAssertTrue(changed.new.isAudioPlaying)
        XCTAssertTrue(changed.new.isNotSecure)
        XCTAssertTrue(changed.new.hasBlockedPopup)
        XCTAssertEqual(core.generation, generationBefore, "runtime-only update must not write to durable store")
        let patches = chrome.tabUpdates.filter { $0.tab["id"] as? String == tab.id.uuidString }
        XCTAssertEqual(patches.count, 1)
        XCTAssertEqual(Set(patches[0].tab.keys), ["id", "isAudioPlaying", "isNotSecure", "hasBlockedPopup", "project"])
        XCTAssertEqual(patches[0].tab["isAudioPlaying"] as? Bool, true)
        XCTAssertEqual(patches[0].tab["project"] as? String, "lilo")

        let projected = try XCTUnwrap(window.tabManager.tab(for: tab.id))
        XCTAssertTrue(projected.isAudioPlaying)
        XCTAssertTrue(projected.isNotSecure)
        XCTAssertTrue(projected.hasBlockedPopup)
        XCTAssertEqual(projected.title, "A")

        let unchanged = try XCTUnwrap(store.updateRuntimeState(id: tab.id) { $0.isAudioPlaying = true })
        XCTAssertEqual(unchanged.old, unchanged.new)
        XCTAssertEqual(chrome.tabUpdates.filter { $0.tab["id"] as? String == tab.id.uuidString }.count, 1, "no-op emits nothing")
        XCTAssertNil(store.updateRuntimeState(id: UUID()) { $0.isMuted = true })
    }

    func testTabsLifecycleEvaluatesTimestampsGracePeriodsAndPermissionsInCoreWithoutDiskWrites() throws {
        let (window, space) = try makeWindow()
        let store = window.context.browserState
        let core = try XCTUnwrap(store.core(space.id))
        let now = Date(timeIntervalSince1970: 1_700_000_100)

        let mutedAudio = Tab(url: URL(string: "https://media.example/"), title: "Media")
        let notifiedPinned = Tab(url: URL(string: "https://chat.example/"), title: "Chat", isPinned: true)
        let expiredCapture = Tab(url: URL(string: "https://meet.example/"), title: "Meet")
        try window.applyBrowserCommand(.createTab(spaceId: space.id, tab: mutedAudio, activate: false))
        try window.applyBrowserCommand(.createTab(spaceId: space.id, tab: notifiedPinned, activate: false))
        try window.applyBrowserCommand(.createTab(spaceId: space.id, tab: expiredCapture, activate: false))
        core.setPermission(origin: "https://chat.example", type: "notifications", granted: true)

        let generationBefore = core.generation
        _ = store.updateRuntimeState(id: mutedAudio.id) {
            $0.isAudioPlaying = true
            $0.isMuted = true
            $0.lastActiveAt = now.addingTimeInterval(-50)
        }
        _ = store.updateRuntimeState(id: expiredCapture.id) {
            $0.lastCaptureStoppedAt = now.addingTimeInterval(-45)
        }
        XCTAssertEqual(core.generation, generationBefore, "lifecycle timestamps stay in memory")

        let evaluated = try XCTUnwrap(core.tabsLifecycle(
            inSpaces: [space.id],
            only: [mutedAudio.id, notifiedPinned.id, expiredCapture.id],
            now: now
        )[space.id])
        let byId = Dictionary(uniqueKeysWithValues: evaluated.tabs.map { ($0.id, $0) })

        let media = try XCTUnwrap(byId[mutedAudio.id])
        XCTAssertFalse(media.freezeProtected)
        XCTAssertTrue(media.discardProtected)
        XCTAssertTrue(media.idleDiscardProtected)
        XCTAssertEqual(media.lastActiveDate?.timeIntervalSince1970 ?? 0, now.addingTimeInterval(-50).timeIntervalSince1970, accuracy: 0.01)

        let chat = try XCTUnwrap(byId[notifiedPinned.id])
        XCTAssertTrue(chat.isPinned)
        XCTAssertFalse(chat.freezeProtected)
        XCTAssertTrue(chat.idleDiscardProtected)
        XCTAssertTrue(chat.allowsNotifications)

        let meet = try XCTUnwrap(byId[expiredCapture.id])
        XCTAssertFalse(meet.freezeProtected)
        XCTAssertFalse(meet.discardProtected)
    }

    func testSpaceManagerReflectsDirectAppStoreMutationsViaSpacesVersion() throws {
        let context = browserContext.context
        let profileId = try XCTUnwrap(context.profileManager).createProfile(name: "P").id
        let manager = try XCTUnwrap(context.spaceManager)
        let store = try XCTUnwrap(context.appStore)

        let first = try manager.createSpace(name: "First", icon: "🌐", profileId: profileId)
        let second = try manager.createSpace(name: "Second", icon: "💼", profileId: profileId)
        XCTAssertEqual(manager.spaces.map(\.id), [first.id, second.id])

        // Mutate directly in AppStore (bypassing SpaceManager) — spacesVersion bump refreshes SpaceManager automatically.
        let versionBefore = store.spacesVersion
        _ = try store.handle("updateSpace", ["id": first.id.uuidString, "name": "Renamed", "icon": "🚀"])
        XCTAssertGreaterThan(store.spacesVersion, versionBefore)
        XCTAssertEqual(manager.space(with: first.id)?.name, "Renamed")
        XCTAssertEqual(manager.space(with: first.id)?.icon, "🚀")

        _ = try store.handle("moveSpace", ["id": second.id.uuidString, "toIndex": 0])
        XCTAssertEqual(manager.spaces.map(\.id), [second.id, first.id])
    }
}
