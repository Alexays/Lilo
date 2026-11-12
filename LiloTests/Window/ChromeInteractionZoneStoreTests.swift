import AppKit
import XCTest
@testable import Lilo

@MainActor
final class ChromeInteractionZoneStoreTests: XCTestCase {
    func testRegisterZonesIsDeduplicated() {
        var notificationCount = 0
        let store = ChromeInteractiveZoneStore()
        store.onZonesChanged = { _ in notificationCount += 1 }
        store.registerZones([(id: "chrome", rect: NSRect(x: 0, y: 0, width: 50, height: 30))])
        store.registerZones([(id: "chrome", rect: NSRect(x: 0, y: 0, width: 50, height: 30))])
        XCTAssertEqual(notificationCount, 1, "Registering the same zone twice should only notify once")
    }
}
