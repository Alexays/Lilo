import AppKit
import XCTest
@testable import Lilo

@MainActor
final class TabArchiveTests: XCTestCase {
    private var browserContext: TemporaryBrowserContext!
    private let hour: TimeInterval = 3600

    override func setUp() async throws {
        try await super.setUp()
        browserContext = try await TemporaryBrowserContext()
    }

    override func tearDown() {
        browserContext.tearDown()
        browserContext = nil
        super.tearDown()
    }

    private func makeWindow(isPrivate: Bool = false) throws -> (MainWindowController, Space) {
        let context = browserContext.context
        let profileId = try context.profileManager!.createProfile(name: "P").id
        let space = try context.spaceManager!.createSpace(name: "S", profileId: profileId, isPrivate: isPrivate)
        let window = makeTestWindow(context, showing: space.id)
        return (window, space)
    }

    private func openTab(_ window: MainWindowController, _ url: String, activate: Bool = false) throws -> Tab {
        try XCTUnwrap(window.createTabStateFirst(url: URL(string: url), activate: activate))
    }

    private func openTabIds(_ window: MainWindowController) -> Set<UUID> {
        Set(window.tabManager.openTabs.map(\.id))
    }

    private func unpinnedURLs(_ window: MainWindowController, _ space: Space) -> [String] {
        let roots = window.context.browserState.core(space.id)?.children(of: nil, inSpace: space.id) ?? []
        return roots.filter { $0.section == .unpinned }.compactMap { item in
            guard let tab = window.context.browserState.durableTab(for: item.itemId)?.tab, !tab.isClosed else { return nil }
            return tab.url?.absoluteString
        }
    }

    private func archivedURLs(_ window: MainWindowController, _ space: Space) -> [String] {
        let list = try? window.context.browserState.core(space.id)?.handle("archive.list", ["space": space.id.uuidString])
        let rows = list.flatMap { (try? JSONSerialization.jsonObject(with: $0)) as? [[String: Any]] } ?? []
        return rows.compactMap { ($0["tab"] as? [String: Any])?["url"] as? String }
    }

    func testAnUnpinnedTabLeftAloneLongerThanItsSpaceDelayIsArchived() throws {
        let (window, space) = try makeWindow()
        let active = try openTab(window, "https://active.example/", activate: true)
        let idle = try openTab(window, "https://idle.example/")

        window.context.archiveIdleTabs(now: Date().addingTimeInterval(11 * hour))
        XCTAssertTrue(openTabIds(window).contains(idle.id), "12 hours by default: not yet")

        window.context.archiveIdleTabs(now: Date().addingTimeInterval(13 * hour))
        XCTAssertFalse(openTabIds(window).contains(idle.id))
        XCTAssertTrue(openTabIds(window).contains(active.id), "the tab on screen stays")
        XCTAssertEqual(archivedURLs(window, space), ["https://idle.example/"])

        try window.context.spaceManager!.updateSpace(id: space.id) { $0.archiveAfterHours = 168 }
        let weekly = try openTab(window, "https://weekly.example/")
        window.context.archiveIdleTabs(now: Date().addingTimeInterval(13 * hour))
        XCTAssertTrue(openTabIds(window).contains(weekly.id), "the space's own delay applies")
        window.context.archiveIdleTabs(now: Date().addingTimeInterval(169 * hour))
        XCTAssertFalse(openTabIds(window).contains(weekly.id))
    }

    func testPinnedFolderedPlayingCallingAgentShownAndNeverTabsAreNotArchived() throws {
        let (window, space) = try makeWindow()
        _ = try openTab(window, "https://active.example/", activate: true)
        let pinned = try openTab(window, "https://pinned.example/")
        let grouped = try openTab(window, "https://grouped.example/")
        let groupedPeer = try openTab(window, "https://peer.example/")
        let playing = try openTab(window, "https://playing.example/")
        let calling = try openTab(window, "https://calling.example/")
        let driven = try openTab(window, "https://agent.example/")
        let shown = try openTab(window, "https://shown.example/")
        try window.applyBrowserCommand(.setPinned(spaceId: space.id, tabId: pinned.id, isPinned: true))
        window.receiveSidebarAction("commitSidebarDrop", try XCTUnwrap(BridgeMessage(dictionary: [
            "action": "commitSidebarDrop", "payload": ["type": "group", "sourceTabId": grouped.id.uuidString, "targetTabId": groupedPeer.id.uuidString]
        ])).json)
        window.tabManager.updateTab(id: playing.id) { $0.isAudioPlaying = true }
        window.tabManager.updateTab(id: calling.id) { $0.isMicrophoneActive = true }
        window.tabManager.updateTab(id: driven.id) { $0.isAgentControlled = true }
        window.context.browserState.displayedTabIds.insert(shown.id)
        let kept = [pinned, grouped, groupedPeer, playing, calling, driven, shown].map(\.id)

        window.context.archiveIdleTabs(now: Date().addingTimeInterval(30 * 24 * hour))
        XCTAssertTrue(Set(kept).isSubset(of: openTabIds(window)))
        XCTAssertTrue(archivedURLs(window, space).isEmpty)

        window.context.browserState.displayedTabIds.remove(shown.id)
        try window.context.spaceManager!.updateSpace(id: space.id) { $0.archiveAfterHours = 0 }
        window.context.archiveIdleTabs(now: Date().addingTimeInterval(30 * 24 * hour))
        XCTAssertTrue(openTabIds(window).contains(shown.id), "Never keeps every tab")
    }

