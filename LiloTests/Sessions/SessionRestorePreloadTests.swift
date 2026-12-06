import AppKit
import XCTest
@testable import Lilo

@MainActor
final class SessionRestorePreloadTests: XCTestCase {

    private func snapshot(
        spaces: [Space],
        lastActiveProfileId: UUID?,
        storedSpaceIdsByProfile: [UUID: [String: UUID]] = [:]
    ) -> BrowserContext.StartupSnapshot {
        BrowserContext.StartupSnapshot(
            profiles: [],
            spaces: spaces,
            lastActiveProfileId: lastActiveProfileId,
            storedSpaceIdsByProfile: storedSpaceIdsByProfile,
            windowBackgroundColor: nil
        )
    }

    private func storedTab(id: UUID, url: String, title: String) -> StoredTab {
        StoredTab(
            id: id, url: url, title: title,
            faviconDataURL: nil, faviconDominantColor: nil,
            isPinned: false, isBookmarked: false, isClosed: false,
            homeURL: nil, homeTitle: nil,
            homeFaviconDataURL: nil, homeFaviconDominantColor: nil
        )
    }

    func testStartupNonCriticalUICoordinatorDefersUntilNavigationStarts() {
        let coordinator = MainWindowController.StartupNonCriticalUICoordinator()
        var didRun = false

        coordinator.enqueue { didRun = true }
        XCTAssertFalse(didRun)

        coordinator.markNavigationStarted()
        XCTAssertTrue(didRun)
    }

    func testStartupNonCriticalUICoordinatorRunsImmediatelyAfterNavigationStarts() {
        let coordinator = MainWindowController.StartupNonCriticalUICoordinator()
        coordinator.markNavigationStarted()

        var didRun = false
        coordinator.enqueue { didRun = true }
        XCTAssertTrue(didRun)
    }

    // MARK: - predictedInitialSpace (pure mirror of resolveInitialSpace)

    func testPredictedInitialSpacePrefersLastActiveSpace() {
        let profileId = UUID()
        let a = Space(name: "A", profileId: profileId)
        let b = Space(name: "B", profileId: profileId)
        let s = snapshot(
            spaces: [a, b],
            lastActiveProfileId: profileId,
            storedSpaceIdsByProfile: [profileId: ["lastActiveSpaceId": b.id]]
        )

        XCTAssertEqual(MainWindowController.predictedInitialSpace(from: s)?.id, b.id)
    }

    func testPredictedInitialSpaceFallsBackToNonPrivatePersistentSpace() {
        let profileId = UUID()
        let a = Space(name: "A", profileId: profileId)
        let b = Space(name: "B", profileId: profileId)
        // lastActiveSpaceId points at a space that no longer exists.
        let s = snapshot(
            spaces: [a, b],
            lastActiveProfileId: profileId,
            storedSpaceIdsByProfile: [profileId: [
                "lastActiveSpaceId": UUID(),
                "lastPersistentSpaceId": b.id
            ]]
        )

        XCTAssertEqual(MainWindowController.predictedInitialSpace(from: s)?.id, b.id)
    }

    func testPredictedInitialSpaceFallsBackToFirstProfileSpace() {
        let profileId = UUID()
        let other = Space(name: "Other", profileId: UUID())
        let mine = Space(name: "Mine", profileId: profileId)
        let s = snapshot(spaces: [other, mine], lastActiveProfileId: profileId)

        XCTAssertEqual(MainWindowController.predictedInitialSpace(from: s)?.id, mine.id)
    }

    func testPredictedInitialSpaceIsNilWithoutSpaces() {
        XCTAssertNil(MainWindowController.predictedInitialSpace(
            from: snapshot(spaces: [], lastActiveProfileId: UUID())
        ))
    }

    // MARK: - One-shot consumption

