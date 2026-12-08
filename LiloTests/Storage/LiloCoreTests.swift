import XCTest
import GRDB
import os
@testable import Lilo

/// The profile's history through its one entry point, lilo-core: lilo-store's own tests cover the queries in depth.
final class LiloCoreTests: XCTestCase {
    private var database: TemporaryProfileDatabase!
    private var store: LiloCore!

    override func setUpWithError() throws {
        database = try TemporaryProfileDatabase()
        store = try database.history()
    }

    override func tearDownWithError() throws {
        store = nil
        database.tearDown()
        database = nil
    }

    func testScheduledVisitsLandInOrderAndCountEachVisit() throws {
        let url = "https://example.com/a"
        store.scheduleRecordVisit(url: url, title: "First Title")
        store.scheduleRecordVisit(url: url, title: "")
        store.scheduleRecordVisit(url: url, title: "Second Title", openedFrom: "project · main")
        store.flushPendingWrites()

        let entry = try XCTUnwrap(try store.entry(forURL: url))
        XCTAssertEqual(entry.visitCount, 3)
        XCTAssertEqual(entry.title, "Second Title", "an empty title keeps the last one")
        XCTAssertEqual(entry.openedFrom, "project · main")
        XCTAssertNil(try store.entry(forURL: "https://example.com/never-visited"))
    }

    func testAVisitScheduledByAReleasedStoreStillLands() throws {
        let url = "https://example.com/released"
        store.scheduleRecordVisit(url: url, title: "Released")
        weak var released = store
        store = nil
        // The queued write holds the store: it closes once the visit is written.
        let deadline = Date().addingTimeInterval(5)
        while released != nil, Date() < deadline { Thread.sleep(forTimeInterval: 0.01) }
        store = try database.history()
        XCTAssertEqual(try store.entry(forURL: url)?.visitCount, 1)
    }

    func testATitleUpdateRenamesThePageWithoutCountingAVisit() throws {
        let url = "https://example.com/app"
        store.scheduleRecordVisit(url: url, title: "")
        store.scheduleUpdateTitle(url: url, title: "Written")
        store.scheduleUpdateTitle(url: "https://example.com/never-visited", title: "Nothing")
        store.flushPendingWrites()

        XCTAssertEqual(try store.entry(forURL: url).map { [$0.title, String($0.visitCount)] }, ["Written", "1"])
        XCTAssertNil(try store.entry(forURL: "https://example.com/never-visited"))
    }

    func testSearchMatchesEveryTermAsAPrefixAndRanksByFrecency() throws {
        let now = Date()
        try store.importVisits([
            ImportedVisit(url: "https://old.example/", title: "Frecency old", visitCount: 20, lastVisitedAt: now.addingTimeInterval(-90 * 86_400)),
            ImportedVisit(url: "https://recent.example/", title: "Frecency recent", visitCount: 3, lastVisitedAt: now),
            ImportedVisit(url: "https://example.com/hello", title: "say \"hi\" world", visitCount: 1, lastVisitedAt: now)
        ])

        XCTAssertEqual(try store.search(query: "frecency", limit: 10).map(\.url), ["https://recent.example/", "https://old.example/"])
        XCTAssertEqual(try store.search(query: "say \"hi\" wor", limit: 10).map(\.url), ["https://example.com/hello"])
        XCTAssertTrue(try store.search(query: "%%", limit: 10).isEmpty)
    }

