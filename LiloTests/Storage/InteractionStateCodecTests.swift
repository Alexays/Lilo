import XCTest
@testable import Lilo

final class InteractionStateCodecTests: XCTestCase {
    func testCodecDecodeOfGarbageDataReturnsNil() {
        let garbage = Data([0x00, 0x01, 0x02, 0x03])
        XCTAssertNil(InteractionStateCodec.decode(garbage))
    }
}
