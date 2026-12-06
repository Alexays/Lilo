import XCTest
@testable import Lilo

final class HistoryImportTests: XCTestCase {
    private var database: TemporaryProfileDatabase!
    private var store: LiloCore!

    override func setUpWithError() throws {
        database = try TemporaryProfileDatabase()
        store = try database.history()
    }

    override func tearDownWithError() throws {
        store = nil
        database.tearDown()
    }

    func testImportKeepsCountsAndDatesAndIsIdempotent() throws {
        let date = Date(timeIntervalSince1970: 1_700_000_000)
        let visits = [ImportedVisit(url: "https://a.example/", title: "Alpha", visitCount: 7, lastVisitedAt: date)]
        try store.importVisits(visits)
        try store.importVisits(visits)
        let entry = try XCTUnwrap(try store.entry(forURL: "https://a.example/"))
        XCTAssertEqual(entry.visitCount, 7)
        XCTAssertEqual(entry.lastVisitedAt.timeIntervalSince1970, date.timeIntervalSince1970, accuracy: 1)
        XCTAssertEqual(try store.search(query: "Al", limit: 5).count, 1, "imported pages are searchable")
    }

    func testImportKeepsOnlyTheNewestRows() throws {
        let base = Date(timeIntervalSince1970: 1_600_000_000)
        let visits = (0..<(LiloCore.maxRows + 10)).map {
            ImportedVisit(url: "https://h\($0).example/", title: "", visitCount: 1, lastVisitedAt: base.addingTimeInterval(Double($0)))
        }
        try store.recordVisit(url: "https://local.example/", title: "")
        try store.importVisits(visits)
        XCTAssertNil(try store.entry(forURL: "https://h0.example/"))
        XCTAssertNil(try store.entry(forURL: "https://h10.example/"), "the oldest imported row makes room for the existing one")
        XCTAssertNotNil(try store.entry(forURL: "https://h11.example/"))
        XCTAssertNotNil(try store.entry(forURL: "https://local.example/"))
        XCTAssertNotNil(try store.entry(forURL: "https://h\(LiloCore.maxRows + 9).example/"))
        XCTAssertEqual(try store.usage().entries, LiloCore.maxRows)
    }
}
