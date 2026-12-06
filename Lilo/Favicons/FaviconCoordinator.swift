import WebKit

/// Owns favicon resolution for tabs: the stored icon first, then loading the page's link icons through WebKit with
/// in-flight coalescing per data store and site. A decoded icon goes to the profile's lilo-core off the main actor; the
/// tab write is delegated back via the `applyFavicon` closure (which routes through MainWindowController's runtime/store
/// update).
@MainActor
final class FaviconCoordinator {
    /// A data store and a site: an icon one store loaded never spares another its requests, whose absence a site could
    /// see and use to link two profiles, or a private space to its profile.
    private struct Key: Hashable {
        let partition: UUID
        let site: String
    }

    /// A stored icon still shows past this age, in ms, but is fetched again.
    private static let refetchAge: Double = 4 * 3600 * 1000

    private let store: (_ dataStoreId: UUID) -> (core: LiloCore, partition: String?)?
    private let applyFavicon: (_ tabId: UUID, _ dataURL: String?, _ color: String?, _ iconURL: URL?) -> Void
    private let privateSpaceId: (WKWebsiteDataStore) -> UUID?
    private var inFlight: [Key: Task<LiloCore.Favicon?, Never>] = [:]
    /// Sites where no icon resolved, and when. Without it every page load there would re-request
    /// each icon (a 404 at least).
    private var failedAt: [Key: Date] = [:]
    private static let failureRetryInterval: TimeInterval = 10 * 60

    init(store: @escaping (UUID) -> (core: LiloCore, partition: String?)?, privateSpaceId: @escaping (WKWebsiteDataStore) -> UUID?,
         applyFavicon: @escaping (UUID, String?, String?, URL?) -> Void) {
        self.store = store
        self.privateSpaceId = privateSpaceId
        self.applyFavicon = applyFavicon
    }

    /// The tab's data store: the profile id a persistent store goes by, else the private space owning the ephemeral
    /// one. Nil for a store neither owns, whose tab gets no icon.
    private func partition(of tab: WKWebViewTab) -> UUID? {
        let store = tab.wkWebView.configuration.websiteDataStore
        return store.identifier ?? privateSpaceId(store)
    }

    /// Shows the stored favicon of the tab's site, if any, due for a refetch or not. Returns the icon shown.
    @discardableResult
    func applyCached(from tab: WKWebViewTab) -> LiloCore.Favicon? {
        applyCached(tabId: tab.id, url: tab.currentURL, partition: partition(of: tab))
    }

    /// `applyCached` for a page of any engine: its tab, address and data store.
    @discardableResult
    func applyCached(tabId: UUID, url: URL?, partition: UUID?) -> LiloCore.Favicon? {
        guard let url, let partition, let store = self.store(partition),
              let icon = store.core.favicons(of: [url.absoluteString], partition: store.partition).values.first else { return nil }
        applyFavicon(tabId, icon.dataURL, icon.color.isEmpty ? nil : icon.color, URL(string: icon.iconURL))
        return icon
    }

    /// Resolves the favicon from the link icons WebKit offers for the loaded page: the stored one
    /// first, else the first icon that loads, smallest first among those declared big enough for the
    /// stored size, then undeclared ones (touch icons first), then smaller ones, largest first: a 512px
    /// icon costs tens of KB for a 64px thumbnail. Concurrent loads for one site are coalesced; the
    /// dominant color is computed once.
    func extract(from tab: WKWebViewTab, icons: [WKWebViewTab.LinkIcon]) {
        extract(tabId: tab.id, partition: partition(of: tab), currentURL: { [weak tab] in tab?.currentURL }, icons: icons)
    }

