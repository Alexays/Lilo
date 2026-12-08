import XCTest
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

    @MainActor
    func testSettingsTellWhichOriginLostWhichPermission() async throws {
        let settingsDatabase = try TemporaryProfileDatabase()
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
