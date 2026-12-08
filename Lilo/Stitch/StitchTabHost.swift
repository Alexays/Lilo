import AppKit
import OSLog
import Stitch

/// The views of web tabs that run on Stitch, keyed by tab id, app-wide like the tabs they serve. Whether a tab runs on
/// Stitch is decided when its page is made: the setting then, read again for each tab that wakes. It gives each
/// session the user's settings when the session is made and when they change.
@MainActor
final class StitchTabHost {
    private(set) var views: [UUID: StitchTabView] = [:]
    /// The ids Stitch's extensions know each space's window by.
    var extensionWindowIds: [UUID: Int32] = [:]
    weak var settingsStore: SettingsStore?
    /// The app's data folder: a persistent profile's Stitch cache lives in its folder there.
    var appSupportDirectory = ""
    /// Tabs the user moved back to WebKit, for as long as Lilo runs.
    private var webKitTabIds: Set<UUID> = []
    /// The leaf certificates the user went past an error for, by host, for as long as Lilo runs.
    private var certificateExceptions: [String: (error: Int32, leaf: [UInt8])] = [:]
    /// The persistent profiles prepared this run, and the WebKit loads of each held until WebKit has its session cookies.
    private var preparedProfiles: Set<String> = []
    private var heldWebKitLoads: [String: [() -> Void]] = [:]
    static let logger = Logger(liloCategory: "stitch-tab")

    /// The settings key of the sites whose tabs always run on WebKit.
    static let webKitSitesKey = "stitchWebKitSites"

    /// Whether a web tab made now runs on Stitch.
    var isEnabled: Bool { settingsStore?.stitchWebTabs == true && StitchSessionRef.isAvailable }

    func view(for id: UUID) -> StitchTabView? { views[id] }

    /// Takes every tab but `id` back from the interface `chrome` shows them in.
    func unembed(from chrome: ChromeView, except id: UUID?) {
        for view in views.values where view.id != id && view.embedder === chrome { view.unembed(from: chrome, as: "page") }
    }

    /// Whether a page made now for the tab runs on Stitch.
    func runsOnStitch(_ id: UUID) -> Bool { views[id] != nil || (isEnabled && !webKitTabIds.contains(id)) }

    /// The sites the user keeps on WebKit, hosts as "example.com".
    var webKitSites: Set<String> {
        guard let json = settingsStore?.get(Self.webKitSitesKey), let data = json.data(using: .utf8),
              let sites = try? JSONDecoder().decode([String].self, from: data) else { return [] }
        return Set(sites)
    }

    /// Whether a page of `url` loads on WebKit by the user's choice for its site or a parent domain.
    func prefersWebKit(_ url: URL?) -> Bool {
        guard var host = url?.host?.lowercased() else { return false }
        let sites = webKitSites
        guard !sites.isEmpty else { return false }
        while true {
            if sites.contains(host) { return true }
            guard let dot = host.firstIndex(of: ".") else { return false }
            host = String(host[host.index(after: dot)...])
        }
    }

    /// Keeps the site of `url` on WebKit from now on, or lets it run on Stitch again.
    func setPrefersWebKit(_ prefers: Bool, for url: URL) {
        guard let host = url.host?.lowercased() else { return }
        var sites = webKitSites
        if prefers { sites.insert(host) } else { sites = sites.filter { $0 != host && !host.hasSuffix("." + $0) } }
        let json = (try? JSONEncoder().encode(sites.sorted())).flatMap { String(data: $0, encoding: .utf8) } ?? "[]"
        settingsStore?.set(Self.webKitSitesKey, value: sites.isEmpty ? "" : json)
    }

    /// The tab's Stitch view in the session of `dataStore`, made empty if it has none; nil when Stitch cannot run. A new
    /// session connects to the origin of `url`, the page about to load, while it reads its filter lists.
    func ensureView(for id: UUID, dataStore: WKEngineDataStore, extensions: ProfileExtensionRegistry? = nil, url: URL? = nil) -> StitchTabView? {
        if let view = views[id] { return view }
        StartupMetrics.markOnce("stitchSessionStart")
        guard let session = try? session(of: dataStore) else { return nil }
        if !session.isConfigured {
            session.isConfigured = true
            StartupMetrics.markOnce("stitchSessionCreated")
            applySettings(to: session)
            applyPolicies(to: session)
            // Before the filters: the engine drops a preconnect while they compile.
            if let url, url.scheme == "https" || url.scheme == "http" { run { try session.preconnect(url.absoluteString) } }
            applyFilters(to: session, new: true)
            if let extensions { follow(extensions, in: session, isPrivate: !dataStore.identifier.hasPrefix("persistent:")) }
            StartupMetrics.markOnce("stitchSessionConfigured")
        }
        let view = StitchTabView(id: id, session: session)
        views[id] = view
        return view
    }

