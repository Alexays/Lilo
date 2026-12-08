import Foundation
@testable import Lilo

/// A unique temporary directory with a folder for settings and one for a profile's stores; `tearDown()` deletes it.
final class TemporaryProfileDatabase {
    private let path: String

    init() throws {
        path = NSTemporaryDirectory() + UUID().uuidString
        for directory in [".settings", ".history"] {
            try FileManager.default.createDirectory(atPath: path + directory, withIntermediateDirectories: true)
        }
    }

    /// The settings of this directory; a store opened again on it needs the last one closed first.
    @MainActor func settingsStore() -> SettingsStore {
        SettingsStore(directory: URL(filePath: path + ".settings"))
    }

    /// The profile's stores of this directory.
    func history() throws -> LiloCore {
        try LiloCore(directory: URL(filePath: path + ".history"))
    }

    func tearDown() {
        for suffix in [".settings", ".history"] {
            try? FileManager.default.removeItem(atPath: path + suffix)
        }
    }
}
