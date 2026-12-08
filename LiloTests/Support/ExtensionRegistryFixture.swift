import Foundation
@testable import Lilo

/// Extension storage over an app store under `directory`, one per directory: a store is opened once.
func makeTestExtensionStorage(profileId: UUID, in directory: URL) throws -> ExtensionStorage {
    ExtensionStorage(profileId: profileId, store: try testAppStore(in: directory))
}

private let testAppStores = NSLock()
nonisolated(unsafe) private var openTestAppStores: [URL: AppStore] = [:]

/// The app store under `directory`, opened on first use and kept for the test run.
func testAppStore(in directory: URL) throws -> AppStore {
    try testAppStores.withLock {
        if let store = openTestAppStores[directory] { return store }
        let folder = directory.appending(path: "app-store", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let store = try AppStore(directory: folder)
        openTestAppStores[directory] = store
        return store
    }
}

/// A registry whose app store and installed extensions both live under `directory`, never the user's
/// real Application Support.
@MainActor
func makeTestExtensionRegistry(profileId: UUID? = nil, in directory: URL) throws -> ProfileExtensionRegistry {
    let profileId = profileId ?? TestProfileIds.next()
    return ProfileExtensionRegistry(
        profileId: profileId,
        extensionStorage: try makeTestExtensionStorage(profileId: profileId, in: directory),
        extensionsBaseDirectory: directory
    )
}

/// Writes a bare MV3 manifest into `directory/directoryName` and returns that folder.
func createMinimalExtension(named directoryName: String, displayName: String = "Test", in directory: URL) throws -> URL {
    let extDir = directory.appendingPathComponent(directoryName)
    try FileManager.default.createDirectory(at: extDir, withIntermediateDirectories: true)
    let manifest = """
    {"manifest_version":3,"name":"\(displayName)","version":"1.0","description":"Test extension"}
    """
    try manifest.write(to: extDir.appendingPathComponent("manifest.json"), atomically: true, encoding: .utf8)
    return extDir
}