    /// Extensions hear of every visit, with the page's own id and visit count, and of every removal, whoever made it.
    func testEveryWrittenVisitAndRemovalReachesTheObserver() throws {
        let changes = OSAllocatedUnfairLock<[[String: Any]]>(initialState: [])
        store.onChange = { change in
            let object = try? JSONSerialization.jsonObject(with: change) as? [String: Any]
            changes.withLock { $0.append(object ?? [:]) }
        }
        let url = "https://example.com/seen"

        store.scheduleRecordVisit(url: url, title: "Seen")
        try store.recordVisit(url: url, title: "Seen")
        try store.deleteURL("https://example.com/never-visited")
        try store.deleteURL(url)
        try store.clearAll()

        let recorded = changes.withLock { $0 }
        let visited = recorded.compactMap { $0["visited"] as? [String: Any] }
        let removed = recorded.compactMap { $0["removed"] as? [String: Any] }
        XCTAssertEqual(recorded.count, 4)
        XCTAssertEqual(visited.map { $0["visitCount"] as? Int }, [1, 2])
        XCTAssertEqual(Set(visited.map { $0["id"] as? String }).count, 1, "a page keeps its id across visits")
        XCTAssertEqual(removed.map { $0["allHistory"] as? Bool }, [false, true])
        XCTAssertEqual(removed.first?["urls"] as? [String], [url])
    }

    func testDeletingSinceADateKeepsAPageWithItsOlderVisit() throws {
        let now = Date()
        let url = "https://example.com/a"
        try store.importVisits([ImportedVisit(url: url, title: "", visitCount: 1, lastVisitedAt: now.addingTimeInterval(-5 * 3_600))])
        try store.recordVisit(url: url, title: "")
        try store.recordVisit(url: "https://example.com/new", title: "")

        try store.deleteEntries(since: now.addingTimeInterval(-3_600))

        XCTAssertNil(try store.entry(forURL: "https://example.com/new"))
        let kept = try XCTUnwrap(try store.entry(forURL: url))
        XCTAssertEqual(kept.lastVisitedAt.timeIntervalSince1970, now.addingTimeInterval(-5 * 3_600).timeIntervalSince1970, accuracy: 0.001)
    }

    func testAMessageThatFailsThrowsItsError() {
        XCTAssertThrowsError(try store.handle("noSuchAction")) { error in
            XCTAssertEqual(error.localizedDescription, "unknown action noSuchAction")
        }
        XCTAssertThrowsError(try store.handle(Data("{".utf8)))
    }

    /// An open moves the database's history in, each page with its visits, then drops the tables; a failed drop leaves them
    /// for the next open, which adds no visit twice.
    func testTheMoveDropsTheDatabaseHistoryOnlyOnceTheStoreHoldsIt() throws {
        let legacy = try TemporaryProfileDatabase()
        addTeardownBlock { legacy.tearDown() }
        var moved: LiloCore? = try legacy.history()
        moved = nil
        XCTAssertTrue(try legacy.pool.read { try $0.tableExists("history") }, "empty tables stay untouched")
        let visited = Date(timeIntervalSince1970: 1_700_000_000)
        try legacy.pool.write { db in
            let id = UUID()
            try db.execute(sql: """
                INSERT INTO history (id, url, title, visitCount, lastVisitedAt, openedFrom, host) VALUES (?, ?, ?, ?, ?, ?, ?)
                """, arguments: [id, "https://example.com/moved", "Moved", 7, visited, "project · main", "example.com"])
            for hours in [0.0, 30] {
                try db.execute(sql: "INSERT INTO historyVisit (pageId, visitedAt, openedFrom) VALUES (?, ?, ?)",
                               arguments: [id, visited.addingTimeInterval(-hours * 3_600), hours == 0 ? "project · main" : nil])
            }
        }
        var readOnly = Configuration()
        readOnly.readonly = true
        let unwritable = try DatabasePool(path: legacy.pool.path, configuration: readOnly)
        moved = try LiloCore(directory: URL(filePath: legacy.pool.path + ".history"), legacy: unwritable)
        try unwritable.close()
        XCTAssertEqual(try moved?.entry(forURL: "https://example.com/moved")?.visitCount, 7)
        XCTAssertTrue(try legacy.pool.read { try $0.tableExists("history") }, "a failed drop keeps the rows for the next open")
        moved = nil

        moved = try legacy.history()
        let entry = try XCTUnwrap(try moved?.entry(forURL: "https://example.com/moved"))
        XCTAssertEqual([entry.title, String(entry.visitCount), entry.openedFrom ?? ""], ["Moved", "7", "project · main"])
        XCTAssertEqual(entry.lastVisitedAt, visited)
        let page = try XCTUnwrap(moved?.handle("loadHistoryPage", ["period": "older"]))
        let reply = try XCTUnwrap(try JSONSerialization.jsonObject(with: page) as? [String: Any])
        let rows = try XCTUnwrap(reply["rows"] as? [[String: Any]])
        XCTAssertEqual(rows.map { $0["visits"] as? Int }, [1, 1], "moving again adds no visit twice")
        XCTAssertFalse(try legacy.pool.read { try $0.tableExists("history") || $0.tableExists("historyVisit") })
        moved = nil
        moved = try legacy.history()
        XCTAssertEqual(try moved?.entry(forURL: "https://example.com/moved")?.visitCount, 7, "a second open moves nothing again")
    }

