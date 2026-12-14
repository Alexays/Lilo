import Foundation
import WebKit

/// Wraps a WKWebViewTab so WKWebExtensionController can observe and inject into it.
@MainActor
final class TabExtensionAdapter: NSObject, WKWebExtensionTab {
    /// One identity for the tab's whole life, like Chrome: a discarded tab keeps its extension tab id.
    let tabId: UUID
    /// Nil while the tab is unloaded (restored, discarded): it stays open to extensions with no page
    /// behind it, and holds no reference to a torn-down engine.
    var engineTab: WKWebViewTab? {
        didSet { if (oldValue == nil) != (engineTab == nil) { tabManager?.reportExtensionTabChange(of: self, ["discarded"]) } }
    }
    weak var extensionWindow: (any WKWebExtensionWindow)?
    /// The web page of an extension's `windows.create` panel, which runs on Stitch.
    weak var page: StitchTabView?
    /// The opener extensions see as `openerTabId`; in memory only, like Chrome's.
    weak var parent: TabExtensionAdapter?
    weak var tabManager: TabManager?
    /// Profile this tab belongs to: its extension registry may not be the displayed profile's.
    let profileId: UUID?
    /// The url last reported to WebKit as changed, so a navigation reports each new url once.
    var reportedURL: URL?
    /// The loading last reported to WebKit, so a load reports its start and end once each.
    var reportedLoading = false
    var isLoading: Bool { engineTab?.isLoading ?? (page ?? tabManager?.stitchTabs.view(for: tabId))?.isLoading ?? false }

    private static let discardedError = NSError(domain: "LiloExtension", code: 0, userInfo: [NSLocalizedDescriptionKey: "The tab is discarded"])
    private static let windowUnavailableError = NSError(domain: "LiloExtension", code: 0, userInfo: [NSLocalizedDescriptionKey: "The tab's window is unavailable"])

    init(tabId: UUID, engineTab: WKWebViewTab?, extensionWindow: (any WKWebExtensionWindow)? = nil, profileId: UUID? = nil) {
        self.tabId = tabId
        self.engineTab = engineTab
        self.extensionWindow = extensionWindow
        self.profileId = profileId
    }

    convenience init(engineTab: WKWebViewTab, extensionWindow: (any WKWebExtensionWindow)? = nil, profileId: UUID? = nil) {
        self.init(tabId: engineTab.id, engineTab: engineTab, extensionWindow: extensionWindow, profileId: profileId)
    }

    // MARK: - WKWebExtensionTab

    func window(for context: WKWebExtensionContext) -> (any WKWebExtensionWindow)? {
        extensionWindow
    }

    /// None for a frozen tab: WebKit's `scripting.executeScript` would evaluate in it and raise, crashing the app,
    /// where without a web view the extension gets an error, as Chrome gives for a tab put to sleep.
    func webView(for context: WKWebExtensionContext) -> WKWebView? {
        guard let engineTab, let webView = engineTab.view as? WKWebView, !CompositeFreezer.suspendedWebViews.contains(webView) else { return nil }
        engineTab.lentToExtensionAt = Date()
        return webView
    }

    func url(for context: WKWebExtensionContext) -> URL? { extensionURL }

    /// A new tab has no url until its first navigation starts, as Chrome reports none before it.
    var extensionURL: URL? {
        guard let engineTab else { return page?.url ?? (visibleDurableField("url") as? String).flatMap(URL.init(string:)) }
        return engineTab.hasCommittedContent || engineTab.isLoading ? engineTab.currentURL : nil
    }

    func title(for context: WKWebExtensionContext) -> String? {
        engineTab?.currentTitle ?? page?.title ?? visibleDurableField("title").map { $0 as? String ?? "" }
    }

    private var durableFields: [String: Any]? {
        (extensionWindow as? WindowExtensionAdapter)?.durableFields(of: tabId, in: tabManager?.browserStateStore)
    }

    /// A locked folder's tab has no engine and shows extensions as an empty tab, its url and title kept secret.
    private func visibleDurableField(_ field: String) -> Any? {
        guard let fields = durableFields, fields["isHidden"] as? Bool == false else { return nil }
        return fields[field]
    }

    func isSelected(for context: WKWebExtensionContext) -> Bool {
        (extensionWindow as? WindowExtensionAdapter)?.activeTab === self
    }

    // MARK: - Index & Parent

    /// The tab's index in its space's window, in sidebar order; NSNotFound when it is in none.
    func indexInWindow(for context: WKWebExtensionContext) -> Int {
        let index = (extensionWindow as? WindowExtensionAdapter)?.index(of: self) ?? NSNotFound
        if index != NSNotFound, let registry = tabManager?.extensionRegistry {
            registry.tabStateKeeper?.verifyTabState(of: self, at: index, for: context, registry: registry)
        }
        return index
    }