    func testRestoredSpaceSnapshotConsumesMatchingPreload() {
        let controller = MainWindowController()
        let space = Space(name: "S", profileId: UUID())
        let tabId = UUID()
        let tabState = SpaceTabState(
            activeTabId: tabId,
            activationHistory: [],
            tree: StoredSidebarTree(
                pinned: [],
                unpinned: [.tab(storedTab(id: tabId, url: "https://example.com", title: "Example"))],
                bookmarked: []
            )
        )
        controller.preloadedSpaceRestoreState = MainWindowController.PreloadedSpaceRestoreState(
            profileId: space.profileId,
            spaceId: space.id,
            tabState: tabState,
            interactionStates: [:]
        )

        let restored = controller.restoredSpaceSnapshot(for: space)

        XCTAssertEqual(restored.spaceTab.state.activeTabId, tabId)
        XCTAssertNil(controller.preloadedSpaceRestoreState, "the preload must be one-shot")
    }

    func testAFreshStartReopensPinnedAndBookmarkedTabsOnTheirHomePage() {
        let space = Space(name: "S", profileId: UUID())
        var pinned = storedTab(id: UUID(), url: "https://example.com/inbox/thread", title: "Thread")
        pinned.isPinned = true
        pinned.homeURL = "https://example.com/inbox"
        var bookmarked = storedTab(id: UUID(), url: "https://example.org/docs/page", title: "Page")
        bookmarked.isBookmarked = true
        bookmarked.homeURL = "https://example.org/docs"
        let open = storedTab(id: UUID(), url: "https://example.net/article", title: "Article")
        let tabState = SpaceTabState(
            activeTabId: open.id,
            activationHistory: [],
            tree: StoredSidebarTree(pinned: [.tab(pinned)], unpinned: [.tab(open)], bookmarked: [.tab(bookmarked)])
        )
        func restoredStateIds(absence: TimeInterval) -> Set<UUID> {
            let controller = MainWindowController()
            controller.context.launchAbsence = absence
            controller.preloadedSpaceRestoreState = MainWindowController.PreloadedSpaceRestoreState(
                profileId: space.profileId,
                spaceId: space.id,
                tabState: tabState,
                interactionStates: [pinned.id: Data([1]), bookmarked.id: Data([2]), open.id: Data([3])]
            )
            return Set(controller.restoredSpaceSnapshot(for: space).interactionStates.keys)
        }

        XCTAssertEqual(restoredStateIds(absence: 3600), [pinned.id, bookmarked.id, open.id], "a short absence keeps every page")
        XCTAssertEqual(restoredStateIds(absence: 13 * 3600), [open.id])
    }

    /// Blobs carry no favicons: a restored tab and its home page take their site's stored icon, each port apart, a
    /// blob's own color kept; a private space never takes its profile's icons, and frees its own once deleted.
    func testRestoredTabsTakeTheirSitesStoredFavicons() async throws {
        let browserContext = try await TemporaryBrowserContext()
        defer { browserContext.tearDown() }
        let context = browserContext.context
        let profileId = try context.profileManager!.createProfile(name: "P").id
        let space = try context.spaceManager!.createSpace(name: "S", profileId: profileId)
        let store = try context.profileContexts.context(for: profileId).history
        store.putFavicon(url: "https://example.com/", partition: nil, dataURL: "data:image/png;base64,QUJD", color: "#112233", iconURL: nil)
        store.putFavicon(url: "http://localhost:8080/", partition: nil, dataURL: "data:image/png;base64,REVG", color: nil, iconURL: nil)
        var page = storedTab(id: UUID(), url: "https://Example.com/page", title: "Page")
        page.faviconDominantColor = "#FF0000"
        var home = storedTab(id: UUID(), url: "http://localhost:15672/", title: "Other port")
        home.homeURL = "http://localhost:8080/"
        let tabState = SpaceTabState(activeTabId: page.id, activationHistory: [],
                                     tree: StoredSidebarTree(pinned: [], unpinned: [.tab(page), .tab(home)], bookmarked: []))
        func restoredTabs(of space: Space) -> [UUID: Tab] {
            let controller = MainWindowController(context: context)
            controller.preloadedSpaceRestoreState = MainWindowController.PreloadedSpaceRestoreState(
                profileId: space.profileId, spaceId: space.id, tabState: tabState, interactionStates: [:]
            )
            let spaceTab = controller.restoredSpaceSnapshot(for: space).spaceTab
            return Dictionary(uniqueKeysWithValues: [page.id, home.id].compactMap { spaceTab.tab(id: $0).map { ($0.id, $0) } })
        }

        let tabs = restoredTabs(of: space)
        XCTAssertEqual(tabs[page.id]?.faviconDataURL, "data:image/png;base64,QUJD")
        XCTAssertEqual(tabs[page.id]?.faviconDominantColor, "#FF0000")
        XCTAssertNil(tabs[home.id]?.faviconDataURL)
        XCTAssertEqual(tabs[home.id]?.homeFaviconDataURL, "data:image/png;base64,REVG")
        let privateSpace = try context.spaceManager!.createSpace(name: "Private", profileId: profileId, isPrivate: true)
        XCTAssertNil(restoredTabs(of: privateSpace)[page.id]?.faviconDataURL)

        let privateStore = try XCTUnwrap(context.faviconStore(for: privateSpace.dataStoreId))
        privateStore.core.putFavicon(url: "https://example.net/", partition: privateStore.partition, dataURL: "data:image/png;base64,QUJD",
                                     color: nil, iconURL: nil)
        XCTAssertFalse(store.favicons(of: ["https://example.net/"], partition: privateStore.partition).isEmpty)
        try context.spaceManager!.deleteSpace(id: privateSpace.id)
        XCTAssertTrue(store.favicons(of: ["https://example.net/"], partition: privateStore.partition).isEmpty,
                      "a closed private space frees its icons")
    }