    /// An open moves the database's bookmarks in, in their order, a parent cycle to Other bookmarks, then drops the table;
    /// a failed drop leaves it for the next open, which adds no bookmark twice.
    func testTheMoveDropsTheDatabaseBookmarksOnlyOnceTheStoreHoldsThem() throws {
        let legacy = try TemporaryProfileDatabase()
        addTeardownBlock { legacy.tearDown() }
        var moved: LiloCore? = try legacy.history()
        moved = nil
        XCTAssertTrue(try legacy.pool.read { try $0.tableExists("chromeBookmarks") }, "the permanent folders alone stay untouched")
        try legacy.pool.write { db in
            try db.execute(sql: """
                INSERT INTO chromeBookmarks (id, parentId, index_, url, title, dateAdded) VALUES
                    ('folder', '1', 3, NULL, 'Folder', 1), ('b', 'folder', 2, 'https://example.com/b', 'B', 2),
                    ('a', 'folder', 0, 'https://example.com/a', 'A', 3),
                    ('c1', 'c2', 0, NULL, 'C1', 4), ('c2', 'c1', 0, NULL, 'C2', 5)
                """)
        }
        let titles = { (core: LiloCore?, parent: String) throws -> [String] in
            let reply = try XCTUnwrap(core?.handle("bookmarks.getChildren", ["id": parent]))
            return try XCTUnwrap(JSONSerialization.jsonObject(with: reply) as? [[String: Any]]).compactMap { $0["title"] as? String }
        }
        var readOnly = Configuration()
        readOnly.readonly = true
        let unwritable = try DatabasePool(path: legacy.pool.path, configuration: readOnly)
        moved = try LiloCore(directory: URL(filePath: legacy.pool.path + ".history"), legacy: unwritable)
        try unwritable.close()
        XCTAssertEqual(try titles(moved, "1"), ["Folder"])
        XCTAssertTrue(try legacy.pool.read { try $0.tableExists("chromeBookmarks") }, "a failed drop keeps the rows for the next open")
        moved = nil

        moved = try legacy.history()
        XCTAssertEqual(try titles(moved, "1"), ["Folder"], "moving again adds no bookmark twice")
        XCTAssertEqual(try titles(moved, "3"), ["A", "B"])
        XCTAssertEqual(try titles(moved, "2"), ["C1"], "a cycle breaks at its first node, under Other bookmarks")
        XCTAssertEqual(try titles(moved, "6"), ["C2"])
        XCTAssertFalse(try legacy.pool.read { try $0.tableExists("chromeBookmarks") })
    }

