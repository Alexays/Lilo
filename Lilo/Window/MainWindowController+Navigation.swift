// Favicon, tab delegate, navigation.

import AppKit
import CryptoKit
import OSLog
import WebKit

// MARK: - Favicon

extension MainWindowController {
    @discardableResult
    func updateRuntimeTab(id: UUID, mutate: (inout Tab) -> Void) -> Tab? {
        guard let (old, new) = context.browserState.updateTab(id: id, mutate: mutate) else { return nil }
        if isVisibleTab(id) {
            tabManager.noteTabUpdated(old: old, new: new)
        }
        return new
    }

    /// Where the icons of `tab`'s space live: a private space keeps its own.
    private func faviconStore(of tab: Tab) -> (spaceId: UUID, store: (core: LiloCore, partition: String?))? {
        guard let spaceId = tab.spaceId ?? context.browserState.owningSpaceId(forTab: tab.id),
              let space = context.spaceManager?.space(with: spaceId), let store = context.faviconStore(for: space.dataStoreId) else { return nil }
        return (spaceId, store)
    }

    /// The icon of `tab`'s site, as lilo-core keeps it.
    func faviconDataURL(of tab: Tab) -> String? {
        guard let url = tab.url?.absoluteString, let store = faviconStore(of: tab)?.store else { return nil }
        return store.core.favicons(of: [url], partition: store.partition).values.first?.dataURL
    }

    /// The icon itself stays in lilo-core, by site: the tab keeps its color and address, and each window showing its space
    /// that lacks the icon gets it.
    func updateTabFavicon(faviconDataURL: String?, dominantColor color: String?, iconURL: URL?, forTabId tabId: UUID) {
        guard faviconDataURL != nil, let tab = tabManager.tab(for: tabId) else { return }
        if tab.faviconURL != iconURL || tab.faviconDominantColor != color,
           let updatedTab = updateRuntimeTab(id: tabId, mutate: { tab in
               tab.faviconURL = iconURL
               tab.faviconDominantColor = color
               // The home page's icon follows its site: signing in can land on another path of the same host.
               let host = tab.url?.host?.lowercased()
               if tab.matchesHomeURL(tab.url) || (host != nil && host == tab.homeURL?.host?.lowercased()) {
                   tab.homeFaviconDominantColor = color
               }
           }) {
            enqueueVisibleTabUpdate(updatedTab)
        }
        guard let url = tab.url?.absoluteString, let (spaceId, store) = faviconStore(of: tab) else { return }
        for window in context.windows.windows(showing: spaceId) {
            let icons = store.core.joinFavicons(of: [url], list: "sidebar", partition: store.partition, window: window.coreWindowNumber)
            guard !icons.isEmpty, let patch = try? JSONSerialization.data(withJSONObject: [
                "event": "browserStatePatch", "changedSpaceId": spaceId.uuidString, "operations": [], "favicons": icons
            ]) else { continue }
            window.sendSidebarPatch(patch)
        }
    }
}

// MARK: - WKWebViewTab.Delegate

