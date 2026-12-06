import Foundation
import GRDB
@testable import Lilo

/// A migrated GRDB pool at a unique temporary path, and a directory beside it for settings; `tearDown()` closes
/// the pool and deletes them.
final class TemporaryProfileDatabase {
    enum Schema {
        case profile
        case global
    }

    let pool: DatabasePool
    private let path: String

    init(schema: Schema = .profile) throws {
        path = NSTemporaryDirectory() + UUID().uuidString + ".db"
        pool = try DatabasePool(path: path)
        switch schema {
        case .profile: try Migrations.migrateProfile(pool)
        case .global: try Migrations.migrateGlobal(pool)
        }
        for directory in [".settings", ".history"] {
            try FileManager.default.createDirectory(atPath: path + directory, withIntermediateDirectories: true)
        }
    }

    /// The settings of this directory; a store opened again on it needs the last one closed first.
    @MainActor func settingsStore() -> SettingsStore {
        SettingsStore(directory: URL(filePath: path + ".settings"), legacy: pool)
    }

    /// The history of this directory, which its first open moves in from the database.
    func history() throws -> LiloCore {
        try LiloCore(directory: URL(filePath: path + ".history"), legacy: pool)
    }

    func tearDown() {
        try? pool.close()
        for suffix in ["", "-wal", "-shm", ".settings", ".history"] {
            try? FileManager.default.removeItem(atPath: path + suffix)
        }
    }
}
