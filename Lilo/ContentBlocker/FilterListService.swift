import Foundation
import os

/// What the content blocker stands down for: whole sites (every request their pages make), and
/// request domains on every page.
struct BlockerAllowlist: Equatable, Sendable {
    var sites: [String] = []
    var domains: [String] = []

    /// Bot-defense and captcha vendors: privacy lists block their sensors as trackers, and a site whose sensor never
    /// reports challenges every visit with a captcha.
    static let botDefenseDomains = [
        "perimeterx.net", "px-cdn.net", "px-cloud.net", "px-client.net", "pxchk.net",
        "datadome.co", "captcha-delivery.com", "arkoselabs.com", "funcaptcha.com", "hcaptcha.com", "challenges.cloudflare.com"
    ]
}

/// Keeps the content blocker's filter lists current: fetched into an HTTP cache, which Stitch's sessions compile them from.
/// A list that fails to fetch keeps its last copy, so blocking never drops to nothing.
@MainActor
final class FilterListService {
    private static let logger = Logger(liloCategory: "filter-lists")

    /// The filter-list categories the user keeps on, and the languages that pick the regional lists.
    struct ListSelection: Equatable, Sendable {
        var trackers = true
        var cookieNotices = true
        var annoyances = false
        var badware = true
        var regional = true
        var languages: [String] = []
    }

    /// Regional ad lists by language code.
    private nonisolated static let regionalLists: [String: String] = [
        "fr": "https://easylist-downloads.adblockplus.org/liste_fr.txt",
        "de": "https://easylist.to/easylistgermany/easylistgermany.txt",
        "it": "https://easylist-downloads.adblockplus.org/easylistitaly.txt",
        "es": "https://easylist-downloads.adblockplus.org/easylistspanish.txt",
        "nl": "https://easylist-downloads.adblockplus.org/easylistdutch.txt",
        "pl": "https://raw.githubusercontent.com/MajkiIT/polish-ads-filter/master/polish-adblock-filters/adblock.txt",
        "ru": "https://easylist-downloads.adblockplus.org/advblock.txt",
        "uk": "https://easylist-downloads.adblockplus.org/advblock.txt",
        "zh": "https://easylist-downloads.adblockplus.org/easylistchina.txt",
        "ja": "https://raw.githubusercontent.com/k2jp/abp-japanese-filters/master/abpjf.txt"
    ]

    /// uBO's own lists: the only ones trusted with the scriptlets that rewrite what pages get.
    nonisolated static let trustedListPrefix = "https://ublockorigin.github.io/uAssetsCDN/filters/"

    /// Lists to fetch, in order. `!#include` is not followed, so uBO lists come with their sublists.
    nonisolated static func sources(for selection: ListSelection) -> [URL] {
        let ubo = trustedListPrefix
        let thirdParty = "https://ublockorigin.github.io/uAssetsCDN/thirdparties/"
        var urls = [ubo + "quick-fixes.txt", "https://easylist.to/easylist/easylist.txt"]
        urls += ["filters", "filters-general", "filters-2020", "filters-2021", "filters-2022", "filters-2023", "filters-2024",
                 "filters-2025", "filters-2026", "ubo-link-shorteners", "resource-abuse"].map { ubo + $0 + ".txt" }
        if selection.regional {
            for language in selection.languages {
                let code = String(language.prefix { $0 != "-" && $0 != "_" }).lowercased()
                if let list = regionalLists[code], !urls.contains(list) { urls.append(list) }
            }
        }
        if selection.trackers { urls += ["https://easylist.to/easylist/easyprivacy.txt", ubo + "privacy.txt"] }
        if selection.badware { urls.append(ubo + "badware.txt") }
        if selection.cookieNotices { urls += [thirdParty + "easylist-cookies.txt", ubo + "annoyances-cookies.txt"] }
        if selection.annoyances {
            urls.append(ubo + "annoyances-others.txt")
            urls += ["easylist-annoyances", "easylist-newsletters", "easylist-notifications", "easylist-social"]
                .map { thirdParty + $0 + ".txt" }
        }
        return urls.compactMap(URL.init(string:))
    }

    /// uBO's quick fixes change several times a day; an unchanged list costs a 304.
    private static let refreshInterval: TimeInterval = 4 * 60 * 60

    /// Read at each refresh: the lists follow the settings.
    var listSelection: @MainActor () -> ListSelection = { ListSelection() }
    /// A refresh fetched the lists: their texts are in the HTTP cache.
    var onListsFetched: (() -> Void)?
    private(set) var isRefreshing = false
    /// The lists the running refresh fetches, and whether the selection changed under it.
    private var refreshingSources: [URL] = []
    private var refreshAgain = false
    /// The last refresh that fetched lists, for the settings page.
    private(set) var status = Status()
    private var refreshTimer: DispatchSourceTimer?
    private var isNetworkRetryScheduled = false

    struct Status: Codable, Equatable {
        var updated: Date?
        var lists = 0
    }

    /// Conditional requests against an on-disk HTTP cache: a list unchanged since the last fetch costs a 304.
    /// Background traffic, kept off Low Data Mode networks: the cached lists keep blocking meanwhile.
    nonisolated static let session: URLSession = {
        let configuration = URLSessionConfiguration.default
        configuration.networkServiceType = .background
        configuration.allowsConstrainedNetworkAccess = false
        configuration.urlCache = URLCache(memoryCapacity: 0, diskCapacity: 120 << 20,
                                          directory: cacheDirectory.appendingPathComponent("filter-lists-http", isDirectory: true))
        return URLSession(configuration: configuration)
    }()