    func testPreloadIsClearedEvenWhenTheSpaceDoesNotMatch() {
        let controller = MainWindowController()
        controller.preloadedSpaceRestoreState = MainWindowController.PreloadedSpaceRestoreState(
            profileId: UUID(),
            spaceId: UUID(),
            tabState: SpaceTabState(activeTabId: nil, activationHistory: [], tree: .empty),
            interactionStates: [:]
        )

        let unrelated = Space(name: "Unrelated", profileId: UUID())
        XCTAssertNil(controller.takePreloadedSpaceRestoreState(matching: unrelated))
        XCTAssertNil(controller.preloadedSpaceRestoreState,
                     "a stale boot preload must never survive past the first restore attempt")
    }

    // MARK: - Hidden spaces and interaction states, through a bootstrapped context

    private func makeWindow(_ browserContext: TemporaryBrowserContext) -> MainWindowController {
        let window = MainWindowController(context: browserContext.context)
        window.contentContainerView = NSView(frame: NSRect(x: 0, y: 0, width: 800, height: 600))
        return window
    }

    func testFinishedRestorePreloadsHiddenSpacesIntoTheSnapshotCache() async throws {
        let browserContext = try await TemporaryBrowserContext()
        defer { browserContext.tearDown() }
        let context = browserContext.context
        let profileId = try context.profileManager!.createProfile(name: "P").id
        let shown = try context.spaceManager!.createSpace(name: "Shown", profileId: profileId)
        let hidden = try context.spaceManager!.createSpace(name: "Hidden", profileId: profileId)
        let tabId = UUID()
        let pool = try context.dbManager!.pool(for: profileId)
        try SpaceTabStateStore(dbPool: pool).saveMany([(spaceId: hidden.id, state: SpaceTabState(
            activeTabId: tabId,
            activationHistory: [],
            tree: StoredSidebarTree(
                pinned: [],
                unpinned: [.tab(storedTab(id: tabId, url: "https://hidden.example/", title: "Hidden"))],
                bookmarked: []
            )
        ))])
        let window = makeWindow(browserContext)
        window.switchToSpace(shown.id)
        XCTAssertNil(context.browserState.space(id: hidden.id))

        window.finishSessionRestore()

        // The preload waits 3 s, then reads at background priority, which a busy machine starves for seconds more.
        await pollUntil(timeout: 30) { context.browserState.space(id: hidden.id) != nil }
        let snapshot = try XCTUnwrap(context.browserState.space(id: hidden.id), "the hidden space is preloaded once launch settles")
        XCTAssertEqual(snapshot.spaceTab.tab(id: tabId)?.url?.absoluteString, "https://hidden.example/")
        XCTAssertEqual(snapshot.spaceTab.state.activeTabId, tabId)
    }