    func testAPrivateSpaceArchivesTooButKeepsItsArchiveOffTheDisk() async throws {
        let (window, space) = try makeWindow(isPrivate: true)
        _ = try openTab(window, "https://active.example/", activate: true)
        let idle = try openTab(window, "https://secret.example/")

        window.context.archiveIdleTabs(now: Date().addingTimeInterval(13 * hour))

        XCTAssertFalse(openTabIds(window).contains(idle.id))
        XCTAssertEqual(archivedURLs(window, space), ["https://secret.example/"])
        let pool = try XCTUnwrap(window.profileContext?.pool)
        let log = (try? Data(contentsOf: URL(filePath: pool.path).deletingLastPathComponent().appending(path: "tabs.log"))) ?? Data()
        XCTAssertNil(log.range(of: Data("secret.example".utf8)), "a private space never reaches the log")
    }

    func testReopeningAnArchivedTabPutsItBackInTheUnpinnedListAndShowsIt() throws {
        let (window, space) = try makeWindow()
        _ = try openTab(window, "https://active.example/", activate: true)
        _ = try openTab(window, "https://idle.example/")
        let archived = window.context.archiveIdleTabs(now: Date().addingTimeInterval(13 * hour))
        XCTAssertEqual(archived.map(\.url?.absoluteString), ["https://idle.example/"])

        window.restoreArchivedTabs(archived.map(\.id))

        XCTAssertEqual(unpinnedURLs(window, space), ["https://active.example/", "https://idle.example/"])
        XCTAssertEqual(window.tabManager.activeTab?.url?.absoluteString, "https://idle.example/")
        XCTAssertTrue(archivedURLs(window, space).isEmpty)
    }

    func testClearArchivesTheUnpinnedTabsAndUndoPutsThemBackInOrder() throws {
        let (window, space) = try makeWindow()
        let events = BridgeEventRecorder(window.bridgeRouter)
        _ = try openTab(window, "https://a.example/", activate: true)
        _ = try openTab(window, "https://b.example/")
        _ = try openTab(window, "https://c.example/")
        let pinned = try openTab(window, "https://pinned.example/")
        try window.applyBrowserCommand(.setPinned(spaceId: space.id, tabId: pinned.id, isPinned: true))
        _ = try openTab(window, "https://d.example/")
        let ordered = ["https://a.example/", "https://b.example/", "https://c.example/", "https://d.example/"]
        XCTAssertEqual(unpinnedURLs(window, space), ordered)

        window.clearUnpinnedTabs(nil)

        XCTAssertEqual(unpinnedURLs(window, space), ["https://a.example/"], "the tab on screen stays")
        XCTAssertTrue(openTabIds(window).contains(pinned.id))
        let toast = try XCTUnwrap(events.data("tabClosedUndoable").last)
        let ids = try XCTUnwrap(toast["archivedIds"] as? [String])
        XCTAssertEqual(ids.count, 3)

        window.restoreArchivedTabs(ids.compactMap(UUID.init(uuidString:)))

        XCTAssertEqual(unpinnedURLs(window, space), ordered)
        XCTAssertEqual(window.tabManager.activeTab?.url?.absoluteString, "https://a.example/", "an undo shows nothing new")
        XCTAssertTrue(archivedURLs(window, space).isEmpty)
    }

    func testClearKeepsPlayingCallingAndAgentTabs() throws {
        let (window, space) = try makeWindow()
        _ = try openTab(window, "https://active.example/", activate: true)
        let playing = try openTab(window, "https://playing.example/")
        let calling = try openTab(window, "https://calling.example/")
        let driven = try openTab(window, "https://agent.example/")
        let idle = try openTab(window, "https://idle.example/")
        window.tabManager.updateTab(id: playing.id) { $0.isAudioPlaying = true }
        window.tabManager.updateTab(id: calling.id) { $0.isMicrophoneActive = true }
        window.tabManager.updateTab(id: driven.id) { $0.isAgentControlled = true }

        window.clearUnpinnedTabs(nil)

        XCTAssertEqual(unpinnedURLs(window, space), ["https://active.example/", "https://playing.example/", "https://calling.example/", "https://agent.example/"])
        XCTAssertFalse(openTabIds(window).contains(idle.id))
    }

    func testClearKeepsTheDockedTab() throws {
        let (window, space) = try makeWindow()
        let docked = try openTab(window, "https://call.example/", activate: true)
        let engine = try XCTUnwrap(window.tabManager.engineTab(for: docked.id))
        _ = try openTab(window, "https://active.example/", activate: true)
        window.tabDock.dock(engine, logicalSize: .zero, in: window.contentContainerView, above: nil, chromeView: window.chromeView)

        window.clearUnpinnedTabs(nil)

        XCTAssertEqual(unpinnedURLs(window, space), ["https://call.example/", "https://active.example/"])
    }

