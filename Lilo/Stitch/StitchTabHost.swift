import AppKit
import LiloCore
import OSLog
import Stitch

/// The views of web tabs, keyed by tab id, app-wide like the tabs they serve. It gives each session the user's settings
/// when the session is made and when they change.
@MainActor
final class StitchTabHost {
    private(set) var views: [UUID: StitchTabView] = [:]
    /// The session history of each open tab whose page was released, as `saveHistory` gave it: the tab's next page is
    /// made from it.
    var histories: [UUID: Data] = [:]
    /// The ids Stitch's extensions know each space's window by.
    var extensionWindowIds: [UUID: Int32] = [:]
    weak var settingsStore: SettingsStore?
    /// The extensions of a profile whose registry is built.
    var registry: ((UUID) -> ProfileExtensionRegistry?)?
    /// The Rust core of a persistent profile, wired for direct history/bookmark extension routing.
    var core: ((UUID) -> LiloCore?)?
    /// Active native `STITCH_VIEW_POPUP` popover controller, if open.
    var activeExtensionPopup: StitchExtensionPopupController?
    /// Optional hook overriding Chrome Web Store install confirmation (used by automated tests).
    var webstoreConfirmHandler: ((ExtensionInstallReview, NSImage?) async -> Bool)?
    /// Optional hook overriding Chrome Web Store CRX download/extract (used by automated tests).
    var webstoreDownloadHandler: ((String) async throws -> URL)?
    /// Optional hook overriding `management.uninstall` confirmation (used by automated tests).
    var managementConfirmHandler: ((String, String) async -> Bool)?
    /// The app's data folder: a persistent profile's Stitch cache lives in its folder there.
    var appSupportDirectory = ""
    /// The persistent profiles prepared this run.
    private var preparedProfiles: Set<String> = []
    static let logger = Logger(liloCategory: "stitch-tab")

    func view(for id: UUID) -> StitchTabView? { views[id] }

    /// Takes every tab but `id` back from the interface `chrome` shows them in.
    func unembed(from chrome: ChromeView, except id: UUID?) {
        for view in views.values where view.id != id && view.embedder === chrome { view.unembed(from: chrome, as: "page") }
    }

    /// The tab's Stitch view in the session of `dataStore`, made empty if it has none; nil when Stitch cannot run.
    func ensureView(for id: UUID, dataStore: WKEngineDataStore, extensions: ProfileExtensionRegistry? = nil, url: URL? = nil) -> StitchTabView? {
        if let view = views[id] { return view }
        let view = makeView(id: id, dataStore: dataStore, extensions: extensions, url: url)
        views[id] = view
        return view
    }

    /// A page outside the tabs (a Little window's, a peek's, a preload), in the session of `dataStore`: the host
    /// releases none of it, and `adopt` makes it a tab's. Nil when Stitch cannot run. A new session connects to the
    /// origin of `url`, the page about to load, while it reads its filter lists.
    func makeView(id: UUID = UUID(), dataStore: WKEngineDataStore, extensions: ProfileExtensionRegistry? = nil, url: URL? = nil) -> StitchTabView? {
        StartupMetrics.markOnce("stitchSessionStart")
        let session: StitchSessionRef
        do {
            session = try self.session(of: dataStore)
        } catch {
            Self.logger.error("stitch session failed to start: \(String(describing: error), privacy: .public)")
            return nil
        }
        if !session.isConfigured {
            session.isConfigured = true
            StartupMetrics.markOnce("stitchSessionCreated")
            settingsStore?.configure(session: session.handle.raw, languages: Array(Locale.preferredLanguages.prefix(16)))
            // Before the filters: the engine drops a preconnect while they compile.
            if let url, url.scheme == "https" || url.scheme == "http" { run { try session.preconnect(url.absoluteString) } }
            applyFilters(to: session, new: true)
            if let extensions { follow(extensions, in: session, isPrivate: !dataStore.identifier.hasPrefix("persistent:")) }
            StartupMetrics.markOnce("stitchSessionConfigured")
        }
        return StitchTabView(id: id, session: session)
    }

    /// `view` becomes the page of the tab of its id, in place of the one it had.
    func adopt(_ view: StitchTabView) {
        // Not `forget`: what lilo-core holds of the tab is the new view's now, its ask included.
        if let old = views[view.id], old !== view { close(old) }
        views[view.id] = view
    }

    /// The profile's session, made now if it has none. Its session cookies come back as the tabs do: unless a launch
    /// opens on no tab.
    func session(of dataStore: WKEngineDataStore) throws -> StitchSessionRef {
        let session = try StitchSessionRef.shared(
            identifier: dataStore.identifier, directory: directory(of: dataStore), restoreSessionCookies: settingsStore?.emptyWindowOnLaunch != true)
        // Its cookie changes and Rust extension host reach the profile's extensions and core from its first use.
        if dataStore.identifier.hasPrefix("persistent:"),
           let profileId = UUID(uuidString: String(dataStore.identifier.dropFirst("persistent:".count))) {
            if session.extensionRegistry == nil { session.extensionRegistry = registry?(profileId) }
            session.attachCore(core?(profileId))
        }
        return session
    }