    /// An open moves the database's favicons in by site, each fetched when its row was, then drops the table; an empty
    /// table stays untouched.
    func testTheMoveDropsTheDatabaseFaviconsOnceTheStoreHoldsThem() throws {
        let legacy = try TemporaryProfileDatabase()
        addTeardownBlock { legacy.tearDown() }
        var moved: LiloCore? = try legacy.history()
        moved = nil
        XCTAssertTrue(try legacy.pool.read { try $0.tableExists("favicons") }, "empty tables stay untouched")
        try legacy.pool.write { db in
            try db.execute(sql: """
                INSERT INTO favicons (host, dataURL, dominantColor, updatedAt) VALUES
                    ('example.com', 'data:image/png;base64,QUJD', '#112233', ?), ('localhost:8080', 'data:image/png;base64,REVG', NULL, ?)
                """, arguments: [Date(timeIntervalSince1970: 1_700_000_000), Date()])
        }

        moved = try legacy.history()
        let icons = try XCTUnwrap(moved?.favicons(of: ["https://www.example.com/page", "http://localhost:8080/", "http://localhost:9090/"],
                                                  partition: nil))
        XCTAssertEqual(icons.mapValues(\.dataURL), ["example.com": "data:image/png;base64,QUJD", "localhost:8080": "data:image/png;base64,REVG"],
                       "keyed by site, each port apart")
        XCTAssertEqual(icons["example.com"]?.color, "#112233")
        XCTAssertEqual(icons["example.com"]?.checked, 1_700_000_000_000, "a moved icon is not fetched again before it is due")
        XCTAssertFalse(try legacy.pool.read { try $0.tableExists("favicons") })
    }

    /// A private space's icons stay in its own partition, apart from its profile's, and never reach the disk.
    func testAPrivatePartitionKeepsItsFaviconsApartAndInMemory() throws {
        let partition = UUID().uuidString
        store.putFavicon(url: "https://example.com/a", partition: partition, dataURL: "data:image/png;base64,QUJD", color: nil, iconURL: nil)
        store.putFavicon(url: "https://example.org/", partition: nil, dataURL: "data:image/png;base64,REVG", color: "#445566",
                         iconURL: "https://example.org/icon.png")

        XCTAssertEqual(store.favicons(of: ["https://example.com/b"], partition: partition)["example.com"]?.dataURL, "data:image/png;base64,QUJD")
        XCTAssertTrue(store.favicons(of: ["https://example.com/b"], partition: nil).isEmpty)
        XCTAssertTrue(store.favicons(of: ["https://example.org/"], partition: partition).isEmpty)
        store = nil
        store = try database.history()
        XCTAssertTrue(store.favicons(of: ["https://example.com/"], partition: partition).isEmpty)
        let kept = try XCTUnwrap(store.favicons(of: ["https://example.org/x"], partition: nil)["example.org"])
        XCTAssertEqual([kept.dataURL, kept.color, kept.iconURL], ["data:image/png;base64,REVG", "#445566", "https://example.org/icon.png"])
    }