    func parentTab(for context: WKWebExtensionContext) -> (any WKWebExtensionTab)? { parent }

    func setParentTab(_ parentTab: (any WKWebExtensionTab)?, for context: WKWebExtensionContext, completionHandler: @escaping (Error?) -> Void) {
        parent = parentTab as? TabExtensionAdapter
        completionHandler(nil)
    }

    // MARK: - State

    func isLoadingComplete(for context: WKWebExtensionContext) -> Bool { !isLoading }
    func pendingURL(for context: WKWebExtensionContext) -> URL? { engineTab?.provisionalURL }
    func size(for context: WKWebExtensionContext) -> CGSize { engineTab?.view.bounds.size ?? .zero }
    func zoomFactor(for context: WKWebExtensionContext) -> Double { engineTab?.zoom ?? 1 }

    /// Follows the tab's zoom settings, as Chrome's `tabs.setZoom` does.
    func setZoomFactor(_ zoomFactor: Double, for context: WKWebExtensionContext, completionHandler: @escaping (Error?) -> Void) {
        guard let engine = engineTab ?? tabManager?.ensureLiveEngine(forTabId: tabId) else { completionHandler(nil); return }
        switch engine.zoomSettings.mode {
        case "disabled":
            completionHandler(NSError(domain: "LiloExtension", code: 0, userInfo: [NSLocalizedDescriptionKey: "Cannot zoom a tab in disabled mode."]))
            return
        case "manual": engine.reportZoomChange(from: engine.zoom, to: zoomFactor)
        default: engine.setPageZoom(zoomFactor)
        }
        completionHandler(nil)
    }

    // MARK: - Pinned / Muted / Reader Mode

    func isPinned(for context: WKWebExtensionContext) -> Bool {
        durableFields?["isPinned"] as? Bool ?? false
    }
    func setPinned(_ pinned: Bool, for context: WKWebExtensionContext, completionHandler: @escaping (Error?) -> Void) {
        // Pinning is a browser-state command, applied by the window controller the tab manager reports to.
        guard let window = tabManager?.delegate as? MainWindowController,
              let spaceId = tabManager?.browserStateStore?.owningSpaceId(forTab: tabId) else {
            completionHandler(Self.windowUnavailableError); return
        }
        do {
            try window.applyBrowserCommand(.setPinned(spaceId: spaceId, tabId: tabId, isPinned: pinned))
            completionHandler(nil)
        } catch {
            completionHandler(error)
        }
    }
    func isReaderModeAvailable(for context: WKWebExtensionContext) -> Bool { false }
    func isReaderModeActive(for context: WKWebExtensionContext) -> Bool { false }
    func setReaderModeActive(_ active: Bool, for context: WKWebExtensionContext, completionHandler: @escaping (Error?) -> Void) { completionHandler(nil) }
    func isPlayingAudio(for context: WKWebExtensionContext) -> Bool { engineTab?.isPlayingAudio ?? false }
    func isMuted(for context: WKWebExtensionContext) -> Bool {
        tabManager?.runtimeOverlay.isMuted(tabId) ?? false
    }
    func setMuted(_ muted: Bool, for context: WKWebExtensionContext, completionHandler: @escaping (Error?) -> Void) {
        tabManager?.setTabMuted(id: tabId, muted: muted)
        completionHandler(nil)
    }

    // MARK: - Navigation

    func loadURL(_ url: URL, for context: WKWebExtensionContext, completionHandler: @escaping (Error?) -> Void) {
        // A panel's tab belongs to no tab manager: its own view takes the load, a Stitch page only a web one.
        if let tabManager, tabManager.tab(for: tabId) != nil {
            tabManager.load(url, inTab: tabId)
        } else if let page {
            guard ["http", "https"].contains(url.scheme?.lowercased()) else { return completionHandler(NSError(domain: "LiloExtension", code: 0, userInfo: [NSLocalizedDescriptionKey: "A web window loads only web pages"])) }
            page.load(url)
        } else if ["http", "https"].contains(url.scheme?.lowercased()) {
            // An extension page's window shows no web page: WebKit never loads one.
            return completionHandler(NSError(domain: "LiloExtension", code: 0, userInfo: [NSLocalizedDescriptionKey: "A web page opens in a tab"]))
        } else {
            engineTab?.loadURL(url)
        }
        completionHandler(nil)
    }

    /// The page the tab shows on Stitch: a panel's own, else the tab's.
    private var stitchPage: StitchTabView? { page ?? tabManager?.stitchTabs.view(for: tabId) }

    /// Reloading a discarded tab brings it back, which loads its page.
    func reload(fromOrigin: Bool, for context: WKWebExtensionContext, completionHandler: @escaping (Error?) -> Void) {
        if let engineTab {
            if fromOrigin { engineTab.reloadFromOrigin() } else { engineTab.reload() }
        } else if let stitchPage {
            stitchPage.reload()
        } else {
            _ = tabManager?.ensureLiveEngine(forTabId: tabId)
        }
        completionHandler(nil)
    }