    /// The folder of a persistent profile's Stitch data, nil for a private one.
    private func directory(of dataStore: WKEngineDataStore) -> URL? {
        guard dataStore.identifier.hasPrefix("persistent:"), !appSupportDirectory.isEmpty else { return nil }
        return URL(fileURLWithPath: appSupportDirectory).appendingPathComponent("Profiles")
            .appendingPathComponent(String(dataStore.identifier.dropFirst("persistent:".count))).appendingPathComponent("Stitch")
    }

    /// Forgets the `kinds` (STITCH_CLEAR_* bits) of the profile's Stitch data of each of `sites` in turn, as
    /// StitchSessionRef.clear: in its running session, taken as it is so a clear never keeps one, else in one opened on
    /// its folder that only the clear holds. A profile that never ran on Stitch has none, and nothing starts for it.
    func clear(_ dataStore: WKEngineDataStore, _ kinds: UInt32, sites: Set<String> = [""], since: Date = .distantPast) async {
        let running = StitchSessionRef.live.first { $0.identifier == dataStore.identifier }
        guard let session = running ?? (directory(of: dataStore).map({ FileManager.default.fileExists(atPath: $0.path) }) == true
            ? try? self.session(of: dataStore) : nil) else { return }
        if running == nil { StitchSessionRef.end(dataStore.identifier) }
        for site in sites { await session.clear(kinds, site: site, since: since) }
    }

    /// Starts a persistent profile's engine once per run, off the main thread, ahead of its first page.
    func prepareSession(of dataStore: WKEngineDataStore) {
        let id = dataStore.identifier
        guard id.hasPrefix("persistent:"), !appSupportDirectory.isEmpty, StitchSessionRef.isAvailable, preparedProfiles.insert(id).inserted,
              !StitchSessionRef.live.contains(where: { $0.identifier == id }) else { return }
        StartupMetrics.markOnce("stitchPrepareStart")
        Task.detached(priority: .userInitiated) { _ = (StitchSessionRef.engine, StitchSessionRef.cookieKey) }
    }

    func forget(_ id: UUID) {
        forget(id, windowClosing: false)
    }

    private func forget(_ id: UUID, windowClosing: Bool) {
        // A tab that never got a page leaves nothing in lilo-core either; a page's own goes as its view closes.
        withUnsafeBytes(of: id.uuid) { unsafe lilo_tab_page_attach($0.baseAddress?.assumingMemoryBound(to: UInt8.self), 0, 0) }
        guard let view = views.removeValue(forKey: id) else { return }
        close(view, windowClosing: windowClosing)
    }

    /// Destroys Stitch pages belonging exclusively to a closing window with `windowClosing = true` so Stitch fires
    /// `tabs.onRemoved({isWindowClosing: true})` and `windows.onRemoved`.
    func forgetForWindowClose(_ ids: [UUID]) {
        for id in ids { forget(id, windowClosing: true) }
    }

    private func close(_ view: StitchTabView, windowClosing: Bool = false) {
        if let chrome = view.embedder { view.unembed(from: chrome, as: "page") }
        view.removeFromSuperview()
        view.close(windowClosing: windowClosing)
    }

    /// The user went past the certificate error of `view`'s page on `host`, the page's own: connections of its session to it
    /// take that leaf from now on.
    func allowCertificate(of view: StitchTabView, host: String) {
        guard !host.isEmpty, host == view.url?.host?.lowercased(), let certificate = view.page?.certificate, certificate.error != 0 else { return }
        settingsStore?.allowCertificate(session: view.session.handle.raw, host: host, error: certificate.error, leaf: certificate.leaf)
        view.reload()
    }

    // MARK: Settings

    /// The filter settings a key names reach every session: a list turned off leaves at once; one turned on comes once
    /// the refresh the change starts has fetched it. The settings store keeps the sessions' other settings in step.
    func settingChanged(_ key: String) {
        if ["contentBlockerAllowedDomains", "contentBlockerEnabled", SettingsStore.hiddenElementsKey].contains(key)
            || SettingsBridgeHandler.filterListKeys.contains(key) {
            filtersChanged()
        }
    }

    /// The filter lists, or the blocker's switches, changed: each session blocks with them again.
    func filtersChanged() {
        for session in StitchSessionRef.live where session.isConfigured { applyFilters(to: session) }
    }

