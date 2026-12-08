import Darwin
import XCTest
@testable import Lilo

/// `make profile-open-bench`: the median time to open a profile's context, first and again once closed, and the memory
/// one open context keeps. Written to the path in LILO_PROFILE_OPEN_BENCH; skipped otherwise.
@MainActor
final class ProfileOpenBenchmarkTests: XCTestCase {
    private let runs = 15

    func testReportProfileOpenTimeAndMemory() throws {
        guard let out = ProcessInfo.processInfo.environment["LILO_PROFILE_OPEN_BENCH"] else { throw XCTSkip("Run by make profile-open-bench") }
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("profile-open-bench-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: dir) }
        let manager = try DatabaseManager(appSupportDirectory: dir.path)
        let ids = (0..<runs).map { _ in TestProfileIds.next() }
        func median(_ values: [Double]) -> Double { values.sorted()[values.count / 2] }
        func open(_ id: UUID) throws -> (ProfileContext, Double) {
            let start = DispatchTime.now().uptimeNanoseconds
            let context = try ProfileContext(profileId: id, dbManager: manager, gapRouter: nil)
            return (context, Double(DispatchTime.now().uptimeNanoseconds - start) / 1e6)
        }
        var first: [Double] = [], again: [Double] = []
        for id in ids { first.append(try open(id).1) }
        let before = ProcessTaskInfoSampler.physicalFootprint(pid: Int(getpid())) ?? 0
        var held: [ProfileContext] = []
        for id in ids {
            let (context, ms) = try open(id)
            again.append(ms)
            held.append(context)
        }
        let after = ProcessTaskInfoSampler.physicalFootprint(pid: Int(getpid())) ?? 0
        held.removeAll()
        let report = String(format: "profile open, median of %d: first %.2f ms, again %.2f ms, footprint %.0f KB per open context\n",
                            runs, median(first), median(again), Double(after - min(before, after)) / 1024 / Double(runs))
        try report.write(toFile: out, atomically: true, encoding: .utf8)
    }
}
