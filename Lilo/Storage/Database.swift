import Foundation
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

/// The app's data folder: the app store, opened with it, and a folder per profile for lilo-core's stores.
final class DatabaseManager: Sendable {
    let appSupportDirectory: String
    let appStore: AppStore
    /// Whether this launch copied the installed Lilo's folder in (false when that failed), nil when it copied nothing.
    let copiedInLilo: Bool?

    /// Opens the app store, moving in the databases the app kept before lilo-core on the first launch that finds them.
    init(appSupportDirectory: String = BuildIdentity.appSupportDirectory) throws {
        self.appSupportDirectory = appSupportDirectory
        try FileManager.default.createDirectory(atPath: appSupportDirectory, withIntermediateDirectories: true)
        // Before any store opens: the copies replace this folder's.
        copiedInLilo = BuildIdentity.liloToCopyIn.flatMap { source -> Bool? in
            do {
                let reply = try ImportFiles.read("lilo.copyIn", [
                    "source": source, "target": appSupportDirectory,
                    // The installed Lilo's WebKit stores, by profile: their cookies are imported, their site storage is not.
                    "webkit": FileManager.default.homeDirectoryForCurrentUser
                        .appendingPathComponent("Library/WebKit/fr.arouillard.lilo/WebsiteDataStore").path(percentEncoded: false)
                ]) as? [String: Any]
                return reply?["skipped"] == nil ? reply?["found"] as? Bool == true : nil
            } catch {
                storageLogger.error("copy from Lilo failed: \(error.localizedDescription, privacy: .public)")
                return false
            }
        }
        appStore = try AppStore(directory: URL(fileURLWithPath: appSupportDirectory))
        do { try appStore.handle("legacy.moveIn") } catch {
            storageLogger.error("app database move failed, kept for the next launch: \(error.localizedDescription, privacy: .public)")
        }
        // A deleted profile's folder whose detached removal a quit interrupted.
        let profiles = (appSupportDirectory as NSString).appendingPathComponent("Profiles")
        for name in (try? FileManager.default.contentsOfDirectory(atPath: profiles)) ?? [] where name.hasPrefix(".deleted-") {
            let doomed = (profiles as NSString).appendingPathComponent(name)
            Task.detached(priority: .utility) { try? FileManager.default.removeItem(atPath: doomed) }
        }
    }

    /// Delete all data for a profile (its directory).
    func deleteProfileData(profileId: UUID) throws {
        // Renamed away at once so a profile reopened for this id never meets half-deleted files; the slow removal runs detached.
        let dir = profileDirectory(for: profileId).path(percentEncoded: false)
        guard FileManager.default.fileExists(atPath: dir) else { return }
        let doomed = ((dir as NSString).deletingLastPathComponent as NSString).appendingPathComponent(".deleted-\(UUID().uuidString)")
        try FileManager.default.moveItem(atPath: dir, toPath: doomed)
        Task.detached(priority: .utility) { try? FileManager.default.removeItem(atPath: doomed) }
    }

    /// The folder lilo-core keeps `profileId`'s stores in.
    func profileDirectory(for profileId: UUID) -> URL {
        URL(fileURLWithPath: appSupportDirectory).appending(path: "Profiles/\(profileId.uuidString)", directoryHint: .isDirectory)
    }
}