    /// The sidebars saved per space before lilo-core move in once: a move whose drop failed brings nothing in twice.
    func testTheMoveBringsInTheSavedSidebarsOnce() throws {
        let legacy = try TemporaryProfileDatabase()
        addTeardownBlock { legacy.tearDown() }
        let space = Space(name: "Work", icon: "W", color: "#5865f2", profileId: UUID(), isPrivate: false, sortOrder: 0)
        let (pinned, left, right, split) = (UUID(), UUID(), UUID(), UUID())
        let tab = { (id: UUID, url: String) in LegacyNode.tab(LegacyTab(id: id, url: url, title: url, isPinned: false, isBookmarked: false, isClosed: false)) }
        let state = LegacyState(activeTabId: left, activationHistory: [pinned, left], tree: LegacyTree(
            pinned: [.tab(LegacyTab(id: pinned, url: "https://a.example/", title: "A", isPinned: true, isBookmarked: false, isClosed: true))],
            unpinned: [.folder(LegacyFolder(id: split, name: "", color: "#5865f2", isCollapsed: false,
                                            children: [tab(left, "https://b.example/"), tab(right, "https://c.example/")],
                                            splitLayout: .split(vertical: true, ratio: 0.4, first: .pane(tabId: left), second: .pane(tabId: right))))],
            bookmarked: []
        ), viewedAt: [split: Date()])
        let encoder = PropertyListEncoder()
        encoder.outputFormat = .binary
        let blob = try encoder.encode(state)
        func saveState(_ db: Database) throws {
            try db.execute(sql: "INSERT INTO spaceTabStates (spaceId, version, codec, state, updatedAt) VALUES (?, 1, 'bplist', ?, ?)",
                           arguments: [space.id.uuidString, blob, Date()])
        }
        try legacy.pool.write(saveState)
        let directory = URL(filePath: legacy.pool.path + ".history")
        var moved: LiloCore? = try LiloCore(directory: directory, legacy: legacy.pool, spaces: [space])

        func check() throws {
            let tabs = try XCTUnwrap(moved?.tabs(inSpace: space.id))
            XCTAssertEqual(tabs.map(\.id), [pinned, left, right])
            XCTAssertEqual(tabs.map(\.isClosed), [true, false, false])
            XCTAssertEqual(tabs.first?.isPinned, true)
            XCTAssertEqual(moved?.activity(of: space.id)?.history, [left], "a closed tab leaves the history")
            XCTAssertEqual(moved?.splitGroup(containing: right)?.layout,
                           .split(vertical: true, ratio: 0.4, first: .pane(tabId: left), second: .pane(tabId: right)))
            XCTAssertFalse(try legacy.pool.read { try $0.tableExists("spaceTabStates") })
        }
        try check()
        moved = nil
        try legacy.pool.write { db in
            try db.execute(sql: "CREATE TABLE spaceTabStates (spaceId TEXT PRIMARY KEY, version INTEGER, codec TEXT, state BLOB, updatedAt DATETIME)")
            try saveState(db)
        }
        moved = try LiloCore(directory: directory, legacy: legacy.pool, spaces: [space])
        try check()
    }

    /// An open moves the database's site permissions in, each with its time, then drops the table; an empty table stays
    /// untouched.
    func testTheMoveDropsTheDatabaseSitePermissionsOnceTheStoreHoldsThem() throws {
        let legacy = try TemporaryProfileDatabase()
        addTeardownBlock { legacy.tearDown() }
        var moved: LiloCore? = try legacy.history()
        moved = nil
        XCTAssertTrue(try legacy.pool.read { try $0.tableExists("sitePermissions") }, "empty tables stay untouched")
        try legacy.pool.write { db in
            try db.execute(sql: """
                INSERT INTO sitePermissions (id, origin, type, decision, updatedAt) VALUES
                    (?, 'https://maps.example', 'location', 'allow', ?), (?, 'https://call.example', 'camera', 'deny', ?)
                """, arguments: [UUID().uuidString, Date(timeIntervalSince1970: 1_700_000_000), UUID().uuidString, Date()])
        }

        moved = try legacy.history()
        XCTAssertEqual(moved?.permission(origin: "https://maps.example", type: "location"), true)
        XCTAssertEqual(moved?.permission(origin: "https://call.example", type: "camera and microphone"), false)
        XCTAssertEqual(moved?.sitePermissions().last?["updatedAt"] as? Double, 1_700_000_000, "each keeps its time")
        XCTAssertFalse(try legacy.pool.read { try $0.tableExists("sitePermissions") })
    }

