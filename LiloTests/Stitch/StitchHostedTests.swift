import XCTest
@testable import Lilo

final class StitchHostedTests: XCTestCase {
    private let names = ["Lilo Web Content", "Lilo Media", "Lilo WebRTC", "Lilo GPU"]

    /// Each program records its run beside itself.
    private func install(in directory: URL) throws {
        for name in names {
            let program = directory.appendingPathComponent(name)
            try? FileManager.default.removeItem(at: program)
            try Data("#!/bin/sh\necho \"$@\" >> \"$0.runs\"\n".utf8).write(to: program)
            try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: program.path)
        }
    }

    private func runs(in directory: URL) -> [String] {
        names.map { (try? String(contentsOf: directory.appendingPathComponent($0 + ".runs"), encoding: .utf8)) ?? "" }
    }

    func testTheProgramsRunOnceForEachInstalledCopy() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let suite = "StitchHostedTests.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer {
            defaults.removePersistentDomain(forName: suite)
            try? FileManager.default.removeItem(at: directory)
        }

        XCTAssertFalse(StitchSessionRef.warmUpNewPrograms(in: directory, defaults: defaults), "no programs, nothing to run")

        try install(in: directory)
        XCTAssertTrue(StitchSessionRef.warmUpNewPrograms(in: directory, defaults: defaults))
        XCTAssertEqual(runs(in: directory), Array(repeating: "--version --version\n", count: 4), "each ran once, and had exited")

        XCTAssertFalse(StitchSessionRef.warmUpNewPrograms(in: directory, defaults: defaults), "the same copy is not run again")
        XCTAssertEqual(runs(in: directory), Array(repeating: "--version --version\n", count: 4))

        try install(in: directory)
        XCTAssertTrue(StitchSessionRef.warmUpNewPrograms(in: directory, defaults: defaults), "a new install runs them again")
        XCTAssertEqual(runs(in: directory), Array(repeating: "--version --version\n--version --version\n", count: 4))
    }
}
