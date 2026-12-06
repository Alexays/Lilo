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
        let reply = try XCTUnwrap(try JSONSerialization.jsonObject(with: page.prefix { $0 != 0 }) as? [String: Any])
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
}