    func testTheArchiveFileMovesIntoItsProfilesCoreOnceThenGoes() throws {
        let (window, space) = try makeWindow()
        let file = URL(fileURLWithPath: window.context.appSupportDirectory).appendingPathComponent("ArchivedTabs.json")
        let elsewhere = UUID()
        func entry(_ spaceId: UUID, _ url: String) -> [String: Any] {
            ["id": UUID().uuidString, "spaceId": spaceId.uuidString, "url": url, "title": "T", "archivedAt": Date().timeIntervalSinceReferenceDate]
        }
        let mine = entry(space.id, "https://recent.example/")
        try JSONSerialization.data(withJSONObject: [mine, entry(elsewhere, "https://other.example/"), entry(UUID(), "https://gone.example/")])
            .write(to: file)
        let core = try XCTUnwrap(window.profileContext?.history)

        core.moveInArchive(from: file, spaces: [space.id], known: [space.id, elsewhere])

        XCTAssertEqual(archivedURLs(window, space), ["https://recent.example/"])
        let left = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: file)) as? [[String: Any]])
        XCTAssertEqual(left.compactMap { $0["url"] as? String }, ["https://other.example/"], "another profile's tabs wait for it")

        try JSONSerialization.data(withJSONObject: [mine]).write(to: file)
        core.moveInArchive(from: file, spaces: [space.id], known: [space.id, elsewhere])
        XCTAssertEqual(archivedURLs(window, space), ["https://recent.example/"], "a repeated move adds nothing")
        XCTAssertFalse(FileManager.default.fileExists(atPath: file.path), "the file goes once no tab is left")
    }

    func testTheArchiveDelayIsSavedWithTheSpace() async throws {
        let (window, space) = try makeWindow()
        let handler = SpaceBridgeHandler(spaceManager: window.context.spaceManager!, windowController: window)

        _ = await handler.handle(message: BridgeMessage(dictionary: [
            "action": "updateSpace", "payload": ["id": space.id.uuidString, "archiveAfterHours": 720]
        ])!)

        XCTAssertEqual(window.context.spaceManager!.space(with: space.id)?.archiveAfterHours, 720)
        let pool = window.context.dbManager!.globalPool
        let saved = await pollUntil(timeout: 5) {
            (try? pool.read { db in try Space.fetchOne(db, key: space.id.uuidString) })?.archiveAfterHours == 720
        }
        XCTAssertTrue(saved)
    }

    func testASpaceStartsFreshAfterAnAbsenceLongerThanItsDelayOrWhenSetTo() throws {
        let (window, space) = try makeWindow()
        let context = window.context

        XCTAssertFalse(context.startsFresh(space), "a first launch or a crash's relaunch picks up where it was")
        context.launchAbsence = 11 * hour
        XCTAssertFalse(context.startsFresh(space))
        context.launchAbsence = 13 * hour
        XCTAssertTrue(context.startsFresh(space))

        var keeping = space
        keeping.archiveAfterHours = 0
        XCTAssertFalse(context.startsFresh(keeping), "a Space that never archives never starts fresh on its own")

        context.launchAbsence = nil
        context.settingsStore!.set("emptyWindowOnLaunch", value: "true")
        XCTAssertTrue(context.startsFresh(keeping))
    }

    func testAFreshLaunchOpensOnNoTabAndOffersBackWhatItArchived() throws {
        let (window, space) = try makeWindow()
        let pinned = try openTab(window, "https://pinned.example/")
        try window.applyBrowserCommand(.setPinned(spaceId: space.id, tabId: pinned.id, isPinned: true))
        _ = try openTab(window, "https://active.example/", activate: true)
        let idle = try openTab(window, "https://idle.example/")
        window.context.launchAbsence = 13 * hour

        window.settleLaunchSpace(now: Date().addingTimeInterval(13 * hour))

        XCTAssertNil(window.tabManager.activeTabId)
        XCTAssertNil(window.context.browserState.core(space.id)?.activity(of: space.id, window: window.coreWindowNumber)?.active)
        XCTAssertFalse(unpinnedURLs(window, space).contains("https://idle.example/"))
        XCTAssertTrue(window.launchArchived.contains { $0.url?.absoluteString == "https://idle.example/" })
        XCTAssertFalse(openTabIds(window).contains(idle.id))
        XCTAssertTrue(openTabIds(window).contains(pinned.id))
    }

    func testALaunchThatDoesNotStartFreshKeepsItsTabButStillArchivesIdleOnes() throws {
        let (window, _) = try makeWindow()
        let active = try openTab(window, "https://active.example/", activate: true)
        let idle = try openTab(window, "https://idle.example/")
        window.context.launchAbsence = hour

        window.settleLaunchSpace(now: Date().addingTimeInterval(13 * hour))

        XCTAssertEqual(window.tabManager.activeTabId, active.id)
        XCTAssertEqual(window.launchArchived.map(\.url?.absoluteString), ["https://idle.example/"])
        XCTAssertFalse(openTabIds(window).contains(idle.id))
    }
}
