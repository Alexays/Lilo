import GRDB
import XCTest
@testable import Lilo

@MainActor
final class SettingsStoreTests: XCTestCase {

    private var database: TemporaryProfileDatabase!

    override func setUpWithError() throws {
        database = try TemporaryProfileDatabase(schema: .global)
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

    func testTheFirstOpenMovesTheOldSettingsTableInOnce() throws {
        let long = String(repeating: "é", count: 100)
        try database.pool.write { db in
            try db.execute(sql: "INSERT INTO settings (key, value) VALUES ('theme', 'dark'), ('long', ?)", arguments: [long])
        }
        let store = database.settingsStore()
        XCTAssertEqual(store.get("theme"), "dark")
        XCTAssertEqual(store.get("long"), long, "a value longer than the first read's buffer")
        store.set("theme", value: "light")
        store.close()

        try database.pool.write { db in try db.execute(sql: "UPDATE settings SET value = 'old' WHERE key = 'theme'") }
        XCTAssertEqual(database.settingsStore().get("theme"), "light")
    }
}
