import WebKit
import XCTest
@testable import Lilo

@MainActor
final class KeepAwakeBridgeHandlerTests: XCTestCase {
    func testAskingForTheStateResendsTheTerminals() async throws {
        var resent = 0
        let handler = KeepAwakeBridgeHandler(powerKeeper: PowerKeeper(), bridgeRouter: BridgeRouter()) { resent += 1 }

        _ = await handler.handle(message: try XCTUnwrap(BridgeMessage(dictionary: ["action": "getKeepAwakeState", "payload": [:]])))

        XCTAssertEqual(resent, 1)
    }
}