extension MainWindowController: WKWebViewTab.Delegate {
    func tab(_ tab: WKWebViewTab, didNavigate event: WKWebViewTab.WebNavigationEvent) {
        let eventURL: URL?
        switch event {
        case .started(let url):
            eventURL = url
            readerModeTabs.remove(tab.id)
        case .committed(let url), .finished(let url):
            eventURL = url
        case .failed(let url, _):
            eventURL = url
        }

        switch event {
        case .committed:
            let committedURL = eventURL ?? tab.currentURL
            tab.zoomSettings = WKWebViewTab.ZoomSettings()
            profileContext?.extensions.access.tabDidCommitNavigation(tab.id, url: committedURL)
            // An agent tab stays at the zoom the agent measures with, whatever this window's profile keeps for the site.
            if !tab.isAgentControlled {
                applyStoredZoom(to: tab, url: committedURL, default: context.settingsStore?.defaultZoom ?? 1)
            }
            if let scheme = committedURL?.scheme, let host = committedURL?.host {
                denyPermissionRequests(forTab: tab.id, notFromOrigin: PermissionOriginKey.build(scheme: scheme, host: host, port: committedURL?.port ?? 0))
            }
        case .failed(_, let error):
            // Private spaces never go through an extension's proxy.
            if let profile = profileContext, !tab.isPrivateBrowsing { context.engineFactory.reportProxyFailure(error, registry: profile.extensions) }
        case .started, .finished: break
        }
        // As in Chrome: a search of the old document ends, closing the find bar unless it opened during the load.
        if tab === tabManager.activeEngineTab {
            let findBarOpen = chromeInteractiveZones.currentZones()["findBar"] != nil
            switch event {
            case .started: findBarOpenAtNavigationStart = findBarOpen
            case .committed where findBarOpen:
                bridgeRouter.send(event: "findPageCommitted", data: ["closeFindBar": findBarOpenAtNavigationStart])
            default: break
            }
        }

        let pageLoaded = tab.hasCommittedContent && !tab.isLoading
        let isProvisional = if case .started = event { true } else { false }
        let updatedTab = updateRuntimeTab(id: tab.id) { t in
            let resolvedURL = eventURL ?? tab.currentURL ?? t.url
            t.url = resolvedURL
            t.title = self.resolvedTabTitle(currentTitle: tab.currentTitle, url: resolvedURL, existingTitle: t.title, pageLoaded: pageLoaded)
            // Until the new page commits, and until it loads when it has no title, the title is the previous page's.
            let titleIsThePages = !isProvisional && (pageLoaded || !(tab.currentTitle ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            if titleIsThePages, t.matchesHomeURL(resolvedURL) {
                t.homeTitle = t.title
            }
            t.isLoading = tab.isLoading && tabManager.warmedTab?.engine !== tab
            t.canGoBack = tab.canGoBack
            t.canGoForward = tab.canGoForward
            if case .committed = event { t.hasBlockedPopup = false }

            switch event {
            case .started, .committed, .finished:
                if case .started = event { t.estimatedProgress = 0 }
                (t.hasNavigationError, t.navigationErrorCode) = (false, 0)
                (t.navigationErrorDomain, t.navigationErrorDescription, t.navigationErrorURL) = ("", "", "")
                t.navigationErrorUsesHSTS = false
                (t.navigationErrorNoCertificate, t.navigationErrorRedirectedFrom) = (false, "")
            case .failed(let url, let error):
                let nsError = error as NSError
                let isError = !WKWebViewTab.shouldIgnoreNavigationFailure(error)
                t.hasNavigationError = isError
                t.navigationErrorCode = isError ? nsError.code : 0
                t.navigationErrorDomain = isError ? nsError.domain : ""
                t.navigationErrorDescription = isError
                    ? Self.certificateRejectionReason(nsError, trust: tab.lastServerTrust) ?? nsError.localizedDescription : ""
                let failedURL = url ?? resolvedURL
                t.navigationErrorURL = isError ? failedURL?.absoluteString ?? "" : ""
                let isTLSError = isError && nsError.domain == NSURLErrorDomain && (-1204 ... -1200).contains(nsError.code)
                t.navigationErrorUsesHSTS = isTLSError && failedURL.map(Self.isKnownHSTSHost) == true
                t.navigationErrorNoCertificate = isTLSError && nsError.userInfo[NSURLErrorFailingURLPeerTrustErrorKey] == nil
                let requested = tab.requestedMainFrameURL
                let wasRedirected = requested?.host.map { $0.lowercased() != failedURL?.host?.lowercased() } ?? false
                t.navigationErrorRedirectedFrom = isError && wasRedirected ? requested?.absoluteString ?? "" : ""
            }
        }
        // Side effect, kept out of the mutate closure above: the closure must stay a pure
        // field mutation the store can run without observable effects.
        switch event {
        case .committed, .finished, .failed:
            tabManager.engineHost.markRestorationFinished(for: tab.id)
            // URL and title are durable: without a save here a crash would restore the tab at the page
            // it was last activated on (debounced, and skipped when nothing durable changed).
            if tab.id == tabManager.activeOpenTabId { publishActiveTab() }
            // The profile's Stitch session reads WebKit's cookies once a load is past its request, which it would slow.
            if let id = tabManager.dataStore?.identifier { StitchSessionRef.live.first { $0.identifier == id }?.startMirroring() }
        case .started:
            break
        }
        if let updatedTab, isVisibleTab(tab.id) {
            enqueueVisibleTabUpdate(updatedTab)
        }

        switch event {
        case .committed:
            recordVisit(of: tab, state: updatedTab)
        case .finished:
            if tab.visitTitleUpdates?.url == tab.currentURL?.absoluteString {
                tab.visitTitleUpdates?.renamableUntil = .now + .seconds(5)
            }
        case .started, .failed:
            break
        }
    }

    /// Records a visit of the tab's page, as Chrome does for every main-frame navigation that commits, same-document ones included.
    /// Private-space, protected-folder and unresolvable-space visits leave no trace (no history, no onVisited).
    func recordVisit(of tab: WKWebViewTab, state: Tab?, renamableUntil: ContinuousClock.Instant? = nil) {
        tab.visitAwaitsShowing = tabManager.warmedTab?.engine === tab
        guard !tab.visitAwaitsShowing else { return }
        tab.visitTitleUpdates = nil
        // Check the visiting tab's own space, which may be a background one; a popup's visit counts as its opener's.
        let visitingTab = state ?? pagePopups[tab.id].flatMap { tabManager.tab(for: $0.openerTabId) }
        let isPublicSpace = (visitingTab?.spaceId ?? littleWindows[tab.id]?.spaceId)
            .flatMap { context.spaceManager?.space(with: $0) }.map { !$0.isPrivate } ?? false
        let isProtected = visitingTab.flatMap { tabManager.protectingFolder(of: $0) } != nil
        guard isPublicSpace, !isProtected, let history = profileContext?.history, let url = tab.currentURL, !url.absoluteString.isEmpty,
              url.scheme == "https" || url.scheme == "http" else { return }
        // A page a terminal's link opened in a peek remembers which terminal: folder and branch.
        let openedFrom = pagePopups[tab.id].flatMap { tabManager.tab(for: $0.openerTabId) }
            .flatMap { opener -> String? in
                guard opener.kind == .terminal else { return nil }
                let folder = opener.cwd.map { URL(fileURLWithPath: $0).lastPathComponent }
                return [folder, opener.gitBranch].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ")
            }
        history.scheduleRecordVisit(url: url.absoluteString, title: tab.currentTitle ?? "", openedFrom: openedFrom)
        tab.visitTitleUpdates = (url.absoluteString, 5, renamableUntil)
    }

    func tab(_ tab: WKWebViewTab, didNavigateWithinPageTo url: URL) {
        recordVisit(of: tab, state: context.browserState.durableTab(for: tab.id)?.tab, renamableUntil: .now + .seconds(5))
    }

    // Even for non-visible tabs (other spaces / not-yet-registered): the favicon is persisted to the
    // store and shown when the tab becomes visible. updateTabFavicon only emits a live UI event for visible tabs.
    func tab(_ tab: WKWebViewTab, offersIcons icons: [WKWebViewTab.LinkIcon]) {
        faviconCoordinator.extract(from: tab, icons: icons)
    }

    func tab(_ tab: WKWebViewTab, didFind result: PageFindController.Result) {
        guard tab === tabManager.activeEngineTab else { return }
        var data: [String: Any] = ["query": result.query, "matchFound": result.matchFound]
        if let index = result.matchIndex, let count = result.matchCount { (data["matchIndex"], data["matchCount"]) = (index, count) }
        bridgeRouter.send(event: "findInPageResult", data: data)
    }

    func tab(_ tab: WKWebViewTab, didUpdateTitle title: String?) {
        let pageTitle = title?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        let updatedTab = updateRuntimeTab(id: tab.id) { t in
            t.title = self.resolvedTabTitle(currentTitle: title, url: tab.currentURL, existingTitle: t.title, pageLoaded: !tab.isLoading)
            if !pageTitle.isEmpty || !tab.isLoading, t.matchesHomeURL(tab.currentURL ?? t.url) {
                t.homeTitle = t.title
            }
        }
        if !pageTitle.isEmpty, let visit = tab.visitTitleUpdates, visit.changesLeft > 0, visit.url == tab.currentURL?.absoluteString,
           visit.renamableUntil.map({ ContinuousClock.now < $0 }) ?? true {
            tab.visitTitleUpdates?.changesLeft -= 1
            profileContext?.history.scheduleUpdateTitle(url: visit.url, title: pageTitle)
        }
        if let updatedTab { enqueueVisibleTabUpdate(updatedTab) }
        if tab.id == tabManager.activeOpenTabId { publishActiveTab() }
    }

    func tab(_ tab: WKWebViewTab, didUpdateURL url: URL?) {
        pagePopups[tab.id]?.refreshHost()
        littleWindows[tab.id]?.refreshAddress()
        var shouldRefreshFavicon = false
        let updatedTab = updateRuntimeTab(id: tab.id) { t in
            let previousURL = t.url
            let resolvedURL = url ?? tab.currentURL ?? t.url
            if resolvedURL == nil || previousURL?.host?.lowercased() != resolvedURL?.host?.lowercased() {
                t.faviconDominantColor = nil
                t.faviconURL = nil
                shouldRefreshFavicon = resolvedURL != nil
            }
            t.url = resolvedURL
            if t.title.isEmpty || t.title == Tab.placeholderTitle {
                t.title = Tab.fallbackTitle(for: resolvedURL)
            }
        }
        if let updatedTab {
            enqueueVisibleTabUpdate(updatedTab)
            if tab.id == tabManager.activeOpenTabId { syncPageBar() }

            if isVisibleTab(tab.id), shouldRefreshFavicon {
                faviconCoordinator.applyCached(from: tab)
            }
        }
    }

    func tab(
        _ tab: WKWebViewTab, authenticateProxy challenge: URLAuthenticationChallenge,
        completion: @escaping @MainActor (_ answer: (URLSession.AuthChallengeDisposition, URLCredential?)?) -> Void
    ) {
        guard let registry = profileContext?.extensions, registry.hasLoadedExtensions else { return completion(nil) }
        context.engineFactory.authenticateProxy(
            challenge, url: tab.currentURL, tab: tabManager.engineHost.tabAdapter(for: tab.id), registry: registry, completion: completion
        )
    }

    func tab(_ tab: WKWebViewTab, shouldAllowInsecureServerTrust trust: SecTrust, forHost host: String, port: Int) -> Bool {
        let key = "\(host.lowercased()):\(port)"
        let exceptions = context.engineFactory.insecureTrustExceptions(for: tab.wkWebView.configuration.websiteDataStore)
        guard let expected = exceptions[key] as? String, let fingerprint = Self.leafCertificateFingerprint(trust) else { return false }
        // Recorded without a certificate in hand: bind the exception to the first one presented.
        if expected.isEmpty {
            exceptions[key] = fingerprint
            return true
        }
        return expected == fingerprint
    }

    /// Records a user-approved certificate exception for `host` in the active tab's profile or private Space (on the
    /// failed URL's port, pinned to the certificate that failed) and reloads so the page can load.
    func allowInsecureTrust(forHost host: String) {
        if let view = tabManager.activeStitchView { return tabManager.stitchTabs.allowCertificate(of: view, host: host) }
        let normalized = host.lowercased()
        var hostURL = URLComponents()
        (hostURL.scheme, hostURL.host) = ("https", normalized)
        // As in Chrome, a host that requires HTTPS (HSTS) gets no exception, whatever the error page asks.
        guard !normalized.isEmpty, hostURL.url.map(Self.isKnownHSTSHost) == false, let activeTab = tabManager.activeTab, let engineTab = tabManager.activeEngineTab else { return }
        let failedURL = URL(string: activeTab.navigationErrorURL) ?? activeTab.url
        let exceptions = context.engineFactory.insecureTrustExceptions(for: engineTab.wkWebView.configuration.websiteDataStore)
        exceptions["\(normalized):\(failedURL?.port ?? 443)"] = engineTab.lastServerTrust.flatMap(Self.leafCertificateFingerprint) ?? ""
        tabManager.reloadActiveTab()
    }

    static func leafCertificateFingerprint(_ trust: SecTrust) -> String? {
        guard let leaf = (SecTrustCopyCertificateChain(trust) as? [SecCertificate])?.first else { return nil }
        return SHA256.hash(data: SecCertificateCopyData(leaf) as Data).map { unsafe String(format: "%02x", $0) }.joined()
    }

    /// `Boolean _CFNetworkIsKnownHSTSHostWithSession(CFURLRef, CFURLStorageSessionRef)`, as WebKit's CFNetworkSPI.h declares it.
    private typealias IsKnownHSTSHost = @convention(c) (CFURL, OpaquePointer?) -> DarwinBoolean

    /// CFNetwork's HSTS lookup; private, so false when missing. Without a storage session it answers the preload
    /// list, not the hosts a profile's pages set HSTS for: those live in WebKit's network process.
    private static let isKnownHSTSHost: (URL) -> Bool = {
        guard let symbol = unsafe dlsym(UnsafeMutableRawPointer(bitPattern: -2), "_CFNetworkIsKnownHSTSHostWithSession") else { return { _ in false } }
        let lookup = unsafe unsafeBitCast(symbol, to: IsKnownHSTSHost.self)
        return { lookup($0 as CFURL, nil).boolValue }
    }()

    /// macOS's reason for a failed navigation's TLS error: the certificates it blames, else the TLS layer's status.
    static func certificateRejectionReason(_ error: NSError, trust: SecTrust?) -> String? {
        guard error.domain == NSURLErrorDomain, (-1204 ... -1200).contains(error.code) else { return nil }
        if let trust {
            // Local checks only: this runs on the main thread, and the network process has already fetched what it could.
            SecTrustSetNetworkFetchAllowed(trust, false)
            var reason: CFError?
            if unsafe !SecTrustEvaluateWithError(trust, &reason), let reason { return (reason as Error).localizedDescription }
        }
        guard let status = error.userInfo[NSUnderlyingErrorKey] as? NSError, status.domain == NSOSStatusErrorDomain,
              let code = OSStatus(exactly: status.code), let message = SecCopyErrorMessageString(code, nil) as String? else { return nil }
        return "\(error.localizedDescription) (\(message), \(code))"
    }

    func tab(_ tab: WKWebViewTab, didUpdateLoading isLoading: Bool) {
        updateAndEmit(tab.id) { t in t.isLoading = isLoading && self.tabManager.warmedTab?.engine !== tab }
        // The hidden-window freeze skips loading engines.
        if !isLoading { context.hiddenSpaceLifecycle.scheduleHiddenRefreeze() }
    }

    func tabDidWake(_ tab: WKWebViewTab) {
        context.hiddenSpaceLifecycle.scheduleHiddenRefreeze()
    }

    func tab(_ tab: WKWebViewTab, didUpdateNotSecure isNotSecure: Bool) {
        pagePopups[tab.id]?.refreshHost()
        updateAndEmit(tab.id) { t in t.isNotSecure = isNotSecure }
    }

    func tab(_ tab: WKWebViewTab, didUpdateProgress progress: Double) {
        let progressUpdateStart = DispatchTime.now().uptimeNanoseconds
        defer {
            StartupMetrics.recordDurationSample("progressUpdate", startUptime: progressUpdateStart)
            StartupMetrics.recordProgressUpdateSample()
        }
        // Only the address bar draws progress, and only the active tab's: a background load keeps just
        // its final value, and activation reads the live one off the engine.
        guard tab.id == tabManager.activeOpenTabId else {
            PerfSignposts.energy.emitEvent("progress", "dropped")
            if progress >= 1 { updateRuntimeTab(id: tab.id) { t in t.estimatedProgress = progress } }
            return
        }
        // The bar cannot show steps finer than this; a load's start and end always ship.
        let fineStep = progress > 0 && progress < 1
            && abs(progress - tabManager.runtimeOverlay.estimatedProgress(of: tab.id)) < 0.05
        PerfSignposts.energy.emitEvent("progress", "\(fineStep ? "dropped" : "sent")")
        guard !fineStep else { return }
        updateAndEmit(tab.id) { t in t.estimatedProgress = progress }
    }

    func tab(_ tab: WKWebViewTab, didUpdateCanGoBack canGoBack: Bool) {
        updateAndEmit(tab.id) { t in t.canGoBack = canGoBack }
    }

    func tab(_ tab: WKWebViewTab, didUpdateCanGoForward canGoForward: Bool) {
        updateAndEmit(tab.id) { t in t.canGoForward = canGoForward }
    }

    func tab(_ tab: WKWebViewTab, didUpdatePageColor color: String?) {
        setPageColor(color, ofTab: tab.id)
    }

    func setPageColor(_ color: String?, ofTab id: UUID) {
        updateAndEmit(id) { t in t.pageColor = color }
        if id == tabManager.activeOpenTabId { syncPageBar() }
    }

    func tab(_ tab: WKWebViewTab, didCreateNewTab url: URL?, inBackground: Bool) {
        // An agent's new tab joins its folder in the background: the user's shown tab stays put.
        guard !tab.isAgentControlled else {
            context.agentControl.openTab(from: tab, url: url)
            return
        }
        // A Little window's new tab is another Little window, not a tab of the window behind.
        if let little = littleWindows[tab.id] {
            openLittleWindow(url: url, opener: little)
            return
        }
        // Right after the page, in its folder, as in Chrome; consecutive links of the page keep their order.
        let previous = lastTabOpenedFromLink.flatMap { $0.openerId == tab.id ? sidebarItemBeside($0.tabId) : nil }
        let beside = previous ?? sidebarItemBeside(tab.id)
        guard let created = createTabStateFirst(
            url: url,
            activate: !inBackground,
            opener: tab.id,
            sidebarParentFolderId: beside?.parentFolderId,
            sidebarSection: beside?.section,
            sidebarIndex: beside.map { $0.sortOrder + 1 }
        ) else { return }
        lastTabOpenedFromLink = (tab.id, created.id)
        tabManager.engineTab(for: created.id)?.isOpenedByPage = true
        if inBackground { noteBackgroundTab(created.id) }
        guard let url else { return }
        reportCreatedNavigationTarget(from: tab.id, to: created.id, url: url)
    }

    var searchEngineName: String { SearchQueryBridgeHandler.searchEngine(settings: context.settingsStore).name }

    func tab(_ tab: WKWebViewTab, searchWebFor text: String) {
        self.tab(tab, didCreateNewTab: URL(string: SearchQueryBridgeHandler.searchURL(for: text, settings: context.settingsStore)), inBackground: false)
    }

    var imageSearchEngineName: String { SearchQueryBridgeHandler.imageSearchEngine(settings: context.settingsStore).name }

    func tab(_ tab: WKWebViewTab, searchImage url: URL) {
        let template = SearchQueryBridgeHandler.imageSearchEngine(settings: context.settingsStore).urlTemplate
        self.tab(tab, didCreateNewTab: URL(string: SearchQueryBridgeHandler.searchURL(for: url.absoluteString, template: template)), inBackground: false)
    }

    func tab(_ tab: WKWebViewTab, openAgentPopupWith configuration: WKWebViewConfiguration, url: URL?) -> WKWebView? {
        context.agentControl.openTab(from: tab, url: url, configuration: configuration)
    }

    /// `webNavigation.onCreatedNavigationTarget` for a page that opened `url` in a new tab.
    private func reportCreatedNavigationTarget(from sourceId: UUID, to tabId: UUID, url: URL) {
        guard let registry = profileContext?.extensions else { return }
        let ids = registry.gapEvents.listeners(
            among: registry.extensionIds(withPermission: "webNavigation"), namespace: "webNavigation", event: "onCreatedNavigationTarget"
        )
        guard !ids.isEmpty, let sourceAdapter = tabManager.tabAdapter(for: sourceId), let targetAdapter = tabManager.tabAdapter(for: tabId) else { return }
        let timeStamp = Date().timeIntervalSince1970 * 1000
        registry.emitPositioned("webNavigation", "onCreatedNavigationTarget", to: ids) { extensionId in
            guard let source = registry.tabPosition(of: sourceAdapter, extensionId: extensionId),
                  let target = registry.tabPosition(of: targetAdapter, extensionId: extensionId) else { return nil }
            return ["source": source, "tab": target, "url": url.absoluteString, "timeStamp": timeStamp]
        }
    }

    func tab(_ tab: WKWebViewTab, openLinkInNewPrivateSpace url: URL) { openLinkInNewPrivateSpace(url) }

    func openLinkInNewPrivateSpace(_ url: URL) {
        do {
            // createSpace activates the new space synchronously (through switchToSpace),
            // so the tab below lands in it.
            try createSpace(name: "Private".localized, icon: "🕶️", color: "#5865f2", isPrivate: true, targetProfileId: nil)
            let created = createTabStateFirst(url: url, activate: true)
            created.flatMap { tabManager.engineTab(for: $0.id) }?.isOpenedByPage = true
        } catch {
            Self.logger.error("open link in new private space failed: \(error.localizedDescription, privacy: .public)")
        }
    }
    func tab(_ tab: WKWebViewTab, openLinkInNewWindow url: URL) {
        guard let spaceId = tabManager.currentSpaceId else { return }
        context.openWindow(on: spaceId, opening: .urls([url]))
    }
    func tab(_ tab: WKWebViewTab, openLinkInSplitView url: URL) {
        guard (tabManager.activeSplit?.layout.paneIds.count ?? 0) < SplitLayout.maxPanes else { return NSSound.beep() }
        splitURL(url, at: tab.id, side: .edge(vertical: false, before: false))
    }
    func tab(_ tab: WKWebViewTab, openLinkInLittleWindow url: URL) {
        openLittleWindow(url: url, opener: littleWindows[tab.id])
        NSApp.activate(ignoringOtherApps: true)
    }
    func tabOffersSplitView(_ tab: WKWebViewTab) -> Bool {
        tab.id == tabManager.activeOpenTabId || tabManager.activeSplit?.layout.paneIds.contains(tab.id) == true
    }
    /// Never from a private Space: a Little window outlives it and loads in a shared Space's profile.
    func tabOffersLittleWindow(_ tab: WKWebViewTab) -> Bool {
        let spaceId = littleWindows[tab.id]?.spaceId ?? tabManager.tab(for: tab.id)?.spaceId
        return spaceId.flatMap { context.spaceManager?.space(with: $0) }?.isPrivate == false
    }
    var prefersSingleWindow: Bool { context.settingsStore?.singleWindow == true }
    func tabDidRequestClose(_ tab: WKWebViewTab) {
        if tab.id == sidePanel.engineId { return sidePanel.closePanel() }
        if let little = littleWindows[tab.id] { return little.window.close() }
        if let popup = pagePopups[tab.id] { popup.close() } else { closeTabStateFirst(id: tab.id) }
    }

    func tab(_ tab: WKWebViewTab, didStartDownload download: WKDownload) {
        if let store = downloadStore(of: tab) {
            context.downloadManager.startDownload(download, in: store, privateSpaceId: privateSpaceId(of: tab))
        } else {
            download.cancel { _ in }
        }
        // A target=_blank download link leaves a tab that never shows a page; the download outlives the web view.
        closeIfOpenedForNothing(tab)
    }

    /// Closes a tab, popup or little window a page opened whose first navigation left for a download or another app, as Chrome does.
    /// Deferred so the web view is not torn down inside the WebKit callback. A tab the user typed the URL into stays. True when it closes.
    @discardableResult
    func closeIfOpenedForNothing(_ tab: WKWebViewTab) -> Bool {
        let tabId = tab.id
        guard !tab.hasCommittedContent, littleWindows[tabId] != nil || pagePopups[tabId] != nil || tab.isOpenedByPage else { return false }
        DispatchQueue.main.async { [weak self] in
            if let little = self?.littleWindows[tabId] { return little.window.close() }
            if let popup = self?.pagePopups[tabId] { popup.close() } else if tab.isOpenedByPage { self?.closeTabStateFirst(id: tabId, undoable: false) }
        }
        return true
    }

    func tab(_ tab: WKWebViewTab, requestPermission type: String, forOrigin origin: String, completion: @escaping (Bool) -> Void) {
        if let storedDecision = storedPermissionDecision(type: type, origin: origin, tabId: tab.id) {
            completion(storedDecision)
            return
        }
        if context.settingsStore?.refusesPermissionRequests(type) != false { return completion(false) }

        let remember: (Bool) -> Void = { [weak self] granted in
            completion(granted)
            self?.rememberPermission(origin: origin, type: type, granted: granted, tabId: tab.id)
        }
        if let little = littleWindows[tab.id] {
            return PagePopupController.askPermission(type, for: tab, in: little.window, completion: remember)
        }
        guard let popup = pagePopups[tab.id] else {
            return enqueuePermissionRequest(tabId: tab.id, type: type, origin: origin, completion: completion)
        }
        // A popup window asks in a sheet of its own; a peek through its opener tab's prompt, drawn over it.
        let asked = popup.askPermission(type, completion: remember)
        if !asked { enqueuePermissionRequest(tabId: popup.openerTabId, type: type, origin: origin, completion: completion) }
    }

    func tab(_ tab: WKWebViewTab, didHoverLink href: String?) {
        // The link readout sits at the bottom of the browser's content, not of a popup.
        if pagePopups[tab.id] == nil, littleWindows[tab.id] == nil { sendHoveredLink(href ?? "") }
        // A hovered link is the likeliest next navigation: warm its connection so the click skips
        // DNS and the TLS handshake. Once per host; the page's own host is already connected.
        if let href, let url = URL(string: href), url.scheme == "https" || url.scheme == "http",
           let host = url.host, host != lastPreconnectedHost, host != tab.currentURL?.host {
            lastPreconnectedHost = host
            tab.preconnect(to: url)
        }
    }

    func sendHoveredLink(_ href: String) {
        guard href != lastHoveredLinkHref else { return }
        lastHoveredLinkHref = href
        bridgeRouter.send(latest: "hoveredLinkChanged", data: ["href": href])
    }

    func tab(_ tab: WKWebViewTab, didChangeResponsive responsive: Bool) {
        sendPageResponsiveness(tabId: tab.id, url: tab.currentURL, responsive: responsive)
    }

    /// `host` is what the content blocker's allowed sites hold; `site`, the registrable domain a repeat is told by.
    func sendPageResponsiveness(tabId: UUID, url: URL?, responsive: Bool) {
        guard pagePopups[tabId] == nil, littleWindows[tabId] == nil else { return }
        let host = url?.host()?.lowercased() ?? ""
        bridgeRouter.send(event: "pageResponsivenessChanged", data: [
            "tabId": tabId.uuidString,
            "responsive": responsive,
            "host": host.hasPrefix("www.") ? String(host.dropFirst(4)) : host,
            "site": host.isEmpty ? "" : CookiesBridgeHandler.registrableDomain(of: host)
        ])
    }

    /// Marks the tab as waiting for the user, like a terminal waiting for an answer.
    func tab(_ tab: WKWebViewTab, didUpdateAwaitingDialog isAwaiting: Bool) {
        enqueueVisibleTabUpdate(updateRuntimeTab(id: tab.id) { $0.awaitingInputSince = isAwaiting ? Date() : nil })
    }

    func tab(_ tab: WKWebViewTab, didUpdateTrackersBlocked count: Int) {
        guard tabManager.activeEngineTab === tab else { return }  // badge tracks the active tab only
        bridgeRouter.send(latest: "trackersBlockedChanged", data: ["count": count])
    }

    func tab(_ tab: WKWebViewTab, storedPermissionDecisionFor type: String, origin: String) -> Bool? {
        storedPermissionDecision(type: type, origin: origin, tabId: tab.id)
    }

    func tabDidBlockPopup(_ tab: WKWebViewTab) {
        updateAndEmit(tab.id) { $0.hasBlockedPopup = true }
    }

    /// The active page's site opens windows without a click from now on; the page has to try again, since neither engine
    /// offers back a window it was refused.
    func allowPopupsForActiveTab() {
        let stitch = tabManager.activeTab?.isOnStitch == true ? tabManager.activeStitchView : nil
        let page = stitch.map { ($0.id, $0.url) } ?? tabManager.activeEngineTab.map { ($0.id, $0.currentURL) }
        guard let (id, url) = page, let origin = PermissionOriginKey.of(url) else { return }
        rememberPermission(origin: origin, type: "popups", granted: true, tabId: id)
        updateAndEmit(id) { $0.hasBlockedPopup = false }
    }

    func tab(_ tab: WKWebViewTab, allowsJavaScriptAt url: URL) -> Bool {
        guard let profile = profileContext else { return true }
        return context.engineFactory.contentSettingsHandler.extensionSetting(
            "javascript", primary: url, settings: profile.extensionSettings, registry: profile.extensions, isPrivate: tab.isPrivateBrowsing
        ) != "block"
    }

    /// The user's stored decision, unless an extension's chrome.contentSettings rule takes precedence
    /// ("ask" prompts whatever the user chose before). Camera and microphone are decided together. A private space inherits
    /// only the profile's blocks and keeps its own answers for its life.
    func storedPermissionDecision(type: String, origin: String, tabId: UUID?) -> Bool? {
        let space = permissionSpace(forTab: tabId)
        let isPrivate = space?.isPrivate ?? false
        let store = sitePermissions(of: space)
        let decisions: [Bool?] = (type == "camera and microphone" ? ["camera", "microphone"] : [type]).map { type in
            let rule = profileContext.flatMap { profile in
                URL(string: origin).flatMap {
                    context.engineFactory.contentSettingsHandler.extensionSetting(
                        type, primary: $0, settings: profile.extensionSettings, registry: profile.extensions, isPrivate: isPrivate
                    )
                }
            }
            switch rule {
            case "allow": return true
            case "block": return false
            case "ask": return nil
            default:
                let stored = store?.permission(origin: origin, type: type)
                guard let space, isPrivate, stored != false else { return stored }
                return context.privateSitePermissions[space.id]?["\(type) \(origin)"]
            }
        }
        if decisions.contains(false) { return false }
        return decisions.allSatisfy { $0 == true } ? true : nil
    }

    func tabRequestsForeground(_ tab: WKWebViewTab) {
        // An agent never brings Lilo forward over what the user is doing.
        guard !tab.isAgentControlled else { return }
        if let popup = pagePopups[tab.id] { return focusPagePopup(popup) }
        if let little = littleWindows[tab.id] {
            little.window.makeKeyAndOrderFront(nil)
            return NSApp.activate()
        }
        // The tab may live in a Space this window is not showing: WebKit's return from PiP waits for it to show.
        switchToRecentTab(tab.id)
        window?.makeKeyAndOrderFront(nil)
        // The request usually arrives while another app is frontmost (a PiP return click, a
        // notification-driven focus): ordering the window front within an inactive app isn't visible.
        NSApp.activate()
    }

    func tab(_ tab: WKWebViewTab, saveData data: Data, suggestedFilename: String, mimeType: String, originatingURL: URL) {
        guard let store = downloadStore(of: tab) else { return }
        context.downloadManager.saveData(
            data, suggestedFilename: suggestedFilename, mimeType: mimeType, originatingURL: originatingURL,
            webView: tab.wkWebView, in: store, privateSpaceId: privateSpaceId(of: tab)
        )
    }

    /// The tab's space id when it browses privately, so its downloads and zoom levels can be forgotten with the space.
    func privateSpaceId(of tab: WKWebViewTab) -> UUID? {
        guard tab.isPrivateBrowsing else { return nil }
        return tabManager.tab(for: tab.id)?.spaceId ?? tabManager.currentSpaceId
    }

    /// Sets the zoom the window's profile, or the tab's private space over it, keeps for `url`'s site, else `defaultZoom`.
    func applyStoredZoom(to engine: WKWebViewTab, url: URL?, default defaultZoom: Double) {
        guard let core = profileContext?.history else { return }
        let partition = privateSpaceId(of: engine)?.uuidString
        engine.setPageZoom(url?.host.flatMap { core.zoom(forHost: $0, partition: partition) } ?? defaultZoom)
    }

    /// The downloads of the tab's own profile, not the window's: a tab of a background Space may belong to another.
    private func downloadStore(of tab: WKWebViewTab) -> DownloadStore? {
        let profileId = (tabManager.tab(for: tab.id)?.spaceId).flatMap { context.spaceManager?.space(with: $0)?.profileId }
        guard let profileId, profileId != profileContext?.profileId else { return profileContext?.downloads }
        return try? context.profileContexts.context(for: profileId).downloads
    }

    func tabRequestsBookmark(_ tab: WKWebViewTab) {
        // Bookmarks are tabs: a popup's page becomes the active tab first.
        pagePopups[tab.id]?.openAsTab()
        littleWindows[tab.id].map { moveLittleWindow($0, toSpace: $0.spaceId) }
        bookmarkCurrentTab(nil)
    }

    func tab(_ tab: WKWebViewTab, launchExternalURL url: URL, fromOrigin origin: String?, userInitiated: Bool) {
        // One prompt at a time per tab: AppKit would queue every other one behind it.
        guard !externalAppPromptTabs.contains(tab.id) else { return }
        let closesTab = closeIfOpenedForNothing(tab)
        let origin = origin ?? "unknown"
        let scheme = url.scheme?.lowercased() ?? ""
        // Per scheme, as in Chrome: letting a site open Zoom does not let it open every other app.
        let type = "external-scheme:\(scheme)"
        if let decision = storedPermissionDecision(type: type, origin: origin, tabId: tab.id) {
            if decision { NSWorkspace.shared.open(url) }
            return
        }
        // A mail link the user follows opens the mail app at once, as in Chrome and Safari.
        if scheme == "mailto", userInitiated {
            NSWorkspace.shared.open(url)
            return
        }
        // The prompt is a sheet on the window showing the page, or the opener's when the page's tab closes; a background tab
        // or a hidden peek has no surface to ask from.
        let sheetWindow = if closesTab {
            window
        } else if let popup = pagePopups[tab.id] {
            unsafe popup.window ?? (popup.peekView?.superview != nil ? window : nil)
        } else {
            littleWindows[tab.id]?.window ?? (isVisibleTab(tab.id) ? window : nil)
        }
        guard let sheetWindow else { return }
        let appName = NSWorkspace.shared.urlForApplication(toOpen: url)?.deletingPathExtension().lastPathComponent
        let alert = NSAlert()
        alert.alertStyle = .informational
        alert.messageText = appName.map { unsafe String(format: "Open this link in %@?".localized, $0) }
            ?? "Open this link in another app?".localized
        alert.informativeText = unsafe String(format: "%@ wants to open an external app.".localized, origin)
        alert.showsSuppressionButton = !tab.isPrivateBrowsing
        alert.suppressionButton?.title = "Always allow for this site".localized
        alert.addButton(withTitle: "Open".localized)
        alert.addButton(withTitle: "Cancel".localized)
        externalAppPromptTabs.insert(tab.id)
        alert.beginSheetModal(for: sheetWindow) { [weak self] response in
            guard let self else { return }
            externalAppPromptTabs.remove(tab.id)
            let open = response == .alertFirstButtonReturn
            if alert.suppressionButton?.state == .on, origin != "unknown", !tab.isPrivateBrowsing {
                rememberPermission(origin: origin, type: type, granted: open, tabId: tab.id)
            }
            if open { NSWorkspace.shared.open(url) }
        }
    }

    /// The user's answer, stored in the profile of the tab's space; a private space keeps it in memory.
    func rememberPermission(origin: String, type: String, granted: Bool, tabId: UUID?) {
        let space = permissionSpace(forTab: tabId)
        if let space, space.isPrivate {
            for type in type == "camera and microphone" ? ["camera", "microphone"] : [type] {
                context.privateSitePermissions[space.id, default: [:]]["\(type) \(origin)"] = granted
            }
            return
        }
        guard let store = sitePermissions(of: space) else { return }
        store.setPermission(origin: origin, type: type, granted: granted)
        bridgeRouter.sendSitePermissionsLoaded(from: store)
    }

    /// The space a tab's page asks from: the tab's own, else (a popup, a little window) the one the window shows.
    private func permissionSpace(forTab tabId: UUID?) -> Space? {
        let spaceId = tabId.flatMap(context.browserState.owningSpaceId(forTab:)) ?? tabManager.currentSpaceId
        return spaceId.flatMap { context.spaceManager?.space(with: $0) }
    }

    private func sitePermissions(of space: Space?) -> LiloCore? {
        guard let space else { return profileContext?.history }
        return (try? context.profileContexts.context(for: space.profileId))?.history
    }

    /// A page of tab `owner` asks for `type`: the stored answer, else the user's default, else the prompt on the tab;
    /// `page` is the WebKit page asking, whose agent answers instead of the user.
    func requestSitePermission(type: String, origin: String, tabId owner: UUID?, page: WKWebViewTab? = nil, completion: @escaping (Bool) -> Void) {
        if type == "notifications", permissionSpace(forTab: owner)?.isPrivate == true {
            // As in Chrome's incognito: denied without asking, after a random delay so a page cannot tell a private space by timing it.
            return DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(.random(in: 1000...3000))) { completion(false) }
        }
        if let storedDecision = storedPermissionDecision(type: type, origin: origin, tabId: owner) {
            completion(storedDecision)
            return
        }
        if context.settingsStore?.refusesPermissionRequests(type) != false { return completion(false) }
        if page?.agentDialogHandler?("\(type) permission for \(origin) denied: agent tabs never ask the user") == true {
            return completion(false)
        }

        // The prompt lives in its tab's chrome, so an unattributable request has nowhere to show.
        guard let tabId = owner else {
            completion(false)
            return
        }
        enqueuePermissionRequest(tabId: tabId, type: type, origin: origin, completion: completion)
    }

    func tab(_ tab: WKWebViewTab, didUpdateAudioPlaying isPlaying: Bool) {
        updateAndEmit(tab.id) { t in
            t.isAudioPlaying = isPlaying
            t.lastAudioStoppedAt = isPlaying ? nil : Date()
            if isPlaying { t.pausedFromCardAt = nil }
        }
        mediaPlaybackChanged(tab, isPlaying: isPlaying)
    }

    func tab(_ tab: WKWebViewTab, didUpdateFormDirty isDirty: Bool) {
        updateAndEmit(tab.id) { $0.hasUnsavedFormData = isDirty }
    }

    func tab(_ tab: WKWebViewTab, didUpdatePermissionUsage usage: WKWebViewTab.WebPermissionUsageState) {
        let now = Date()
        updateAndEmit(tab.id) { t in
            let wasCapturing = t.isMicrophoneActive || t.isCameraActive || t.isScreenSharing
            let isCapturing = usage.usesMicrophone || usage.usesCamera || usage.usesScreen
            t.isMicrophoneActive = usage.usesMicrophone
            t.isMicrophoneMuted = usage.isMicrophoneMuted
            t.isCameraActive = usage.usesCamera
            t.isScreenSharing = usage.usesScreen
            // Stamp the on-to-off edge to start the capture retention grace (mirrors lastAudioStoppedAt).
            if isCapturing {
                t.lastCaptureStoppedAt = nil
            } else if wasCapturing {
                t.lastCaptureStoppedAt = now
            }
        }
        callUsageChanged(tab)
    }

    func tab(_ tab: WKWebViewTab, didUpdateCallControls controls: WKWebViewTab.CallControls) {
        updateAndEmit(tab.id) { $0.isInCall = controls.isCall }
        callUsageChanged(tab)
        if context.callTabIds.contains(tab.id) || context.mediaTabIds.contains(tab.id) { context.mediaActivityChanged() }
    }

    func tab(_ tab: WKWebViewTab, didUpdatePictureInPicture isInPictureInPicture: Bool) {
        updateAndEmit(tab.id) { $0.isInPictureInPicture = isInPictureInPicture }
    }

    /// On exit the browser window's own occlusion change can still be queued, so the recompute waits for WindowServer
    /// rather than reading a stale hidden state and backgrounding the page for a moment.
    func tabDidChangeFullscreen(_ tab: WKWebViewTab) {
        guard tab.wkWebView.fullscreenState == .notInFullscreen else { return context.windowVisibilityChanged() }
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [weak self] in self?.context.windowVisibilityChanged() }
    }

    /// Emits only on a real change: KVO re-reports values `didNavigate` already applied (loading,
    /// back/forward), and each patch rewrites the chrome's sidebar state.
    func updateAndEmit(_ id: UUID, _ mutate: (inout Tab) -> Void) {
        guard let (old, new) = context.browserState.updateTab(id: id, mutate: mutate), old != new else { return }
        if context.mediaTabIds.contains(id) || context.callTabIds.contains(id) { context.mediaActivityChanged() }
        if isVisibleTab(new.id) {
            tabManager.noteTabUpdated(old: old, new: new)
        }
        enqueueVisibleTabUpdate(new)
    }
}

extension MainWindowController {
    /// A page without a title of its own shows its address once loaded; while it loads, the previous title stays.
    func resolvedTabTitle(currentTitle: String?, url: URL?, existingTitle: String, pageLoaded: Bool) -> String {
        let title = currentTitle?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        if !title.isEmpty, url != nil || (!existingTitle.isEmpty && existingTitle != Tab.placeholderTitle) { return title }
        return (pageLoaded || existingTitle.isEmpty || existingTitle == Tab.placeholderTitle) ? Tab.fallbackTitle(for: url) : existingTitle
    }
}
