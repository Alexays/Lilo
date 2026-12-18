import XCTest
@testable import Lilo

@MainActor
final class SettingsStoreTests: XCTestCase {

    private var database: TemporaryProfileDatabase!

    override func setUpWithError() throws {
        database = try TemporaryProfileDatabase()
    }

    override func tearDown() {
        database.tearDown()
        database = nil
    }

    func testSetRoundTripsThroughTheDisk() throws {
        let store = database.settingsStore()
        store.set("theme", value: "dark")
        XCTAssertEqual(store.get("theme"), "dark")

        store.close()
        let reloaded = database.settingsStore()
        XCTAssertEqual(reloaded.get("theme"), "dark")
        XCTAssertEqual(reloaded.allSettings(), SettingsStore.defaults.merging(["theme": "dark"]) { $1 })
    }

    func testSettingsWithNoReaderAreDroppedOnOpen() throws {
        let store = database.settingsStore()
        store.set("stitchWebTabs", value: "true")
        store.set("stitchWebKitSites", value: "example.com")
        store.close()

        XCTAssertEqual(database.settingsStore().allSettings(), SettingsStore.defaults)
    }

    func testADefaultIsServedUntilChangedAndComesBackWhenCleared() throws {
        let store = database.settingsStore()
        XCTAssertEqual(store.get("agentSystemPrompt"), "lilo")

        store.set("agentSystemPrompt", value: "agent")
        store.set("agentSystemPromptText", value: "Be brief.")
        XCTAssertEqual(store.allSettings()["agentSystemPrompt"], "agent")
        XCTAssertEqual(store.get("agentSystemPromptText"), "Be brief.")

        store.set("agentSystemPromptText", value: "")
        store.close()
        let reloaded = database.settingsStore()
        XCTAssertEqual(reloaded.get("agentSystemPromptText"), ConversationHost.liloSystemPrompt)
        XCTAssertEqual(reloaded.get("agentSystemPrompt"), "agent")
    }

    func testGlobalPrivacyControlIsOnUntilTurnedOff() {
        let store = database.settingsStore()
        XCTAssertTrue(store.sendGPC)

        store.set("sendGPC", value: "false")
        XCTAssertFalse(store.sendGPC)
    }

    func testRemoveDeletesFromMemoryAndDisk() throws {
        let store = database.settingsStore()
        store.set("searchEngine", value: "brave")
        store.remove("searchEngine")
        XCTAssertNil(store.get("searchEngine"))

        store.close()
        XCTAssertNil(database.settingsStore().get("searchEngine"))
    }

    func testTheFirstLaunchMovesTheOldSettingsTableInOnce() throws {
        let directory = FileManager.default.temporaryDirectory.appending(path: "settings-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        func writeGlobal(theme: String) throws {
            let global = try SQLiteFixture(directory.appending(path: "global.db"))
            try global.execute("CREATE TABLE settings (key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL)")
            try global.insert("INSERT INTO settings (key, value) VALUES (?, ?)", [["theme", theme], ["long", long]])
        }
        let long = String(repeating: "é", count: 100)
        try writeGlobal(theme: "dark")
        _ = try DatabaseManager(appSupportDirectory: directory.path)
        let store = SettingsStore(directory: directory)
        XCTAssertEqual(store.get("theme"), "dark")
        XCTAssertEqual(store.get("long"), long, "a value longer than the first read's buffer")
        XCTAssertFalse(FileManager.default.fileExists(atPath: directory.appending(path: "global.db").path))
        store.set("theme", value: "light")
        store.close()

        try writeGlobal(theme: "old")
        _ = try DatabaseManager(appSupportDirectory: directory.path)
        XCTAssertEqual(SettingsStore(directory: directory).get("theme"), "light")
    }

    func testSettingsLoadedJSONMatchesAllSettings() throws {
        let store = database.settingsStore()
        func decoded(_ data: Data) throws -> [String: String] {
            let object = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
            XCTAssertEqual(object["event"] as? String, "settingsLoaded")
            return try XCTUnwrap(object["settings"] as? [String: String])
        }
        XCTAssertEqual(try decoded(store.settingsLoadedJSON()), store.allSettings())

        store.set("theme", value: "dark")
        store.set("agentSystemPrompt", value: "agent")
        XCTAssertEqual(try decoded(store.settingsLoadedJSON()), store.allSettings())

        store.close()
        XCTAssertEqual(try decoded(store.settingsLoadedJSON()), SettingsStore.defaults)
    }
}
