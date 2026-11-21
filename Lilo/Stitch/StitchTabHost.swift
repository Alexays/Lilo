import AppKit

/// The views of web tabs that run on Stitch, keyed by tab id, app-wide like the tabs they serve. Whether a tab runs on
/// Stitch is decided when its page is made: the setting then, read again for each tab that wakes.
@MainActor
final class StitchTabHost {
    private var views: [UUID: StitchTabView] = [:]
    weak var settingsStore: SettingsStore?
    /// The app's data folder: a persistent profile's Stitch cache lives in its folder there.
    var appSupportDirectory = ""
    /// Tabs the user moved back to WebKit, for as long as Lilo runs.
    private var webKitTabIds: Set<UUID> = []

    /// Whether a web tab made now runs on Stitch.
    var isEnabled: Bool { settingsStore?.stitchWebTabs == true && StitchSessionRef.isAvailable }

    func view(for id: UUID) -> StitchTabView? { views[id] }

    /// Whether a page made now for the tab runs on Stitch.
    func runsOnStitch(_ id: UUID) -> Bool { views[id] != nil || (isEnabled && !webKitTabIds.contains(id)) }

    /// The tab's Stitch view in the session of `dataStore`, made empty if it has none; nil when Stitch cannot run.
    func ensureView(for id: UUID, dataStore: WKEngineDataStore) -> StitchTabView? {
        if let view = views[id] { return view }
        let directory = dataStore.identifier.hasPrefix("persistent:") && !appSupportDirectory.isEmpty
            ? URL(fileURLWithPath: appSupportDirectory).appendingPathComponent("Profiles")
                .appendingPathComponent(String(dataStore.identifier.dropFirst("persistent:".count))).appendingPathComponent("Stitch")
            : nil
        guard let session = try? StitchSessionRef.shared(identifier: dataStore.identifier, directory: directory) else { return nil }
        let view = StitchTabView(id: id, session: session)
        views[id] = view
        return view
    }

    /// The tab goes back to WebKit: its Stitch page ends, and its next page is WebKit's.
    func moveToWebKit(_ id: UUID) {
        webKitTabIds.insert(id)
        forget(id)
    }

    func forget(_ id: UUID) {
        guard let view = views.removeValue(forKey: id) else { return }
        view.removeFromSuperview()
        view.close()
    }
}