    func testTheLaunchSweepDropsOnlyTheStateOfSpacesThatAreGone() async throws {
        let browserContext = try await TemporaryBrowserContext()
        defer { browserContext.tearDown() }
        let context = browserContext.context
        let profileId = try context.profileManager!.createProfile(name: "P").id
        let kept = try context.spaceManager!.createSpace(name: "Kept", profileId: profileId)
        let gone = UUID()
        let pool = try context.dbManager!.pool(for: profileId)
        let store = SpaceTabStateStore(dbPool: pool)
        let empty = SpaceTabState(activeTabId: nil, activationHistory: [], tree: .empty)
        try store.saveMany([(spaceId: kept.id, state: empty), (spaceId: gone, state: empty)])

        context.deleteOrphanedSpaceStates(inProfile: profileId)
        try await pool.write { _ in }

        XCTAssertNil(try store.load(spaceId: gone))
        XCTAssertNotNil(try store.load(spaceId: kept.id))
    }

    func testSpaceSwitchHoldsInteractionStatesUntilTheAppResignsActive() async throws {
        let browserContext = try await TemporaryBrowserContext()
        defer { browserContext.tearDown() }
        let context = browserContext.context
        let profileId = try context.profileManager!.createProfile(name: "P").id
        let left = try context.spaceManager!.createSpace(name: "Left", profileId: profileId)
        let next = try context.spaceManager!.createSpace(name: "Next", profileId: profileId)
        let pool = try context.dbManager!.pool(for: profileId)
        let store = InteractionStateStore(dbPool: pool)
        let window = makeWindow(browserContext)
        window.switchToSpace(left.id)
        let stashedTabId = UUID()
        window.tabManager.engineHost.saveInteractionState("stashed-state" as NSString, for: stashedTabId)

        window.switchToSpace(next.id)
        // The writer queue is serial, so this empty write lands after any write the switch queued.
        try await pool.write { _ in }
        XCTAssertNil(try store.load(spaceId: left.id)[stashedTabId], "a space switch holds its capture in memory")

        NotificationCenter.default.post(name: NSApplication.didResignActiveNotification, object: NSApplication.shared)
        await pollUntil {
            _ = try? await pool.write { _ in }
            return (try? store.load(spaceId: left.id)[stashedTabId]) != nil
        }

        let data = try XCTUnwrap(try store.load(spaceId: left.id)[stashedTabId], "resigning active writes the held capture")
        XCTAssertEqual(InteractionStateCodec.decode(data) as? String, "stashed-state")
    }

    func testRestoreAfterAnUncleanShutdownReportsTheCrashRecovery() async throws {
        let browserContext = try await TemporaryBrowserContext()
        defer { browserContext.tearDown() }
        let context = browserContext.context
        let profileId = try context.profileManager!.createProfile(name: "P").id
        _ = try context.spaceManager!.createSpace(name: "S", profileId: profileId)
        context.settingsStore!.sessionCleanShutdown = false
        let window = makeWindow(browserContext)
        let recorder = BridgeEventRecorder(window.bridgeRouter)

        await window.restoreSession()

        XCTAssertNotNil(window.tabManager.currentSpaceId, "the restore succeeds")
        // The bridge ships at the end of the main-queue turn, which an async test reaches only by suspending.
        let reported = await pollUntil { recorder.events.contains { $0.name == "crashRecoveryDetected" } }
        XCTAssertTrue(reported)
    }

    func testAClosedPinnedTerminalKeepsNoScreen() async throws {
        let browserContext = try await TemporaryBrowserContext()
        defer { browserContext.tearDown() }
        let context = browserContext.context
        let profileId = try context.profileManager!.createProfile(name: "P").id
        let space = try context.spaceManager!.createSpace(name: "S", profileId: profileId)
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent("lilo-snapshots-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let window = makeWindow(browserContext)
        window.switchToSpace(space.id)
        let host = window.tabManager.terminalHost
        host.snapshotDirectory = directory
        let terminal = try XCTUnwrap(window.createTerminalTab(activate: false, cwd: "/tmp"))
        _ = try XCTUnwrap(host.ensureView(for: terminal))
        try window.applyBrowserCommand(.setPinned(spaceId: space.id, tabId: terminal.id, isPinned: true))

        XCTAssertFalse(window.recordClosedTabForRestore(id: terminal.id))
        host.forget(terminal.id)
        // A quit's save waits for the queued ones.
        host.saveSnapshots(visible: true)

        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: directory.path), [])
    }
}
