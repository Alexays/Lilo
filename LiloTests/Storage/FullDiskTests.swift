import GRDB
import XCTest
@testable import Lilo

/// Lilo's data folder on a volume filled to its last byte: it still opens, shows the saved tabs and browses, its
/// writes fail without damage, and they land once the disk has room again.
@MainActor
final class FullDiskTests: XCTestCase {
    private var disk: FullDiskImage!
    private var data: URL { disk.volume.appending(path: "data") }

    override func setUpWithError() throws {
        disk = try FullDiskImage()
    }

    override func tearDown() {
        disk?.detach()
        super.tearDown()
    }

    func testDatabasesOpenAndFailWritesWithoutDamage() throws {
        let profileId = UUID()
        let seed = try DatabaseManager(appSupportDirectory: data.path)
        try seed.globalPool.write { try $0.execute(sql: "INSERT INTO settings (key, value) VALUES ('kept', 'yes')") }
        try seed.pool(for: profileId).write { try $0.execute(sql: "INSERT INTO appState (key, value) VALUES ('kept', 'yes')") }
        seed.closeForShutdown()
        try disk.fill()

        let manager = try DatabaseManager(appSupportDirectory: data.path)
        let profile = try manager.pool(for: profileId)
        let big = String(repeating: "x", count: 1 << 20)

        XCTAssertEqual(try manager.globalPool.read { try String.fetchOne($0, sql: "SELECT value FROM settings WHERE key = 'kept'") }, "yes")
        XCTAssertEqual(try profile.read { try String.fetchOne($0, sql: "SELECT value FROM appState WHERE key = 'kept'") }, "yes")
        XCTAssertThrowsError(try profile.write { try $0.execute(sql: "INSERT INTO appState (key, value) VALUES ('big', ?)", arguments: [big]) }) { error in
            XCTAssertEqual((error as? DatabaseError)?.resultCode, .SQLITE_FULL)
        }
        // The space the reserve lent is taken back: the next launch on the same full disk opens too.
        manager.closeForShutdown()
        let relaunched = try DatabaseManager(appSupportDirectory: data.path)
        let reopened = try relaunched.pool(for: profileId)

        try disk.free()
        try reopened.write { try $0.execute(sql: "INSERT INTO appState (key, value) VALUES ('big', ?)", arguments: [big]) }
        for pool in [relaunched.globalPool, reopened] {
            XCTAssertEqual(try pool.read { try String.fetchAll($0, sql: "PRAGMA integrity_check") }, ["ok"])
        }
        relaunched.closeForShutdown()
    }

    func testLaunchShowsTheSavedTabsBrowsesAndSavesOnceThereIsRoom() async throws {
        let page = Data("<title>Saved</title>".utf8)
        let server = try await TinyHTTPServer { _ in ("200 OK", ["Content-Type: text/html"], page) }
        let saved = try XCTUnwrap(URL(string: "http://127.0.0.1:\(server.port)/saved"))
        let first = BrowserContext(appSupportDirectory: data.path, makeProfileId: { TestProfileIds.next() })
        try await first.bootstrap()
        let profileId = try XCTUnwrap(first.profileManager?.defaultProfile?.id)
        let space = try first.spaceManager!.createSpace(name: "S", profileId: profileId)
        let window = makeTestWindow(first, showing: space.id)
        _ = window.createTabStateFirst(url: saved)
        for profile in first.profileContexts.allContexts { profile.history.flushPendingWrites() }
        close(first)
        try disk.fill()
        // Heard once, from the first write that fails: the tabs' while browsing, or else the setting's below.
        let notSaved = XCTNSNotificationExpectation(name: .storesSaved)
        notSaved.handler = { $0.object as? Bool == false }

        let context = BrowserContext(appSupportDirectory: data.path, makeProfileId: { TestProfileIds.next() })
        defer { close(context) }
        try await context.bootstrap()
        let restored = makeTestWindow(context, showing: space.id)
        XCTAssertEqual(restored.tabManager.currentTabs.map(\.url), [saved])

        let browsed = try XCTUnwrap(restored.createTabStateFirst(url: saved.deletingLastPathComponent().appending(path: "browsed")))
        let engine = try XCTUnwrap(restored.tabManager.engineTab(for: browsed.id))
        let loaded = await pollUntil { engine.wkWebView.url?.path == "/browsed" && !engine.wkWebView.isLoading }
        XCTAssertTrue(loaded)

        let settings = try XCTUnwrap(context.settingsStore)
        settings.set("big", value: String(repeating: "x", count: 1 << 20))
        await fulfillment(of: [notSaved])
        XCTAssertFalse(context.storesSaved)

        try disk.free()
        let savedAgain = XCTNSNotificationExpectation(name: .storesSaved)
        savedAgain.handler = { $0.object as? Bool == true }
        settings.set("small", value: "1")
        await fulfillment(of: [savedAgain])
        XCTAssertTrue(context.storesSaved)
        settings.close()
        let reopened = SettingsStore(directory: data, legacy: nil)
        XCTAssertEqual([reopened.get("big")?.count, reopened.get("small")?.count], [1 << 20, 1])
        let integrity = try await context.dbManager!.pool(for: profileId).read { try String.fetchAll($0, sql: "PRAGMA integrity_check") }
        XCTAssertEqual(integrity, ["ok"])
    }

    private func close(_ context: BrowserContext) {
        for window in context.windows.windows { window.window?.close() }
        for tabId in context.browserState.allTabIds() { context.browserState.liveEngine(forTab: tabId)?.teardown() }
        context.engineFactory.dropWarmPool()
        context.settingsStore?.close()
        context.dbManager?.closeForShutdown()
    }
}
