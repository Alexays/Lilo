import Foundation
import GRDB
import os

/// Shared logger for the storage layer.
private let storageLogger = Logger(liloCategory: "storage")

/// Runs a fire-and-forget persistence write, logging any error instead of silently
/// swallowing it. Use where propagating the error to the caller isn't practical but
/// silent data loss must stay visible in the logs.
func loggingPersistenceError(_ operation: String, _ body: () throws -> Void) {
    do {
        try body()
    } catch {
        storageLogger.error("persistence \(operation, privacy: .public) failed: \(error.localizedDescription, privacy: .public)")
    }
}

/// An `asyncWrite` completion that logs a failed write the way `loggingPersistenceError` does.
func loggingPersistenceFailure(_ operation: String) -> @Sendable (Database, Result<Void, Error>) -> Void {
    { _, result in
        if case let .failure(error) = result {
            storageLogger.error("persistence \(operation, privacy: .public) failed: \(error.localizedDescription, privacy: .public)")
        }
    }
}

/// Manages per-profile GRDB database pools.
final class DatabaseManager: @unchecked Sendable {

    /// The global database for profile-level metadata (which profiles exist, last active, etc.).
    private(set) var globalPool: DatabasePool

    let appSupportDirectory: String

    /// WAL keeps the database consistent under synchronous=NORMAL; only the last commits before a
    /// power loss can roll back, and it removes an fsync from every write.
    private static let configuration: Configuration = {
        var config = Configuration()
        config.prepareDatabase { db in try db.execute(sql: "PRAGMA synchronous = NORMAL") }
        return config
    }()

    /// Per-profile database pools, keyed by profile ID. Locked: the launch preload opens pools off the main thread.
    private let profilePools = OSAllocatedUnfairLock<[UUID: DatabasePool]>(initialState: [:])

    /// Where each database found unreadable at open was moved, until `takeMovedAsideDatabases` reports it.
    private let movedAsideDatabases = OSAllocatedUnfairLock<[String]>(initialState: [])

    /// Space kept allocated in the data folder for a launch on a full disk: SQLite cannot open a WAL database without
    /// writing its shared memory file, so a database that fails to open frees it, tries again, then takes back what is left.
    private let reservePath: String
    private static let reserveSize = 4 << 20

    init(appSupportDirectory: String = BuildIdentity.appSupportDirectory) throws {
        self.appSupportDirectory = appSupportDirectory
        reservePath = (appSupportDirectory as NSString).appendingPathComponent("disk-reserve")
        let globalPath = (appSupportDirectory as NSString).appendingPathComponent("global.db")
        try FileManager.default.createDirectory(
            atPath: (globalPath as NSString).deletingLastPathComponent,
            withIntermediateDirectories: true
        )
        let (pool, movedAside) = try Self.openPool(path: globalPath, reserve: reservePath) { try Migrations.migrateGlobal($0) }
        globalPool = pool
        if let movedAside { movedAsideDatabases.withLock { $0.append(movedAside) } }
        Self.growReserve(at: reservePath, takingWhatIsLeft: false)
        // A deleted profile's folder whose detached removal a quit interrupted.
        let profiles = (appSupportDirectory as NSString).appendingPathComponent("Profiles")
        for name in (try? FileManager.default.contentsOfDirectory(atPath: profiles)) ?? [] where name.hasPrefix(".deleted-") {
            let doomed = (profiles as NSString).appendingPathComponent(name)
            Task.detached(priority: .utility) { try? FileManager.default.removeItem(atPath: doomed) }
        }
    }

    /// The databases moved aside since the last call.
    func takeMovedAsideDatabases() -> [String] {
        movedAsideDatabases.withLock { paths in
            defer { paths.removeAll() }
            return paths
        }
    }

    /// Grows the reserve to `reserveSize` by allocating blocks, nothing written; a disk without that room leaves it as
    /// it is until a later launch. `takingWhatIsLeft`, on a full disk, takes all it can in ever smaller pieces.
    private static func growReserve(at path: String, takingWhatIsLeft: Bool) {
        let fd = unsafe open(path, O_RDWR | O_CREAT | O_CLOEXEC, 0o600)
        guard fd >= 0 else { return }
        defer { close(fd) }
        var info = stat()
        guard unsafe fstat(fd, &info) == 0 else { return }
        var size = info.st_size, length = off_t(reserveSize) - size
        while length > 0 {
            var store = fstore_t(fst_flags: UInt32(F_ALLOCATEALL), fst_posmode: F_PEOFPOSMODE, fst_offset: 0, fst_length: length, fst_bytesalloc: 0)
            if unsafe fcntl(fd, F_PREALLOCATE, &store) != -1, ftruncate(fd, size + length) == 0 {
                size += length
                length = min(length, off_t(reserveSize) - size)
            } else if takingWhatIsLeft, length > 16 << 10 {
                length /= 2
            } else {
                break
            }
        }
        if size == 0 { unsafe unlink(path) }
    }