    /// An open moves the database's page states in, space by space, then drops the table; an empty table stays untouched.
    /// The saved states read from the profile's directory alone, as the launch preload does before a core opens.
    func testTheMoveDropsTheDatabasePageStatesOnceTheStoreHoldsThem() throws {
        let legacy = try TemporaryProfileDatabase()
        addTeardownBlock { legacy.tearDown() }
        var moved: LiloCore? = try legacy.history()
        moved = nil
        XCTAssertTrue(try legacy.pool.read { try $0.tableExists("tabInteractionStates") }, "empty tables stay untouched")
        let (space, other, tab) = (UUID(), UUID(), UUID())
        try legacy.pool.write { db in
            for (spaceId, tabId, state) in [(space, tab, Data([1, 2])), (other, UUID(), Data([3]))] {
                try db.execute(sql: "INSERT INTO tabInteractionStates (tabId, spaceId, state, updatedAt) VALUES (?, ?, ?, ?)",
                               arguments: [tabId.uuidString, spaceId.uuidString, state, Date()])
            }
        }

        moved = try legacy.history()
        XCTAssertEqual(moved?.interactionStates(of: space), [tab: Data([1, 2])])
        XCTAssertEqual(LiloCore.interactionStates(in: URL(filePath: legacy.pool.path + ".history"), space: other).count, 1)
        XCTAssertFalse(try legacy.pool.read { try $0.tableExists("tabInteractionStates") })
        moved?.saveInteractionStates([tab: ArchivedInteractionState(data: Data([9]))], space: space, synchronous: true)
        XCTAssertEqual(moved?.interactionStates(of: space), [tab: Data([9])])
    }

    @MainActor
    func testTheMoveDropsTheDatabaseDownloadsOnceTheStoreHoldsThem() throws {
        let legacy = try TemporaryProfileDatabase()
        addTeardownBlock { legacy.tearDown() }
        var moved: LiloCore? = try legacy.history()
        moved = nil
        XCTAssertTrue(try legacy.pool.read { try $0.tableExists("downloads") }, "empty tables stay untouched")
        let started = Date(timeIntervalSince1970: 1_000_000)
        try legacy.pool.write { db in
            try db.execute(sql: """
                INSERT INTO downloads (id, url, filename, destinationPath, totalBytes, state, resumeData, startedAt, source)
                VALUES (7, 'https://example.com/a.zip', 'a.zip', '/tmp/a.zip', 10, 'paused', ?, ?, 'url'),
                       (9, 'https://example.com/b.zip', 'b.zip', '/tmp/b.zip', 10, 'inProgress', NULL, ?, 'wk')
                """, arguments: [Data([1, 2]), started, started])
        }

        moved = try legacy.history()
        let store = try DownloadStore(core: XCTUnwrap(moved))
        let paused = try XCTUnwrap(store.fetch(id: 7))
        XCTAssertEqual(paused.state, .paused)
        XCTAssertEqual(paused.resumeData, Data([1, 2]))
        XCTAssertEqual(paused.startedAt, started)
        XCTAssertEqual(paused.source, "url")
        XCTAssertEqual(try store.fetch(id: 9)?.state, .interrupted, "the last run's download in flight")
        XCTAssertFalse(try legacy.pool.read { try $0.tableExists("downloads") })
        var item = paused
        item.id = nil
        try store.insert(&item)
        XCTAssertEqual(item.id, 10, "ids go on from the moved rows")
    }

    @MainActor
    func testTheMoveDropsTheDatabaseExtensionSettingsOnceTheStoreHoldsThem() throws {
        let legacy = try TemporaryProfileDatabase()
        addTeardownBlock { legacy.tearDown() }
        var moved: LiloCore? = try legacy.history()
        moved = nil
        XCTAssertTrue(try legacy.pool.read { try $0.tableExists("extensionSettings") }, "empty tables stay untouched")
        try legacy.pool.write { db in
            try db.execute(sql: """
                INSERT INTO extensionSettings (extensionId, key, value)
                VALUES ('abc', 'proxy', '{"mode":"direct"}'), ('abc', 'instanceID', '"id"'), ('def', 'proxy', '{"mode":"system"}')
                """)
        }

        moved = try legacy.history()
        var settings: ExtensionSettingsStore? = try ExtensionSettingsStore(core: XCTUnwrap(moved), profileId: UUID())
        XCTAssertEqual(settings?.value("proxy", extensionId: "abc") as? [String: String], ["mode": "direct"])
        XCTAssertEqual(settings?.value("instanceID", extensionId: "abc") as? String, "id")
        XCTAssertEqual(settings?.controller(of: "proxy", among: ["def", "abc"]), "abc")
        XCTAssertFalse(try legacy.pool.read { try $0.tableExists("extensionSettings") })
        settings?.set("instanceID", extensionId: "abc", to: nil)
        settings?.set("contentSettings.javascript", extensionId: "def", to: [["setting": "block"]])
        settings = nil
        moved = nil

        moved = try legacy.history()
        settings = try ExtensionSettingsStore(core: XCTUnwrap(moved), profileId: UUID())
        XCTAssertNil(settings?.value("instanceID", extensionId: "abc"), "a value removed stays removed")
        XCTAssertEqual(settings?.value("contentSettings.javascript", extensionId: "def") as? [[String: String]], [["setting": "block"]])
        XCTAssertEqual(settings?.keys(withPrefix: "proxy"), ["proxy"])
    }