    /// The texts of `sources` as last fetched, from the HTTP cache and never the network; the lists never fetched are
    /// left out. Only uBO's own lists may run its trusted scriptlets; another list cannot claim the trust itself.
    nonisolated static func cachedListTexts(for sources: [URL]) -> [String] {
        guard let cache = session.configuration.urlCache else { return [] }
        return sources.compactMap { url in
            guard let text = cache.cachedResponse(for: URLRequest(url: url)).flatMap({ String(data: $0.data, encoding: .utf8) }) else { return nil }
            if url.absoluteString.hasPrefix(trustedListPrefix) { return "!#trusted on\n" + text + "\n!#trusted off" }
            return text.replacingOccurrences(of: "!#trusted", with: "! #trusted")
        }
    }

    // Test seams: list fetching and network-path reads.
    var fetchList: @Sendable (URL) async -> Bool = { url in
        guard let (_, response) = try? await FilterListService.session.data(from: url) else { return false }
        return (response as? HTTPURLResponse)?.statusCode == 200
    }
    /// Registers the retry only while the path is down: runWhenSatisfied fires at once on a
    /// satisfied path, so registering an online failure would loop the refresh immediately.
    var retryWhenBackOnline: @MainActor (@escaping @MainActor () -> Void) -> Bool = { retry in
        guard !NetworkPathStatus.shared.isSatisfied else { return false }
        NetworkPathStatus.shared.runWhenSatisfied(retry)
        return true
    }

    deinit {
        refreshTimer?.cancel()
    }

    /// Refreshes the lists if they are stale, after the first page loads they would compete with, then every interval.
    func start() {
        status = (try? Data(contentsOf: Self.statusURL)).flatMap { try? JSONDecoder().decode(Status.self, from: $0) } ?? Status()
        let delay: Duration = status.updated == nil ? .zero : .seconds(30)
        Task {
            try? await Task.sleep(for: delay)
            await refreshIfStale()
        }
        let timer = DispatchSource.makeTimerSource(queue: .main)
        timer.schedule(deadline: .now() + Self.refreshInterval, repeating: Self.refreshInterval, leeway: .seconds(600))
        timer.setEventHandler { [weak self] in
            Task { @MainActor in await self?.refreshIfStale() }
        }
        timer.resume()
        refreshTimer = timer
        // Files of the WebKit content rules and scripts the lists were once converted to.
        let directory = Self.cacheDirectory
        Task.detached(priority: .background) {
            for name in ["filter-rules.json", "filter-rules.tag", "filter-generic-cosmetics.json", "filter-site-cosmetics.json", "filter-format",
                         "filter-extension-rules.json", "filter-scriptlets.json", "filter-procedural.json", "filter-rules.meta",
                         "filter-generic-cosmetics.js", "filter-procedural.js", "filter-scriptlets.js", "filter-scripts.key", "BlockerExtension"] {
                try? FileManager.default.removeItem(at: directory.appendingPathComponent(name))
            }
        }
    }

    /// A refresh the user asked for, or a list setting changed: now, whatever the lists' age.
    func refreshNow() async {
        await refresh()
    }

    func refreshIfStale() async {
        if let updated = status.updated, Date().timeIntervalSince(updated) < Self.refreshInterval { return }
        await refresh()
    }

    private func refresh() async {
        let sources = Self.sources(for: listSelection())
        guard !isRefreshing else {
            if sources != refreshingSources { refreshAgain = true }
            return
        }
        isRefreshing = true
        refreshingSources = sources
        defer {
            isRefreshing = false
            if refreshAgain {
                refreshAgain = false
                Task { [weak self] in await self?.refresh() }
            }
        }
        let logger = Self.logger
        let fetch = fetchList
        let fetched = await withTaskGroup(of: Bool.self) { group in
            for url in sources {
                group.addTask {
                    let ok = await fetch(url)
                    if !ok { logger.error("filter list fetch failed: \(url.absoluteString, privacy: .public)") }
                    return ok
                }
            }
            var count = 0
            for await ok in group where ok { count += 1 }
            return count
        }
        guard fetched > 0 else { return scheduleRetryWhenOnline() }
        status = Status(updated: Date(), lists: fetched)
        let status = status
        Task.detached(priority: .utility) {
            loggingPersistenceError("filterCache.writeStatus") {
                try FileManager.default.createDirectory(at: FilterListService.cacheDirectory, withIntermediateDirectories: true)
                try JSONEncoder().encode(status).write(to: FilterListService.statusURL, options: .atomic)
            }
        }
        onListsFetched?()
    }

    /// Every source failing while the network path is down is a connectivity failure; refresh once
    /// when it comes back. Non-network failures wait for the periodic timer instead.
    private func scheduleRetryWhenOnline() {
        guard !isNetworkRetryScheduled else { return }
        isNetworkRetryScheduled = retryWhenBackOnline { [weak self] in
            guard let self else { return }
            self.isNetworkRetryScheduled = false
            Task { await self.refreshIfStale() }
        }
    }

    /// Tests get a scratch directory of their own, so they never read or write the real cache.
    private nonisolated static let cacheDirectory: URL = {
        let fileManager = FileManager.default
        if ProcessInfo.isRunningUnderXCTest {
            return fileManager.temporaryDirectory.appendingPathComponent("LiloTests-\(ProcessInfo.processInfo.processIdentifier)", isDirectory: true)
        }
        return URL(fileURLWithPath: BuildIdentity.appSupportDirectory, isDirectory: true)
    }()
    private nonisolated static var statusURL: URL { cacheDirectory.appendingPathComponent("filter-status.json") }
}
