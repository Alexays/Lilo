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
    /// The profile's history, bookmarks and favicons.
    let history: LiloCore
    /// Takes each sidebar patch of this profile's tabs, `{"event":"browserStatePatch",...}`, for the window numbered.
    var onSidebarPatch: ((_ window: Int, _ patch: Data) -> Void)?
    private let bookmarkSpotlight: BookmarkSpotlightIndexer
    let downloads: DownloadStore
    let zoom = ZoomStore()
    let sitePermissions: SitePermissionStore
    let extensions: ProfileExtensionRegistry
    let extensionSettings: ExtensionSettingsStore
    /// Set when a window first binds the profile: its extensions restore then, once.
    var extensionsRestoreScheduled = false

    init(
        profileId: UUID, dbManager: DatabaseManager, gapRouter: GapBridgeRouter?,
        tabShare: (bridge: TabShareBridge, frames: TabShareFrameSchemeHandler)? = nil,
        pageBridges: (geolocation: GeolocationBridge, notification: NotificationBridge)? = nil
    ) throws {
        self.profileId = profileId
        pool = try dbManager.pool(for: profileId)
        // Beside the profile database, whose history and bookmark tables its first open moves in.
        let spaces = (try? dbManager.globalPool.read { try Space.fetchAll($0) }) ?? []
        let own = spaces.filter { $0.profileId == profileId }
        history = try LiloCore(directory: URL(filePath: pool.path).deletingLastPathComponent(), legacy: pool, spaces: own)
        history.moveInArchive(
            from: URL(fileURLWithPath: dbManager.appSupportDirectory).appendingPathComponent("ArchivedTabs.json"),
            spaces: Set(own.filter { !$0.isPrivate }.map(\.id)), known: Set(spaces.map(\.id))
        )
        bookmarkSpotlight = BookmarkSpotlightIndexer(core: history, profileId: profileId)
        downloads = DownloadStore(dbPool: pool, profileId: profileId)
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
        history.onChange = { [weak self, weak registry = extensions, weak spotlight = bookmarkSpotlight, profileId] change in
            // A tabs action runs on the main thread and its patches come before its reply, in order.
            if let (window, patch) = LiloCore.sidebarPatch(change) {
                MainActor.assumeIsolated { self?.onSidebarPatch?(window, patch) }
                return
            }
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
    /// A profile no window shows any more was the last one used: it is the unpinned one kept.
    var pinnedProfileIds: Set<UUID> = [] {
        didSet { if let left = oldValue.subtracting(pinnedProfileIds).first { mostRecentUnpinned = left } }
    }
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