    /// Settings revokes a decision by the id it lists, and tells which origin lost which permission.
    @MainActor
    func testSettingsTellWhichOriginLostWhichPermission() async throws {
        let settingsDatabase = try TemporaryProfileDatabase(schema: .global)
        addTeardownBlock { settingsDatabase.tearDown() }
        let settingsStore = settingsDatabase.settingsStore()
        defer { withExtendedLifetime(settingsStore) {} }
        let profile = try TemporaryProfileDatabase()
        addTeardownBlock { profile.tearDown() }
        let core = try profile.history()
        let handler = SettingsBridgeHandler(
            settingsStore: settingsStore, historyStoreProvider: { core }, extensionRegistryProvider: { nil },
            dataStoreProvider: { nil }, context: nil, bridgeRouter: BridgeRouter()
        )
        var revoked: [String] = []
        handler.onSitePermissionRevoked = { origin, type in revoked.append("\(type) \(origin)") }
        core.setPermission(origin: "https://maps.example", type: "location", granted: true)
        let id = try XCTUnwrap(core.sitePermissions().first?["id"] as? String)
        func send(_ action: String, _ payload: [String: Any]) async throws {
            _ = await handler.handle(message: try XCTUnwrap(BridgeMessage(dictionary: ["action": action, "payload": payload])))
        }

        try await send("revokeSitePermission", ["id": id])
        try await send("setSitePermission", ["origin": "https://call.example", "type": "camera", "allow": false])
        try await send("setSitePermission", ["origin": "https://call.example", "type": "microphone", "allow": true])

        XCTAssertEqual(revoked, ["location https://maps.example", "camera https://call.example"])
        XCTAssertNil(core.permission(origin: "https://maps.example", type: "location"))
        XCTAssertEqual(core.permissions(ofType: "camera"), ["https://call.example": false])
    }
}

/// The shapes the sidebars were saved in before lilo-core, as their Codable types encoded them.
private struct LegacyTab: Codable {
    var id: UUID
    var url: String?
    var title: String
    var isPinned: Bool
    var isBookmarked: Bool
    var isClosed: Bool
}

private struct LegacyFolder: Codable {
    var id: UUID
    var name: String
    var color: String
    var isCollapsed: Bool
    var children: [LegacyNode]
    var splitLayout: LegacyLayout?
}

private indirect enum LegacyNode: Codable {
    case tab(LegacyTab)
    case folder(LegacyFolder)
}

private indirect enum LegacyLayout: Codable {
    case pane(tabId: UUID)
    case split(vertical: Bool, ratio: Double, first: LegacyLayout, second: LegacyLayout)
}

private struct LegacyTree: Codable {
    var pinned: [LegacyNode]
    var unpinned: [LegacyNode]
    var bookmarked: [LegacyNode]
}

private struct LegacyState: Codable {
    var version = 1
    var activeTabId: UUID?
    var activationHistory: [UUID]
    var tree: LegacyTree
    var viewedAt: [UUID: Date]
}
