import XCTest
@testable import Lilo

@MainActor
final class ChromeContractTests: XCTestCase {
    /// The store, the CRX download and the update check refuse an extension needing a newer Chrome than
    /// the one Lilo claims, and withhold its updates: the claim keeps up with the Chrome the contracts
    /// are recorded from.
    func testLiloClaimsACurrentChromeVersion() throws {
        let here = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
        let recorded = try XCTUnwrap(
            try JSONSerialization.jsonObject(with: Data(contentsOf: here.appendingPathComponent("chrome-contracts.json"))) as? [String: Any]
        )
        let recordedMajor = try XCTUnwrap((recorded["chrome"] as? String)?.split(separator: "/").last?.split(separator: ".").first.flatMap { Int($0) })
        let claimedMajor = try XCTUnwrap(ExtensionUpdateChecker.prodVersion.split(separator: ".").first.flatMap { Int($0) })
        XCTAssertGreaterThanOrEqual(claimedMajor, recordedMajor - 2, "update ChromeMasquerade.chromeUserAgent and webstorePrivate.ts")
        let shim = try String(contentsOf: XCTUnwrap(Bundle.appResourceURL("ChromeWebStoreShim", extension: "js")), encoding: .utf8)
        XCTAssertTrue(shim.contains("\"\(claimedMajor)\""), "the store shim claims the same Chrome as the user agent")
    }
}
