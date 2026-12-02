import Foundation
import XCTest

/// A small APFS disk image mounted in the temporary folder, which `fill` writes to its last byte: the data folder
/// of a Mac whose disk is full.
final class FullDiskImage {
    let volume: URL
    private let base: URL
    private var filler: URL { volume.appending(path: "filler") }

    init(megabytes: Int = 40) throws {
        base = FileManager.default.temporaryDirectory.appending(path: "full-disk-\(UUID().uuidString)")
        volume = base.appending(path: "volume")
        try FileManager.default.createDirectory(at: volume, withIntermediateDirectories: true)
        let image = base.appending(path: "disk.dmg").path
        try Self.hdiutil(["create", "-quiet", "-size", "\(megabytes)m", "-fs", "APFS", "-volname", "LiloFull", image])
        try Self.hdiutil(["attach", "-quiet", "-nobrowse", "-noverify", "-noautoopen", "-mountpoint", volume.path, image])
    }

    /// Writes until the volume takes not one byte more.
    func fill() throws {
        let fd = open(filler.path, O_WRONLY | O_CREAT | O_APPEND, 0o600)
        guard fd >= 0 else { throw POSIXError(.init(rawValue: errno) ?? .EIO) }
        defer { close(fd) }
        let buffer = [UInt8](repeating: 0xA5, count: 1 << 20)
        var size = buffer.count
        while size > 0 {
            if buffer.withUnsafeBytes({ write(fd, $0.baseAddress, size) }) < 0 {
                guard errno == ENOSPC else { throw POSIXError(.init(rawValue: errno) ?? .EIO) }
                size /= 2
            }
        }
        fsync(fd)
        XCTAssertThrowsError(try Data([1]).write(to: volume.appending(path: "probe")), "the volume still has room")
    }

    /// Gives the space back, as the user freeing their disk would.
    func free() throws {
        try FileManager.default.removeItem(at: filler)
    }

    func detach() {
        try? Self.hdiutil(["detach", "-quiet", "-force", volume.path])
        try? FileManager.default.removeItem(at: base)
    }

    private static func hdiutil(_ arguments: [String]) throws {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/bin/hdiutil")
        process.arguments = arguments
        try process.run()
        process.waitUntilExit()
        guard process.terminationStatus == 0 else {
            throw NSError(domain: "hdiutil", code: Int(process.terminationStatus), userInfo: [NSLocalizedDescriptionKey: arguments.joined(separator: " ")])
        }
    }
}