    /// `extract` for a page of any engine: `currentURL` is the page's address now, nil once the page is gone.
    func extract(tabId: UUID, partition: UUID?, currentURL: @escaping () -> URL?, icons: [WKWebViewTab.LinkIcon]) {
        let shown = applyCached(tabId: tabId, url: currentURL(), partition: partition)
        // A site can switch icons (after signing in, say): an icon the page no longer offers is
        // refetched before it is due.
        let offered = shown.map { shown in icons.contains { $0.url.absoluteString == shown.iconURL } } ?? false
        let due = shown.map { Date().timeIntervalSince1970 * 1000 - $0.checked >= Self.refetchAge } ?? true
        let pageURL = currentURL()?.absoluteString
        let site = pageURL.map(LiloCore.siteHost(of:)) ?? ""
        let key = partition.flatMap { site.isEmpty ? nil : Key(partition: $0, site: site) }
        guard let key, let pageURL, let store = self.store(key.partition), due || !offered,
              failedAt[key].map({ Date().timeIntervalSince($0) >= Self.failureRetryInterval }) ?? true,
              !icons.isEmpty else {
            icons.forEach { $0.decide(nil) }
            return
        }

        let fetch: Task<LiloCore.Favicon?, Never>
        if let existing = inFlight[key] {
            icons.forEach { $0.decide(nil) }
            fetch = existing
        } else {
            let wanted = FaviconService.maxFaviconPixels
            let ranked = icons.enumerated().sorted { a, b in
                let (sa, sb) = (a.element.size, b.element.size)
                let (tierA, tierB) = (sa >= wanted ? 0 : sa == 0 ? 1 : 2, sb >= wanted ? 0 : sb == 0 ? 1 : 2)
                if tierA != tierB { return tierA < tierB }
                if sa != sb { return tierA == 0 ? sa < sb : sa > sb }
                if a.element.isTouchIcon != b.element.isTouchIcon { return a.element.isTouchIcon }
                return a.offset < b.offset
            }.map(\.element)
            fetch = Task { @MainActor [weak self] in
                var resolved: LiloCore.Favicon?
                var timedOut = false
                // WebKit may drop a load's callback: past this, the site stops waiting and moves on.
                let deadline = ContinuousClock.now + .seconds(10)
                for icon in ranked {
                    guard resolved == nil else { icon.decide(nil); continue }
                    let (stream, delivery) = AsyncStream.makeStream(of: Data?.self)
                    icon.decide { delivery.yield($0); delivery.finish() }
                    let timeout = Task { try? await Task.sleep(until: deadline); delivery.finish() }
                    var received = stream.makeAsyncIterator()
                    let data = await received.next() ?? nil
                    timeout.cancel()
                    if data == nil, ContinuousClock.now >= deadline { timedOut = true }
                    if let data, !data.isEmpty {
                        resolved = await Self.resolve(data, of: pageURL, from: icon.url, into: store)
                    }
                }
                guard let self else { return nil }
                self.inFlight[key] = nil
                guard let resolved else {
                    // Offline or a slow link is no verdict on the site: retry on its next page load.
                    guard NetworkPathStatus.shared.isSatisfied, !timedOut else { return nil }
                    let now = Date()
                    self.failedAt = self.failedAt.filter { now.timeIntervalSince($0.value) < Self.failureRetryInterval }
                    self.failedAt[key] = now
                    return nil
                }
                self.failedAt[key] = nil
                return resolved
            }
            inFlight[key] = fetch
        }

        Task { @MainActor [weak self] in
            // The tab may have moved to another site while the icon loaded: the store keeps it, the tab does not.
            guard let resolved = await fetch.value, let self, currentURL().map({ LiloCore.siteHost(of: $0.absoluteString) }) == key.site,
                  resolved.dataURL != shown?.dataURL || resolved.color != shown?.color || resolved.iconURL != shown?.iconURL else { return }
            self.applyFavicon(tabId, resolved.dataURL, resolved.color.isEmpty ? nil : resolved.color, URL(string: resolved.iconURL))
        }
    }

    /// Decode, 64px thumbnail, PNG re-encode, base64, dominant color and the store's write run detached: ms-class for
    /// big .ico files.
    private static func resolve(_ data: Data, of pageURL: String, from iconURL: URL,
                                into store: (core: LiloCore, partition: String?)) async -> LiloCore.Favicon? {
        await Task.detached(priority: .utility) { () -> LiloCore.Favicon? in
            guard let icon = FaviconService.encodedFavicon(data: data) else { return nil }
            let color = if let png = icon.png {
                FaviconService.dominantColor(fromPNG: png)
            } else {
                FaviconService.dominantColor(from: icon.dataURL)
            }
            store.core.putFavicon(url: pageURL, partition: store.partition, dataURL: icon.dataURL, color: color, iconURL: iconURL.absoluteString)
            return LiloCore.Favicon(dataURL: icon.dataURL, color: color ?? "", iconURL: iconURL.absoluteString,
                                    checked: Date().timeIntervalSince1970 * 1000)
        }.value
    }
}
