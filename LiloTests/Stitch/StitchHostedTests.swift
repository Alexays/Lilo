import XCTest
@testable import Lilo

final class StitchHostedTests: XCTestCase {
    private let names = ["Lilo Web Content", "Lilo Media", "Lilo WebRTC", "Lilo GPU"]

    /// Each program records the path it ran from beside that path.
    private func install(in directory: URL) throws {
        for name in names {
            let program = directory.appendingPathComponent(name)
            try? FileManager.default.removeItem(at: program)
            try Data("#!/bin/sh\necho \"$@\" >> \"$0.runs\"\n".utf8).write(to: program)
            try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: program.path)
        }
    }

    /// Where each program ran from, as `root`-relative paths.
    private func runs(under root: URL) -> [String] {
        let paths = FileManager.default.subpaths(atPath: root.path) ?? []
        return paths.filter { $0.hasSuffix(".runs") }.map { String($0.dropLast(5)) }.sorted()
    }

    private func link(of program: URL) throws -> String {
        let attributes = try FileManager.default.attributesOfItem(atPath: program.path)
        let device = try XCTUnwrap(attributes[.systemNumber] as? Int), file = try XCTUnwrap(attributes[.systemFileNumber] as? Int)
        return "\(String(UInt(bitPattern: device), radix: 16))-\(String(UInt(bitPattern: file), radix: 16))/Example.app/Contents/MacOS/"
            + program.lastPathComponent
    }

    func testEachProgramRunsOnceFromEachNewLink() throws {
        let base = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let programs = base.appendingPathComponent("Example.app/Contents/MacOS"), root = base.appendingPathComponent("links")
        try FileManager.default.createDirectory(at: programs, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: base) }

        XCTAssertEqual(StitchSessionRef.warmUpNewPrograms(in: programs, root: root), 0, "no programs, nothing to run")

        try install(in: programs)
        let links = try names.map { try link(of: programs.appendingPathComponent($0)) }.sorted()
        XCTAssertEqual(StitchSessionRef.warmUpNewPrograms(in: programs, root: root), 4)
        let mode = try FileManager.default.attributesOfItem(atPath: root.path)[.posixPermissions] as? Int
        XCTAssertEqual(mode, 0o700, "the engine uses the links only in a private directory")
        XCTAssertEqual(runs(under: root), links, "each ran once from its link, and had exited")

        XCTAssertEqual(StitchSessionRef.warmUpNewPrograms(in: programs, root: root), 0, "linked programs are not run again")
        XCTAssertEqual(runs(under: root), links)

        try FileManager.default.removeItem(at: root.appendingPathComponent(links[0]))
        XCTAssertEqual(StitchSessionRef.warmUpNewPrograms(in: programs, root: root), 1, "a purged link is made and run again")

        try install(in: programs)
        let updated = try names.map { try link(of: programs.appendingPathComponent($0)) }.sorted()
        XCTAssertEqual(StitchSessionRef.warmUpNewPrograms(in: programs, root: root), 4, "an update's programs run from their new links")
        XCTAssertEqual(runs(under: root), (links + updated).sorted())
    }

    /// The links are the engine's own: once it has started, the build's programs have nothing left to warm up.
    @MainActor
    func testTheEngineStartsItsProgramsFromTheWarmedLinks() throws {
        try XCTSkipUnless(StitchSessionRef.isAvailable, "this build has no Stitch engine")
        _ = try StitchSessionRef.shared(identifier: "StitchHostedTests.\(UUID().uuidString)", directory: nil)
        let programs = try XCTUnwrap(Bundle.main.executableURL?.deletingLastPathComponent())
        XCTAssertEqual(StitchSessionRef.warmUpNewPrograms(in: programs), 0)
    }
}