    /// Opens and migrates the database at `path`. A file SQLite reports as corrupt or not a database is
    /// moved aside with its WAL and shared memory files, and a new database takes its place: the app
    /// keeps launching, and the damaged file stays on disk for the user. Any other failure frees the
    /// disk reserve, when there is one, for a second try.
    private static func openPool(
        path: String,
        reserve: String,
        migrate: (DatabasePool) throws -> Void
    ) throws -> (pool: DatabasePool, movedAside: String?) {
        func open() throws -> DatabasePool {
            let pool = try DatabasePool(path: path, configuration: configuration)
            do { try migrate(pool) } catch {
                try? pool.close()
                throw error
            }
            return pool
        }
        do {
            return (try open(), nil)
        } catch let error as DatabaseError where error.resultCode == .SQLITE_CORRUPT || error.resultCode == .SQLITE_NOTADB {
            let stamp = Date().formatted(.iso8601.year().month().day().dateSeparator(.omitted)
                .time(includingFractionalSeconds: false).timeSeparator(.omitted))
            let movedAside = "\(path).corrupt-\(stamp)"
            for suffix in ["", "-wal", "-shm"] where FileManager.default.fileExists(atPath: path + suffix) {
                try FileManager.default.moveItem(atPath: path + suffix, toPath: movedAside + suffix)
            }
            storageLogger.error("moved an unreadable database aside to \(movedAside, privacy: .public): \(error.localizedDescription, privacy: .public)")
            return (try open(), movedAside)
        } catch let error where (try? FileManager.default.removeItem(atPath: reserve)) != nil {
            storageLogger.error("freed the disk reserve after \(error.localizedDescription, privacy: .public)")
            defer { growReserve(at: reserve, takingWhatIsLeft: true) }
            return (try open(), nil)
        }
    }

    /// Get or create the database pool for a specific profile.
    func pool(for profileId: UUID) throws -> DatabasePool {
        let path = (profileDirectory(profileId: profileId) as NSString).appendingPathComponent("lilo.db")
        // Opening stays inside the lock so two threads never open and migrate the same file at once.
        return try profilePools.withLock { pools in
            if let existing = pools[profileId] { return existing }
            try FileManager.default.createDirectory(
                atPath: (path as NSString).deletingLastPathComponent,
                withIntermediateDirectories: true
            )
            let existed = FileManager.default.fileExists(atPath: path)
            let (pool, movedAside) = try Self.openPool(path: path, reserve: reservePath) {
                try Migrations.migrateProfile($0, legacyGlobal: existed ? self.globalPool : nil)
            }
            if let movedAside { movedAsideDatabases.withLock { $0.append(movedAside) } }
            pools[profileId] = pool
            return pool
        }
    }

    /// Clean shutdown: checkpoint WAL and close every pool, each independently so one failing
    /// pool never skips the others.
    func closeForShutdown() {
        var pools: [(name: String, pool: DatabasePool)] = [("global", globalPool)]
        for (profileId, pool) in profilePools.withLock({ $0 }) {
            pools.append(("profile \(profileId.uuidString)", pool))
        }
        for (name, pool) in pools {
            loggingPersistenceError("shutdown.checkpoint[\(name)]") {
                try pool.writeWithoutTransaction { db in
                    try db.execute(sql: "PRAGMA wal_checkpoint(RESTART)")
                }
            }
            loggingPersistenceError("shutdown.close[\(name)]") { try pool.close() }
        }
    }

    /// Delete all data for a profile (database file + directory).
    func deleteProfileData(profileId: UUID) throws {
        // The files go even when the close fails: a deleted profile must not leave its data behind.
        if let pool = profilePools.withLock({ $0.removeValue(forKey: profileId) }) {
            loggingPersistenceError("deleteProfile.close[\(profileId.uuidString)]") { try pool.close() }
        }
        // Renamed away at once so a pool reopened for this id never meets half-deleted files; the slow removal runs detached.
        let dir = profileDirectory(profileId: profileId)
        guard FileManager.default.fileExists(atPath: dir) else { return }
        let doomed = ((dir as NSString).deletingLastPathComponent as NSString).appendingPathComponent(".deleted-\(UUID().uuidString)")
        try FileManager.default.moveItem(atPath: dir, toPath: doomed)
        Task.detached(priority: .utility) { try? FileManager.default.removeItem(atPath: doomed) }
    }

    // MARK: - Paths

    private func profileDirectory(profileId: UUID) -> String {
        let base = (appSupportDirectory as NSString).appendingPathComponent("Profiles")
        return (base as NSString).appendingPathComponent(profileId.uuidString)
    }
}