    /// Loads the profile's extensions into the session, and again each time one loads or unloads, once the session is
    /// ready: those loaded now go ahead of the first page, so their content scripts run in it; one loading later waits
    /// for the pages asked for meanwhile, which would otherwise queue behind its load on the engine's thread.
    private func follow(_ registry: ProfileExtensionRegistry, in session: StitchSessionRef, isPrivate: Bool) {
        let sync = { [weak session, weak registry] in
            session?.whenReady { [weak session, weak registry] in
                guard let session, let registry else { return }
                session.setExtensions(registry.stitchExtensions(private: isPrivate))
            }
        }
        serveExtensions(of: registry, in: session)
        sync()
        session.extensionObservers = [Notification.Name.extensionRuntimeLoaded, .extensionDidUnload].map {
            NotificationCenter.default.addObserver(forName: $0, object: registry, queue: .main) { _ in MainActor.assumeIsolated(sync) }
        }
    }

    /// Lilo's filter lists as last fetched, read from their HTTP cache off the main thread, then compiled into the
    /// session; the elements the user hid as cosmetic rules, the allowed domains as exceptions; with the cookie notice
    /// lists, the engine refuses consent prompts itself. Nothing with the blocker off. A `new` session's pages wait for
    /// them, so its first request is already filtered. The bundled snapshot is the floor under them, its tracker hosts
    /// only with the tracker lists: a list not fetched yet (first run, an emptied cache, Low Data Mode) still leaves the
    /// common ad and tracker hosts blocked.
    private func applyFilters(to session: StitchSessionRef, new: Bool = false) {
        guard let settingsStore else { return }
        let enabled = settingsStore.contentBlockerEnabled
        let sources = FilterListService.sources(for: settingsStore.filterListSelection)
        let domains = settingsStore.blockerAllowlist.domains + BlockerAllowlist.botDefenseDomains
        // A hidden element is plain CSS on a host name: only CSS pseudo-classes outside quoted values, no escape that could
        // end a quote early, and none of the sequences a list reads as its own syntax (a scriptlet, another rule, `-ext-`).
        let cssPseudos: Set = [
            "not", "is", "where", "has", "nth-child", "nth-last-child", "nth-of-type", "nth-last-of-type", "first-child",
            "last-child", "only-child", "first-of-type", "last-of-type", "only-of-type", "empty", "root", "scope", "link",
            "visited", "any-link", "target", "lang", "dir", "checked", "disabled", "enabled", "required", "optional",
            "read-only", "read-write", "placeholder-shown", "default", "indeterminate", "before", "after", "marker"
        ]
        let hidden = settingsStore.hiddenElements.filter { $0.key.wholeMatch(of: /[a-z0-9-]+(\.[a-z0-9-]+)*/) != nil }.flatMap { host, selectors in
            selectors.filter { css in
                let unquoted = css.replacing(/"[^"]*"|'[^']*'/, with: "")
                return !css.hasPrefix("^") && !css.contains(where: \.isNewline) && !css.contains("\\")
                    && !["+js(", "{", "}", "##", "#@#", "#?#", "#$#", "[-ext-", "/*"].contains { unquoted.contains($0) }
                    && unquoted.matches(of: /::?([-A-Za-z]+)/).allSatisfy { cssPseudos.contains(String($0.output.1).lowercased()) }
            }.map { host + "##" + $0 }
        }
        let snapshot = Bundle.appResourceURL("bundled-filters", extension: "txt")
        let trackers = settingsStore.filterListSelection.trackers
        let consent: StitchProfileRef.Consent = enabled && settingsStore.filterListSelection.cookieNotices ? .refuse : .off
        let read = { @Sendable () -> ([String], Int) in
            guard enabled else { return ([], 0) }
            var lists = FilterListService.cachedListTexts(for: sources)
            if let snapshot, let text = try? String(contentsOf: snapshot, encoding: .utf8) {
                lists.append(trackers ? text : text.components(separatedBy: "\n! Trackers\n")[0])
            }
            lists.append((hidden + domains.map { "@@||\($0)^" }).joined(separator: "\n"))
            var hasher = Hasher()
            hasher.combine(lists)
            hasher.combine(consent)
            return (lists, hasher.finalize())
        }
        session.filterReads.asked += 1
        let index = session.filterReads.asked
        if new { session.hold() }
        Task {
            let (lists, hash) = await Task.detached(priority: new ? .userInitiated : .utility, operation: read).value
            if index > session.filterReads.applied {
                session.filterReads.applied = index
                if hash != session.filtersHash {
                    let signpost = PerfSignposts.energy.beginInterval("stitchFilters")
                    run { try session.setFilters(lists, consent: consent) }
                    PerfSignposts.energy.endInterval("stitchFilters", signpost)
                    session.filtersHash = hash
                }
            }
            if new {
                StartupMetrics.markOnce("stitchFiltersSet")
                session.release()
            }
        }
    }

    private func run(_ call: () throws -> Void) {
        do {
            try call()
        } catch {
            Self.logger.error("stitch session setting failed: \(String(describing: error), privacy: .public)")
        }
    }
}