    /// A discarded tab lost its session history with its page: there is nowhere to go.
    func goBack(for context: WKWebExtensionContext, completionHandler: @escaping (Error?) -> Void) {
        if let engineTab { engineTab.goBack() } else if let stitchPage { stitchPage.goBack() } else { return completionHandler(Self.discardedError) }
        completionHandler(nil)
    }

    func goForward(for context: WKWebExtensionContext, completionHandler: @escaping (Error?) -> Void) {
        if let engineTab { engineTab.goForward() } else if let stitchPage { stitchPage.goForward() } else { return completionHandler(Self.discardedError) }
        completionHandler(nil)
    }

    // MARK: - Selection / Activation / Close

    /// The window holding this tab, which tab commands go through.
    private var owningWindow: MainWindowController? {
        (tabManager?.delegate as? MainWindowController)?.context.windows.window(forTab: tabId)
    }

    func activate(for context: WKWebExtensionContext, completionHandler: @escaping (Error?) -> Void) {
        guard let window = owningWindow else { completionHandler(Self.windowUnavailableError); return }
        window.activateTabStateFirst(id: tabId)
        completionHandler(nil)
    }

    func setSelected(_ selected: Bool, for context: WKWebExtensionContext, completionHandler: @escaping (Error?) -> Void) { completionHandler(nil) }

    func duplicate(using configuration: WKWebExtension.TabConfiguration, for context: WKWebExtensionContext, completionHandler: @escaping ((any WKWebExtensionTab)?, Error?) -> Void) {
        guard let window = tabManager?.delegate as? MainWindowController else {
            completionHandler(nil, Self.windowUnavailableError); return
        }
        guard let url = url(for: context),
              let tab = window.createTabStateFirst(url: nil, activate: configuration.shouldBeActive, opener: tabId) else {
            completionHandler(nil, NSError(domain: "LiloExtension", code: 0, userInfo: [NSLocalizedDescriptionKey: "The tab could not be duplicated"]))
            return
        }
        // Loaded after creation: an extension page needs an engine built for its extension.
        window.tabManager.load(url, inTab: tab.id)
        completionHandler(window.tabManager.tabAdapter(for: tab.id), nil)
    }

    func close(for context: WKWebExtensionContext, completionHandler: @escaping (Error?) -> Void) {
        guard let window = owningWindow else { completionHandler(Self.windowUnavailableError); return }
        completionHandler(nil)
        // After WebKit's call returns: closing tears down the tab WebKit is still calling into.
        Task { @MainActor [tabId] in
            // As in Chrome, a pinned tab an extension removes leaves the sidebar instead of staying as a placeholder.
            if let tabContext = window.tabManager.context(for: tabId), tabContext.tab.isPinned {
                _ = try? window.applyBrowserCommand(.setPinned(spaceId: tabContext.spaceId, tabId: tabId, isPinned: false))
            }
            window.closeTabStateFirst(id: tabId)
        }
    }

    // MARK: - Snapshot / Locale

    func detectWebpageLocale(for context: WKWebExtensionContext, completionHandler: @escaping (Locale?, Error?) -> Void) {
        guard let engineTab else { completionHandler(nil, Self.discardedError); return }
        guard engineTab.wake(), let webView = engineTab.view as? WKWebView else { completionHandler(nil, nil); return }
        WebViewPrivateAccessors(webView).evaluateWithoutUserGesture("document.documentElement.lang || navigator.language || ''") { result in
            let tag = (result as? String)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            completionHandler(tag.isEmpty ? nil : Locale(identifier: tag), nil)
        }
    }

    func takeSnapshot(using configuration: WKSnapshotConfiguration, for context: WKWebExtensionContext, completionHandler: @escaping (NSImage?, Error?) -> Void) {
        guard let engineTab, engineTab.wake(), let wv = engineTab.view as? WKWebView else {
            completionHandler(nil, NSError(domain: "LiloExtension", code: 0, userInfo: [NSLocalizedDescriptionKey: "No WKWebView"]))
            return
        }
        // tabs.captureVisibleTab hands an empty rect (WEBKIT-GAPS.md): it means the visible page.
        if configuration.rect.isEmpty { configuration.rect = wv.bounds }
        Task {
            do { completionHandler(try await wv.takeSnapshot(configuration: configuration), nil) } catch { completionHandler(nil, error) }
        }
    }

    // MARK: - Permissions

    func shouldGrantPermissionsOnUserGesture(for context: WKWebExtensionContext) -> Bool { true }
    func shouldBypassPermissions(for context: WKWebExtensionContext) -> Bool { false }
}
