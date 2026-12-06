import Foundation
import GRDB
import WebKit

/// How lilo-core starts a bookmark change, which fires a chrome.bookmarks event.
private let bookmarksChange = Data(#"{"bookmarks":"#.utf8)

/// Everything Lilo keeps per profile: its database and the stores and extension registry built on it.
@MainActor
final class ProfileContext {
    let profileId: UUID
    let pool: DatabasePool
    /// The profile's history and bookmarks.
    let history: LiloCore
    private let bookmarkSpotlight: BookmarkSpotlightIndexer
    let downloads: DownloadStore
    let favicons: FaviconStore
    let zoom = ZoomStore()
    let sitePermissions: SitePermissionStore
    let extensions: ProfileExtensionRegistry
    let extensionSettings: ExtensionSettingsStore
    /// Built when a window first shows the profile; it saves whichever of its spaces windows display.
    var sessionPersistence: SessionPersistence?

    init(
        profileId: UUID, dbManager: DatabaseManager, gapRouter: GapBridgeRouter?,
        tabShare: (bridge: TabShareBridge, frames: TabShareFrameSchemeHandler)? = nil,
        pageBridges: (geolocation: GeolocationBridge, notification: NotificationBridge)? = nil
    ) throws {
        self.profileId = profileId
        pool = try dbManager.pool(for: profileId)
        // Beside the profile database, whose history and bookmark tables its first open moves in.
        history = try LiloCore(directory: URL(filePath: pool.path).deletingLastPathComponent(), legacy: pool)
        bookmarkSpotlight = BookmarkSpotlightIndexer(core: history, profileId: profileId)
        downloads = DownloadStore(dbPool: pool, profileId: profileId)
        favicons = FaviconStore(dbPool: pool)
        zoom.useDatabase(pool)
        sitePermissions = SitePermissionStore(dbPool: pool)
        extensionSettings = ExtensionSettingsStore(pool: pool, profileId: profileId)
        extensions = ProfileExtensionRegistry(
            profileId: profileId,
            extensionStorage: ExtensionStorage(profileId: profileId, dbPool: dbManager.globalPool, profilePool: pool),
            gapRouter: gapRouter,
            tabShare: tabShare,
            pageBridges: pageBridges,
            extensionsBaseDirectory: URL(fileURLWithPath: dbManager.appSupportDirectory)
        )
        // Weak: the indexer holds the store, which holds this closure.
        history.onChange = { [weak registry = extensions, weak spotlight = bookmarkSpotlight, profileId] change in
            if change.starts(with: bookmarksChange) {
                spotlight?.changed()
                Task { @MainActor in
                    if let registry { BookmarksBridgeHandler.emit(change, to: registry) }
                }
                return
            }
            Task { @MainActor in
                if let registry { HistoryBridgeHandler.emit(change, to: registry) }
                NotificationCenter.default.post(name: .historyChanged, object: profileId)
            }
        }
    }
}

/// Profile contexts built on demand. Displayed profiles are pinned; of the others only the most
/// recently requested one is kept, because every live registry keeps extension workers resident.
@MainActor
final class ProfileContextCache {
    private let makeContext: (UUID) throws -> ProfileContext
    private var contexts: [UUID: ProfileContext] = [:]
    private var mostRecentUnpinned: UUID?
    var pinnedProfileIds: Set<UUID> = []
    /// Profiles with a live page, never evicted: WebKit kills the content process of a page whose
    /// extension controller unloads its last context while that page loads a frame.
    var isInUse: (UUID) -> Bool = { _ in false }

    init(makeContext: @escaping (UUID) throws -> ProfileContext) {
        self.makeContext = makeContext
    }

    var allContexts: [ProfileContext] { Array(contexts.values) }

    func existingContext(for profileId: UUID) -> ProfileContext? { contexts[profileId] }

    /// Drops a deleted profile's context and tears its registry down.
    func removeContext(for profileId: UUID) {
        pinnedProfileIds.remove(profileId)
        if mostRecentUnpinned == profileId { mostRecentUnpinned = nil }
        guard let removed = contexts.removeValue(forKey: profileId) else { return }
        removed.extensions.teardown()
    }

    func context(for profileId: UUID) throws -> ProfileContext {
        let context: ProfileContext
        if let cached = contexts[profileId] {
            context = cached
        } else {
            context = try makeContext(profileId)
            contexts[profileId] = context
        }
        if !pinnedProfileIds.contains(profileId) { mostRecentUnpinned = profileId }
        for (id, evicted) in contexts where !pinnedProfileIds.contains(id) && id != mostRecentUnpinned && !isInUse(id) {
            evicted.extensions.teardown()
            contexts.removeValue(forKey: id)
        }
        return context
    }
}