    /// The profile's session, made now if it has none. Its session cookies come back as the tabs do: unless a launch
    /// opens on no tab.
    private func session(of dataStore: WKEngineDataStore) throws -> StitchSessionRef {
        let directory = dataStore.identifier.hasPrefix("persistent:") && !appSupportDirectory.isEmpty
            ? URL(fileURLWithPath: appSupportDirectory).appendingPathComponent("Profiles")
                .appendingPathComponent(String(dataStore.identifier.dropFirst("persistent:".count))).appendingPathComponent("Stitch")
            : nil
        return try StitchSessionRef.shared(
            identifier: dataStore.identifier, directory: directory, restoreSessionCookies: settingsStore?.emptyWindowOnLaunch != true,
            cookies: dataStore.backingStore.httpCookieStore)
    }

    /// Prepares a persistent profile's Stitch once per run, off the main thread: the engine when Stitch tabs are on or
    /// Stitch keeps cookies for the profile, else nothing. With cookies and session cookies restored, it opens the
    /// profile's session for its cookies alone, with no page and no helper, and holds the profile's WebKit loads until
    /// WebKit has the session cookies Stitch restored: a run whose tabs are all on WebKit gets them too.
    func prepareSession(of dataStore: WKEngineDataStore) {
        let id = dataStore.identifier
        guard id.hasPrefix("persistent:"), !appSupportDirectory.isEmpty, preparedProfiles.insert(id).inserted else { return }
        // The file Stitch keeps the profile's cookies in: none, or an empty one, has nothing to restore.
        let cookies = URL(fileURLWithPath: appSupportDirectory).appendingPathComponent("Profiles")
            .appendingPathComponent(String(id.dropFirst("persistent:".count))).appendingPathComponent("Stitch/cookies")
        let restores = settingsStore?.emptyWindowOnLaunch != true
            && ((try? cookies.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0) > 0
        guard StitchSessionRef.isAvailable, restores || isEnabled, !StitchSessionRef.live.contains(where: { $0.identifier == id })
        else { return }
        if restores { heldWebKitLoads[id] = [] }
        StartupMetrics.markOnce("stitchPrepareStart")
        Task { [weak self] in
            await Task.detached(priority: .userInitiated) { _ = (StitchSessionRef.engine, StitchSessionRef.cookieKey) }.value
            guard let self, restores else { return }
            guard let opened = try? session(of: dataStore) else { return releaseWebKitLoads(of: id) }
            StartupMetrics.markOnce("stitchCookieSessionStart")
            opened.whenWebKitHasCookies { [weak self] in self?.releaseWebKitLoads(of: id) }
        }
    }

    /// Runs `load`, a WebKit page's request, once WebKit holds the session cookies the profile's Stitch session
    /// restored: at once for a profile with none.
    func whenWebKitHasStitchCookies(of dataStore: WKEngineDataStore, _ load: @escaping () -> Void) {
        let id = dataStore.identifier
        prepareSession(of: dataStore)
        if heldWebKitLoads[id] != nil {
            heldWebKitLoads[id]?.append(load)
            return
        }
        guard let session = StitchSessionRef.live.first(where: { $0.identifier == id }) else { return load() }
        session.whenWebKitHasCookies(load)
    }

    private func releaseWebKitLoads(of id: String) {
        heldWebKitLoads.removeValue(forKey: id)?.forEach { $0() }
    }

    /// The tab goes back to WebKit: its Stitch page ends, and its next page is WebKit's.
    func moveToWebKit(_ id: UUID) {
        webKitTabIds.insert(id)
        forget(id)
    }

    /// The tab may run on Stitch again: its next page is Stitch's.
    func moveToStitch(_ id: UUID) {
        webKitTabIds.remove(id)
    }

    func forget(_ id: UUID) {
        guard let view = views.removeValue(forKey: id) else { return }
        if let chrome = view.embedder { view.unembed(from: chrome, as: "page") }
        view.removeFromSuperview()
        view.close()
    }

    /// The user went past the certificate error of `view`'s page on `host`: connections to it take that leaf from now on.
    func allowCertificate(of view: StitchTabView, host: String) {
        let host = host.lowercased()
        guard !host.isEmpty, let certificate = view.page?.certificate, certificate.error != 0 else { return }
        certificateExceptions[host] = certificate
        for session in StitchSessionRef.live where session.isConfigured { applyPolicies(to: session) }
        view.reload()
    }

    // MARK: Settings

    /// The settings a key names reach every session.
    func settingChanged(_ key: String) {
        let sessions = StitchSessionRef.live.filter(\.isConfigured)
        guard !sessions.isEmpty else { return }
        switch key {
        case "minimumFontSize": sessions.forEach(applySettings)
        case "httpsOnly", "defaultZoom", "contentBlockerAllowlist": sessions.forEach(applyPolicies)
        default: break
        }
        // A change of lists reaches the sessions once the refresh it starts has fetched them.
        if ["contentBlockerAllowlist", "contentBlockerAllowedDomains", "contentBlockerEnabled"].contains(key) { filtersChanged() }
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

    private func applySettings(to session: StitchSessionRef) {
        run {
            try session.setSettings(languages: Array(Locale.preferredLanguages.prefix(16)), minimumFontSize: Int(settingsStore?.minimumFontSize ?? 0))
        }
    }

    /// The session's own policy (HTTPS, zoom) and each site's: the blocker off for the sites the user turned it off
    /// for, the certificates the user went past.
    private func applyPolicies(to session: StitchSessionRef) {
        guard let settingsStore else { return }
        var own = unsafe StitchSitePolicy()
        own.https = UInt32(settingsStore.httpsOnly ? STITCH_HTTPS_ONLY : STITCH_HTTPS_FIRST)
        let zoom = Int((settingsStore.defaultZoom * 100).rounded())
        own.zoom_percent = zoom == 100 ? 0 : UInt32(min(max(zoom, 25), 500))
        var sites: [String: StitchSitePolicy] = ["": own]
        for site in settingsStore.contentBlockerAllowlist.map({ $0.lowercased() }) {
            sites[site, default: unsafe StitchSitePolicy()].content_filter = UInt32(STITCH_POLICY_OFF)
        }
        for (host, certificate) in certificateExceptions {
            var site = sites[host, default: unsafe StitchSitePolicy()]
            site.certificate_error = certificate.error
            unsafe withUnsafeMutableBytes(of: &site.certificate) { bytes in
                for (index, byte) in certificate.leaf.prefix(32).enumerated() { unsafe bytes[index] = byte }
            }
            sites[host] = site
        }
        for site in session.policySites.subtracting(sites.keys) { run { try session.setSitePolicy(site, nil) } }
        for (site, policy) in sites { run { try session.setSitePolicy(site, policy) } }
        session.policySites = Set(sites.keys)
    }

    /// Lilo's filter lists as last fetched, read from their HTTP cache off the main thread, then compiled into the
    /// session; the user's allowed domains as exceptions. Nothing with the blocker off. A `new` session's pages wait for
    /// them, so its first request is already filtered.
    private func applyFilters(to session: StitchSessionRef, new: Bool = false) {
        guard let settingsStore else { return }
        let enabled = settingsStore.contentBlockerEnabled
        let sources = FilterListService.sources(for: settingsStore.filterListSelection)
        let domains = settingsStore.blockerAllowlist.domains + BlockerAllowlist.botDefenseDomains
        let read = { @Sendable () -> ([String], String) in
            guard enabled else { return ([], "") }
            var lists = FilterListService.cachedListTexts(for: sources)
            guard !lists.isEmpty else { return ([], "") }
            lists.append(domains.map { "@@||\($0)^" }.joined(separator: "\n"))
            return (lists, WKEngineFactory.stableHash8(lists.joined(separator: "\n")))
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
                    run { try session.setFilters(lists) }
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
