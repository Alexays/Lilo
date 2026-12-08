import Foundation
import OSLog
import WebKit

/// Manages the tab lifecycle, including creation, switching, closing, and reordering.
/// Scoped to a single window (not a singleton) for multi-window readiness.
@MainActor
final class TabManager {
    @MainActor
    protocol Delegate: AnyObject {
        func tabManager(_ manager: TabManager, didActivateTab id: UUID)
        func tabManager(_ manager: TabManager, didUpdateTab tab: Tab)
    }

    /// The displayed space's live runtime, shared with every other window showing that space.
    private(set) var engineHost: EngineHost
    private let engineFactory: WKEngineFactory
    static let logger = Logger(liloCategory: "tab-manager")

    /// The data store to use for new tabs (set per-profile or ephemeral for private spaces).
    var dataStore: WKEngineDataStore?
    /// Hands each tab of a private space a data store of its own; nil keeps `dataStore` shared by every tab.
    weak var profileManager: ProfileManager?
    /// Profile of the displayed space: new engines bind to its extension controller.
    var profileId: UUID?

    /// The space ID to assign to new tabs.
    var currentSpaceId: UUID? {
        didSet { if currentSpaceId != oldValue { onSpaceChange?() } }
    }
    /// Told when the window shows another space, or none.
    var onSpaceChange: (() -> Void)?

    /// Owns the durable tree and the runtime overlay; tab lists are derived from it on demand (see
    /// `TabManager+StateMirror`), so there is no cached tab index here.
    var browserStateStore: BrowserStateStore? {
        didSet { if let browserStateStore { runtimeOverlay = browserStateStore.runtimeOverlay } }
    }
    /// The store's overlay once a store is attached, so live and parked spaces share one owner.
    var runtimeOverlay = RuntimeOverlayStore()

    /// The currently active tab ID.
    var activeTabId: UUID?

    /// Terminal tabs' shells and views, app-wide like the tabs they serve; web engines live in `engineHost`.
    let terminalHost: TerminalHost
    /// Changes tabs' views, app-wide like the terminals whose repositories they show.
    let changesHost: ChangesHost
    /// Web tabs that run on Stitch instead of WebKit, app-wide like the terminals.
    let stitchTabs: StitchTabHost
    /// Wires a Stitch tab's view to the window whose tabs it serves, each time this manager hands it out.
    var bindStitchView: ((StitchTabView) -> Void)?

    /// Delegate for tab lifecycle events.
    weak var delegate: Delegate?

    /// Delegate wired onto each engine as it is configured (navigation/title/permission callbacks).
    /// The app assigns MainWindowController to both this and `delegate`; lifecycle-only tests leave it nil.
    weak var engineDelegate: WKWebViewTab.Delegate?

    /// Registry for the active profile. When set, tab lifecycle events are forwarded to the extension controller.
    weak var extensionRegistry: ProfileExtensionRegistry?

    /// Adapter for the window containing these tabs.
    weak var windowAdapter: WindowExtensionAdapter?

    /// The window's page container: a page loading out of sight is laid out at its size, not at 0x0, so
    /// showing it later needs no relayout, breakpoint change or image refetch.
    weak var pageContainer: NSView?

    /// Tabs whose engine was built for an extension page before that extension loaded (a launch restore
    /// racing the extensions' restore): the page stays blank until the engine is rebuilt.
    var tabsAwaitingTheirExtension: Set<UUID> = []

    /// Visible order of current-space tabs as last reported to extensions,
    /// used to detect reorders and fire `tabs.onMoved`. Maintained only by `emitTabMovedEventsIfNeeded`.
    var lastExtensionTabMoveOrder: [UUID] = []
    /// The folder of each grouped tab of that order, to fire `tabs.onUpdated` with `groupId` when it changes.
    var lastExtensionTabGroups: [UUID: UUID] = [:]

    /// The command bar's top hit loading out of sight for a blank tab: `load(_:inTab:)` swaps it in.
    private(set) var topHitPreload: (url: URL, tabId: UUID, engine: WKWebViewTab)?
    /// The sleeping tab the pointer rested on, loading ahead of a click: it goes back to sleep unless it is shown.
    /// Loads unseen: its row shows no loading until it is opened.
    private(set) var warmedTab: (id: UUID, engine: WKWebViewTab)?
    private var warmSleep: Task<Void, Never>?
    /// The tab whose live page the sidebar's hover card shows: nothing freezes or discards it meanwhile.
    private(set) var glancedTabId: UUID?

    let agentChatHost = AgentChatHost()

    init(engineFactory: WKEngineFactory, terminalHost: TerminalHost = TerminalHost(), changesHost: ChangesHost = ChangesHost(),
         stitchTabs: StitchTabHost = StitchTabHost()) {
        self.engineFactory = engineFactory
        self.terminalHost = terminalHost
        self.changesHost = changesHost
        self.stitchTabs = stitchTabs
        engineHost = EngineHost(engineFactory: engineFactory)
    }

    /// Shows a space another window already shows: its live runtime is used as is, nothing is restored.
    func adoptSharedRuntime(_ host: EngineHost, spaceId: UUID) {
        engineHost = host
        currentSpaceId = spaceId
        activeTabId = nil
    }

    /// Leaves a space another window still shows: its runtime stays live there, this window starts empty.
    func detachSharedRuntime() {
        engineHost = EngineHost(engineFactory: engineFactory)
        activeTabId = nil
    }

    // MARK: - Accessors

    var activeTab: Tab? {
        guard let id = activeTabId, let tab = tab(for: id), !tab.isClosed else { return nil }
        if let currentSpaceId, tab.spaceId != currentSpaceId { return nil }
        return tab
    }

    var activeEngineTab: WKWebViewTab? {
        guard let activeTab else { return nil }
        return engineHost.engine(for: activeTab.id)
    }

    /// `activeTab?.id` without building the tab, as WebKit asks for each tab an extension queries: the runtime
    /// overlay changes neither whether a tab is closed nor its space.
    var activeOpenTabId: UUID? {
        guard let id = activeTabId else { return nil }
        if let fields = browserStateStore?.tabCore(id)?.tab(id, fields: ["spaceId", "isClosed"]) {
            let spaceId = (fields["spaceId"] as? String).flatMap(UUID.init(uuidString:))
            return fields["isClosed"] as? Bool != true && currentSpaceId.map { $0 == spaceId } != false ? id : nil
        }
        return activeTab?.id
    }

    /// The split the active tab belongs to, if any: all its panes are on screen.
    var activeSplit: SplitGroup? {
        guard let id = activeOpenTabId, let spaceId = currentSpaceId else { return nil }
        return browserStateStore?.core(spaceId)?.splitGroup(containing: id)
    }

    var openTabs: [Tab] {
        currentTabs.filter { tab in
            !tab.isClosed && currentSpaceId.map { tab.spaceId == $0 } != false
        }
    }

    func engineTab(for id: UUID) -> WKWebViewTab? { engineHost.engine(for: id) }

    /// The active tab's page when it runs on Stitch.
    var activeStitchView: StitchTabView? { activeTab.flatMap { stitchTabs.view(for: $0.id) } }

    /// The view already showing a tab, without starting a shell or reviving a discarded engine.
    func loadedContentView(forTabId id: UUID) -> NSView? {
        terminalHost.view(for: id) ?? changesHost.view(for: id) ?? agentChatHost.view(for: id) ?? stitchTabs.view(for: id)
            ?? engineHost.engine(for: id)?.view
    }

    /// The view that shows a tab: its terminal (shell started on first use), its diff, or its live
    /// web engine.
    func contentView(forTabId id: UUID) -> NSView? {
        guard let tab = tab(for: id) else { return nil }
        switch tab.kind {
        case .terminal: return terminalHost.ensureView(for: tab)
        case .changes: return changesHost.ensureView(for: tab)
        case .agent: return agentChatHost.ensureView(for: tab.id)
        case .web: return ensureStitchView(forTabId: id) ?? ensureLiveEngine(forTabId: id)?.view
        }
    }

    /// The tab's page again on WebKit, at the address it shows, for as long as Lilo runs.
    func reloadInWebKit(_ id: UUID) {
        guard let view = stitchTabs.view(for: id) else { return }
        let url = view.url ?? tab(for: id)?.url
        stitchTabs.moveToWebKit(id)
        if let url { load(url, inTab: id) }
    }

    /// The active tab's page again, on Stitch, from its WebKit engine's address.
    func reloadActiveTabInStitch() {
        guard let id = activeTabId, stitchTabs.isEnabled, stitchTabs.view(for: id) == nil,
              let url = engineHost.engine(for: id)?.currentURL ?? tab(for: id)?.url, !stitchTabs.prefersWebKit(url) else { return }
        stitchTabs.moveToStitch(id)
        discardEngine(id)
        ensureStitchView(forTabId: id, url: url)
        activateTabRuntime(id: id)
    }

    /// The tab's Stitch page, made and loaded with the tab's page when the tab runs on Stitch and has none: nil for a
    /// tab on WebKit. An extension's page stays on WebKit, whose APIs it needs.
    @discardableResult
    func ensureStitchView(forTabId id: UUID, url requestedURL: URL? = nil) -> StitchTabView? {
        if let view = stitchTabs.view(for: id) {
            bindStitchView?(view)
            return view
        }
        guard engineHost.engine(for: id) == nil, stitchTabs.runsOnStitch(id), let tab = tab(for: id), tab.kind == .web
        else { return nil }
        let url = requestedURL ?? ((tab.isPinned || tab.isBookmarked) ? (tab.homeURL ?? tab.url) : tab.url)
        guard url?.scheme?.lowercased() != "chrome-extension", !stitchTabs.prefersWebKit(url),
              let view = stitchTabs.ensureView(
                  for: id, dataStore: dataStore ?? engineFactory.defaultDataStore(), extensions: extensionRegistry, url: url
              ) else { return nil }
        if let pageContainer { view.frame = pageContainer.bounds }
        bindStitchView?(view)
        if let url { view.load(url) }
        return view
    }
    func engineTab(forWebView webView: WKWebView) -> WKWebViewTab? { engineHost.engine(forWebView: webView) }
    /// A background space's tab of this window's profile too: it stays open to extensions in its space's window.
    func tabAdapter(for id: UUID) -> TabExtensionAdapter? {
        if let adapter = engineHost.tabAdapter(for: id) { return adapter }
        guard let adapter = browserStateStore?.tabAdapter(forTab: id), adapter.profileId == extensionRegistry?.profileId else { return nil }
        return adapter
    }
    func runtimeSnapshot() -> TabRuntimeSnapshot {
        engineHost.snapshot(tabs: currentTabs, activeTabId: activeTabId)
    }

    /// A failed form submission reloads the page it was sent from: a load of its URL would be a GET without the form.
    func reloadActiveTab(fromOrigin: Bool = false) {
        if let view = activeStitchView {
            view.reload()
        } else if let s = activeTab?.navigationErrorURL, !s.isEmpty, let url = URL(string: s), activeEngineTab?.pendingMainFrameSendsBody != true {
            activeEngineTab?.loadURL(url)
        } else if fromOrigin {
            activeEngineTab?.reloadFromOrigin()
        } else {
            activeEngineTab?.reload()
        }
    }

    // MARK: - Lifecycle

    /// `nativeConfiguration` is a popup's, from WebKit, which loads it; otherwise `loadPreparedTab`
    /// loads `url` once the tab is attached. `onWebKit` keeps the page on WebKit, as its opener's engine.
    func prepareTabRuntime(
        url: URL? = nil,
        isPinned: Bool = false,
        nativeConfiguration: WKWebViewConfiguration? = nil,
        onWebKit: Bool = false
    ) -> Tab {
        if nativeConfiguration == nil, !onWebKit, stitchTabs.isEnabled, url?.scheme?.lowercased() != "chrome-extension", !stitchTabs.prefersWebKit(url) {
            // The page loads in `loadPreparedTab`, once the tab is in the tree.
            var tab = Tab(url: url, title: Tab.fallbackTitle(for: url), isPinned: isPinned, spaceId: currentSpaceId)
            if url != nil { tab.isLoading = true }
            return tab
        }
        let (engine, url) = makeEngine(tabId: nil, loading: url, nativeConfiguration: nativeConfiguration)

        var tab = Tab(
            id: engine.id,
            url: url,
            title: Tab.fallbackTitle(for: url),
            isPinned: isPinned,
            spaceId: currentSpaceId
        )
        if url != nil { tab.isLoading = true }
        return tab
    }

    /// A tab around a page popup's live engine: its page, history and opener carry over.
    func prepareTabRuntime(adopting engine: WKWebViewTab) -> Tab {
        engineHost.adopt(engine)
        configureEngineRuntime(engine)
        let url = engine.currentURL
        return Tab(id: engine.id, url: url, title: engine.currentTitle ?? Tab.fallbackTitle(for: url), spaceId: currentSpaceId)
    }

    /// Opens `tab` to extensions, loaded or not, as Chrome lists every tab; `opener` is its `openerTabId`.
    func attachPreparedTabRuntime(for tab: Tab, opener: UUID? = nil) {
        guard tab.kind == .web, !tab.isClosed, engineHost.tabAdapter(for: tab.id) == nil,
              let registry = extensionRegistry,
              let window = windowAdapter,
              let adapter = installExtensionAdapter(tabId: tab.id, engine: engineHost.engine(for: tab.id), window: window) else { return }
        adapter.parent = opener.flatMap(engineHost.tabAdapter(for:))
        registry.controller.didOpenTab(adapter)
    }

    /// `interactionState`, when it holds a page, replaces the load with that page and its history.
    func loadPreparedTab(_ tab: Tab, nativeConfiguration: WKWebViewConfiguration?, interactionState: Any? = nil) {
        if nativeConfiguration == nil, engineHost.engine(for: tab.id) == nil, ensureStitchView(forTabId: tab.id) != nil { return }
        guard nativeConfiguration == nil, let url = tab.url, let engine = engineHost.engine(for: tab.id) else { return }
        // An extension page loads fresh, as a woken one does: its history may name a stale extension host.
        stitchTabs.whenWebKitHasStitchCookies(of: dataStore ?? engineFactory.defaultDataStore()) { [weak self, weak engine] in
            guard let engine, self?.engineHost.engine(for: tab.id) === engine else { return }
            if let interactionState, engine.extensionHost == nil, engine.restoreInteractionState(interactionState) { return }
            engine.loadURL(url)
        }
    }

    func discardPreparedTabRuntime(for id: UUID) {
        if topHitPreload?.tabId == id { preloadTopHit(nil) }
        if let adapter = engineHost.removeTabAdapter(for: id), let registry = extensionRegistry {
            registry.controller.didCloseTab(adapter, windowIsClosing: false)
        }
        extensionRegistry?.forgetTab(id)
        stitchTabs.forget(id)
        stitchTabs.extensionTabsChanged()
        engineHost.teardown(engineHost.removeEngine(for: id))
        profileManager?.releaseEphemeralDataStore(forTab: id)
        // Close/discard removes the tab from the tree; drop its overlay entry at the source so it can't
        // orphan. This is what lets the post-command projection skip the O(all-tabs) global prune.
        runtimeOverlay.removeRuntimeState(for: id)
    }

    /// The password-protected folder holding `tab` at any depth, locked or not.
    func protectingFolder(of tab: Tab) -> TabFolder? {
        guard tab.groupId != nil, let spaceId = tab.spaceId else { return nil }
        return browserStateStore?.core(spaceId)?.protectingFolder(of: tab.id, spaceId: spaceId)
    }

    /// The active tab unless it sits in a locked folder: what copy, share, duplicate and Handoff may expose.
    var visibleActiveTab: Tab? {
        guard let tab = activeTab, protectingFolder(of: tab)?.isLocked != true else { return nil }
        return tab
    }

    func activateTabRuntime(id: UUID) {
        guard let fields = browserStateStore?.tabCore(id)?.tab(id, fields: ["kind", "spaceId", "parentFolderId"]),
              let spaceId = (fields["spaceId"] as? String).flatMap(UUID.init(uuidString:)) else { return }
        keepAwake(id)

        // A locked folder's tab can be selected, never loaded: the window shows the lock placeholder.
        // A non-web tab has no engine to wake.
        let previousTabId = activeTabId
        let kind = (fields["kind"] as? String).flatMap(Tab.Kind.init(rawValue:)) ?? .web
        if kind != .web || fields["parentFolderId"] is String
            && browserStateStore?.core(spaceId)?.protectingFolder(of: id, spaceId: spaceId)?.isLocked == true {
            activeTabId = id
            browserStateStore?.noteTabActivated(id, leaving: previousTabId)
            delegate?.tabManager(self, didActivateTab: id)
        stitchTabs.extensionTabsChanged()
            // Extensions see the window's stand-in tab active instead.
            if let windowAdapter, let previousAdapter = windowAdapter.activeAdapter, let registry = extensionRegistry {
                windowAdapter.activeAdapter = nil
                guard registry.hasLoadedExtensions, let shown = windowAdapter.activeTab else { return }
                registry.controller.didActivateTab(shown, previousActiveTab: previousAdapter)
                registry.refreshActionsForActiveTabChange()
            }
            return
        }
        if let view = ensureStitchView(forTabId: id) {
            view.reloadIfLost()
        } else {
            if engineHost.engine(for: id)?.isPageLost == true {
                discardEngines([id])
            }
            if engineHost.engine(for: id) == nil {
                createEngine(forTabId: id)
            }
            engineHost.engine(for: id)?.resume()   // no-op if it was never frozen
        }
        activeTabId = id
        // Runtime-path activations (space-switch restore, non-command) must stamp lastActiveAt too,
        // else it stays nil and the tab is never idle-frozen/discarded.
        browserStateStore?.noteTabActivated(id, leaving: previousTabId)

        delegate?.tabManager(self, didActivateTab: id)
        stitchTabs.extensionTabsChanged()

        if let adapter = engineHost.tabAdapter(for: id), let registry = extensionRegistry {
            let previousAdapter = windowAdapter?.activeTab
            windowAdapter?.activeAdapter = adapter
            guard registry.hasLoadedExtensions else { return }
            // A space shown again keeps its active tab, as a window focused again does in Chrome.
            if previousAdapter !== adapter { registry.controller.didActivateTab(adapter, previousActiveTab: previousAdapter) }
            // The toolbar action icon/badge can be tab-specific; re-render for the new active tab.
            registry.refreshActionsForActiveTabChange()
        }
    }

    /// Update tab metadata (called from engine delegate callbacks).
    @discardableResult
    func updateTab(id: UUID, mutate: (inout Tab) -> Void) -> Tab? {
        // The tab is read once and serves as both the extension-diff baseline and the mutation base.
        guard let oldTab = tab(for: id) else { return nil }
        let updatedTab = applyMutation(to: oldTab, mutate)
        notifyExtensionsOfChanges(from: oldTab, to: updatedTab)
        return updatedTab
    }

    /// Post-mutation bookkeeping for a tab already updated through `BrowserStateStore.updateTab`
    /// (which ran the mutation and wrote the overlay): clears the active id if the active tab just
    /// closed and forwards the changed-properties diff to the extension controller.
    func noteTabUpdated(old: Tab, new: Tab) {
        if activeTabId == new.id, new.isClosed {
            activeTabId = nil
        }
        notifyExtensionsOfChanges(from: old, to: new)
    }

    /// Tells the extension controller which of the tab properties extensions see differ between the two states.
    private func notifyExtensionsOfChanges(from old: Tab, to new: Tab) {
        if (new.isPinned, new.isMuted, new.isAudioPlaying) != (old.isPinned, old.isMuted, old.isAudioPlaying) { stitchTabs.extensionTabsChanged() }
        guard let adapter = tabAdapter(for: new.id), let registry = extensionRegistry, registry.hasLoadedExtensions else { return }
        var changed: WKWebExtension.TabChangedProperties = []
        // A navigation's start, redirect and commit may each change the url, or not. WebKit reads none before the tab
        // starts loading: reported then, the url would go out empty and never again.
        if let url = adapter.extensionURL, url != adapter.reportedURL {
            adapter.reportedURL = url
            changed.insert(.URL)
        }
        if new.title != old.title { changed.insert(.title) }
        if new.isLoading != old.isLoading { changed.insert(.loading) }
        if new.isAudioPlaying != old.isAudioPlaying { changed.insert(.playingAudio) }
        if new.isMuted != old.isMuted { changed.insert(.muted) }
        if new.isPinned != old.isPinned { changed.insert(.pinned) }
        if !changed.isEmpty {
            registry.controller.didChangeTabProperties(changed, for: adapter)
        }
        if new.faviconURL != old.faviconURL, new.faviconURL != nil { reportExtensionTabChange(of: adapter, ["favIconUrl"]) }
    }

    /// `tabs.onUpdated` for the `Tab` fields WebKit does not track, named as Chrome names them: the bridge reads their new
    /// values off the tab it completes, from the tab state Lilo sends ahead of WebKit's reply.
    func reportExtensionTabChange(of adapter: TabExtensionAdapter, _ fields: [String]) {
        guard let registry = extensionRegistry, registry.hasLoadedExtensions else { return }
        let ids = registry.listeningExtensionIds("tabs", "onUpdated")
        guard !ids.isEmpty else { return }
        registry.emitPositioned("tabs", "onUpdated", to: ids) { extensionId in
            guard var change: [String: Any] = registry.tabPosition(of: adapter, extensionId: extensionId) else { return nil }
            change["changed"] = fields
            return change
        }
    }

    /// Mute or unmute a tab.
    func setTabMuted(id: UUID, muted: Bool) {
        guard let updatedTab = updateTab(id: id, mutate: { $0.isMuted = muted }) else { return }
        (engineHost.engine(for: id) ?? browserStateStore?.liveEngine(forTab: id))?.setMuted(muted)
        delegate?.tabManager(self, didUpdateTab: updatedTab)
    }

    func tabIndex(for id: UUID) -> Int? {
        currentTabs.firstIndex(where: { $0.id == id })
    }

    /// Resolves a tab and its space via the store plus this runtime overlay. Current space only: callers assume a visible tab,
    /// so a stale id from another space must no-op rather than mutate a hidden space or trip the last-tab window close.
    func context(for id: UUID) -> (tab: Tab, spaceId: UUID)? {
        guard let resolved = browserStateStore?.durableTab(for: id),
              resolved.spaceId == currentSpaceId else { return nil }
        return (runtimeOverlay.applied(to: resolved.tab), resolved.spaceId)
    }

    @discardableResult
    func mutateTab(id: UUID, _ mutate: (inout Tab) -> Void) -> Tab? {
        guard let tab = tab(for: id) else { return nil }
        return applyMutation(to: tab, mutate)
    }

    /// One runtime-applied tab. The overlay applies here, not in the store, because TabManager owns the authoritative overlay.
    func tab(for id: UUID) -> Tab? {
        browserStateStore?.durableTab(for: id).map { runtimeOverlay.applied(to: $0.tab) }
    }

    /// Applies `mutate` to a base tab, writes the result into the flat runtime overlay, and clears the
    /// active id if the active tab just closed. Shared by `mutateTab`/`updateTab` so the tab is read once.
    private func applyMutation(to base: Tab, _ mutate: (inout Tab) -> Void) -> Tab {
        var updatedTab = base
        mutate(&updatedTab)
        runtimeOverlay.setRuntimeState(from: updatedTab)
        if activeTabId == updatedTab.id, updatedTab.isClosed {
            activeTabId = nil
        }
        return updatedTab
    }

    func adjacentOpenTabId(around index: Int, excluding excludedTabId: UUID?) -> UUID? {
        let tabs = currentTabs
        if tabs.indices.contains(index),
           let nextRight = tabs[index...].first(where: { !$0.isClosed && $0.id != excludedTabId }) {
            return nextRight.id
        }

        if index > 0,
           let nextLeft = tabs[..<index].last(where: { !$0.isClosed && $0.id != excludedTabId }) {
            return nextLeft.id
        }

        return tabs.first(where: { !$0.isClosed && $0.id != excludedTabId })?.id
    }

    /// Live engine for a tab-share source: resumes a frozen one, or recreates and reloads a
    /// discarded one, without activating the tab (sharing must not switch the visible tab).
    func ensureLiveEngine(forTabId id: UUID) -> WKWebViewTab? {
        if let tab = tab(for: id), tab.kind != .web || protectingFolder(of: tab)?.isLocked == true { return nil }
        // A tab on Stitch has no WebKit page: what needs one is unavailable there, never a second page beside it.
        if engineHost.engine(for: id) == nil, stitchTabs.view(for: id) != nil || (stitchTabs.runsOnStitch(id) && tab(for: id)?.isAgentControlled != true) {
            return nil
        }
        if engineHost.engine(for: id)?.isPageLost == true {
            discardEngines([id])
        }
        if let engine = engineHost.engine(for: id) {
            engine.resume()
            return engine
        }
        return createEngine(forTabId: id)
    }

    /// Loads `url` in the tab, waking a discarded one. Moving between a web page and an extension's
    /// pages, or between two extensions, rebuilds the engine in the configuration `url` needs.
    func load(_ url: URL, inTab id: UUID) {
        guard let tab = tab(for: id), tab.kind == .web, protectingFolder(of: tab)?.isLocked != true else { return }
        if url.scheme?.lowercased() == "chrome-extension" || stitchTabs.prefersWebKit(url) {
            stitchTabs.forget(id)
        } else if let view = stitchTabs.view(for: id) {
            bindStitchView?(view)
            return view.load(url)
        } else if engineHost.engine(for: id) == nil, ensureStitchView(forTabId: id, url: url) != nil {
            if id == activeTabId { activateTabRuntime(id: id) }
            return
        }
        // A preload that failed before committing is dropped: the tab loads the URL itself and shows the error.
        if let preload = topHitPreload, preload.url == url, preload.tabId == id, tab.url == nil,
           preload.engine.isLoading || preload.engine.hasCommittedContent {
            topHitPreload = nil
            engineHost.teardown(engineHost.removeEngine(for: id))
            engineHost.adopt(preload.engine)
            configureEngineRuntime(preload.engine)
            if tab.isMuted { preload.engine.setMuted(true) }
            engineHost.tabAdapter(for: id)?.engineTab = preload.engine
            preload.engine.replayPreloadedNavigation()
            if id == activeTabId { activateTabRuntime(id: id) }
            return
        }
        if let engine = engineHost.engine(for: id) {
            let host = extensionRegistry?.extensionNavigationTarget(for: url)?.url.host?.lowercased()
            // Another window shows this tab: it keeps its engine.
            guard host != engine.extensionHost, id == activeTabId || browserStateStore?.displayedTabIds.contains(id) != true else {
                engine.loadURL(url)
                return
            }
            discardEngine(id)
        }
        createEngine(forTabId: id, url: url)
        if id == activeTabId { activateTabRuntime(id: id) }
    }

    /// Loads `url` out of sight for the active tab while it is blank, so the command bar's Enter on it
    /// swaps the page in (Safari's Preload Top Hit). A tab showing a page only warms the connection: a
    /// swapped-in web view would lose its back list. Nil, or another URL, drops the page loading.
    func preloadTopHit(_ url: URL?) {
        guard url != topHitPreload?.url else { return }
        if let preload = topHitPreload {
            topHitPreload = nil
            engineHost.teardown(preload.engine)
        }
        guard let url, url.scheme == "https" || url.scheme == "http", let tab = activeTab, let engine = activeEngineTab else { return }
        guard tab.url == nil, engineDelegate?.tab(engine, allowsJavaScriptAt: url) != false else {
            engine.preconnect(to: url)
            return
        }
        let preload = engineFactory.createTab(configuration: .init(
            dataStore: dataStore(forTab: tab.id, nativeConfiguration: nil), tabId: tab.id, profileId: profileId, refillsWarmPool: false
        ))
        if let pageContainer { preload.fitView(in: pageContainer.bounds) }
        preload.loadURL(url)
        topHitPreload = (url, tab.id, preload)
    }

    /// Wakes a sleeping tab the pointer rests on, so the page is on its way when the click lands (Chrome loads a bookmark
    /// bar item on hover). One at a time: the previous one, never shown, goes back to sleep, as this one does after 20 s.
    /// Never while the shown page loads, which it would compete with for the network and CPU.
    func warmTab(id: UUID) {
        guard !engineFactory.suppressWarmPool, activeEngineTab?.isLoading != true, tab(for: id)?.isClosed == false else { return }
        wakeUnseen(id)
    }

    /// Loads a sleeping tab out of sight, in place of the one loaded so before it.
    @discardableResult
    private func wakeUnseen(_ id: UUID) -> WKWebViewTab? {
        guard id != activeTabId, engineHost.engine(for: id) == nil, let tab = tab(for: id), tab.url != nil else { return nil }
        sleepWarmedTab()
        guard let engine = ensureLiveEngine(forTabId: id) else { return nil }
        warmedTab = (id, engine)
        if let unseen = updateTab(id: id, mutate: { $0.isLoading = false }) { delegate?.tabManager(self, didUpdateTab: unseen) }
        scheduleWarmSleep()
        return engine
    }

    /// Restarts the wait after which the tab woken unseen sleeps again.
    private func scheduleWarmSleep() {
        warmSleep?.cancel()
        guard let engine = warmedTab?.engine else { return }
        warmSleep = Task { [weak self] in
            try? await Task.sleep(for: .seconds(20))
            guard !Task.isCancelled else { return }
            if self?.warmedTab?.engine === engine { self?.sleepWarmedTab() }
        }
    }

    /// A tab woken unseen that the user opens or uses is awake for good: its row shows its loading from here on.
    private func keepAwake(_ id: UUID) {
        guard let (warmedId, engine) = warmedTab, warmedId == id else { return }
        warmedTab = nil
        if let shown = updateTab(id: id, mutate: { $0.isLoading = engine.isLoading }) { delegate?.tabManager(self, didUpdateTab: shown) }
    }

    /// Hands a tab's page to the sidebar's hover card. A sleeping tab or a closed favorite wakes unseen, even when
    /// warming is held back: the card shows the page now. It waits to sleep again until the card lets go of it.
    func beginGlance(ofTab id: UUID) -> WKWebViewTab? {
        endGlance()
        guard id != activeTabId, let engine = engineHost.engine(for: id) == nil ? wakeUnseen(id) : ensureLiveEngine(forTabId: id) else { return nil }
        if warmedTab?.id == id { warmSleep?.cancel() }
        glancedTabId = id
        browserStateStore?.glancedTabIds.insert(id)
        return engine
    }

    /// The hover card let go of its tab: one it woke sleeps again after the usual wait, unless the user used the page.
    func endGlance() {
        guard let id = glancedTabId else { return }
        glancedTabId = nil
        browserStateStore?.glancedTabIds.remove(id)
        if warmedTab?.id == id { scheduleWarmSleep() }
    }

    /// The user clicked or typed in the glanced page: more than a look, so the tab stays awake as one they opened.
    /// A closed favorite stays closed, so it sleeps again with the card: only opening it keeps its page.
    func keepGlancedTabAwake() {
        if let glancedTabId, tab(for: glancedTabId)?.isClosed == false { keepAwake(glancedTabId) }
    }

    private func sleepWarmedTab() {
        guard let (id, engine) = warmedTab else { return }
        warmedTab = nil
        if engineHost.engine(for: id) === engine { discardEngines([id]) }
    }

    /// A new engine for `url`, in its extension's configuration when it is an extension page, and the
    /// URL to load, normalized to the running extension's host. A page of an extension not loaded
    /// yet is noted: the tab is rebuilt once it loads.
    private func makeEngine(
        tabId: UUID?,
        loading url: URL?,
        nativeConfiguration: WKWebViewConfiguration? = nil,
        markRestoring: Bool = false
    ) -> (engine: WKWebViewTab, url: URL?) {
        let target = nativeConfiguration == nil ? url.flatMap { extensionRegistry?.extensionNavigationTarget(for: $0) } : nil
        let id = tabId ?? UUID()
        let engine = engineHost.createEngine(
            dataStore: dataStore(forTab: id, nativeConfiguration: nativeConfiguration), profileId: profileId, tabId: id,
            nativeConfiguration: nativeConfiguration ?? target?.webViewConfiguration, markRestoring: markRestoring
        )
        engine.extensionHost = target?.url.host?.lowercased()
        configureEngineRuntime(engine)
        if let pageContainer { engine.fitView(in: pageContainer.bounds) }
        let scheme = url?.scheme?.lowercased()
        if target == nil, nativeConfiguration == nil, scheme == "chrome-extension" {
            tabsAwaitingTheirExtension.insert(engine.id)
        } else {
            tabsAwaitingTheirExtension.remove(engine.id)
        }
        return (engine, target?.url ?? url)
    }

    /// A private space's tab browses in a store of its own, so private tabs share no cookies or storage. A page
    /// popup (`nativeConfiguration`) keeps its opener's, and a tab the user opens gets a fresh one.
    func dataStore(forTab id: UUID, nativeConfiguration: WKWebViewConfiguration?) -> WKEngineDataStore {
        let shared = dataStore ?? engineFactory.defaultDataStore()
        guard !shared.backingStore.isPersistent, let profileManager, let spaceId = currentSpaceId else { return shared }
        if let nativeConfiguration {
            return profileManager.adoptEphemeralDataStore(nativeConfiguration.websiteDataStore, forTab: id, in: spaceId)
        }
        return profileManager.ephemeralDataStore(forTab: id, in: spaceId)
    }

    /// `url` overrides the tab's own page and its saved history.
    @discardableResult
    private func createEngine(forTabId id: UUID, url requestedURL: URL? = nil) -> WKWebViewTab? {
        guard engineHost.engine(for: id) == nil,
              let tab = tab(for: id) else { return engineHost.engine(for: id) }

        let (engine, loadURL) = makeEngine(
            tabId: id,
            loading: requestedURL ?? ((tab.isPinned || tab.isBookmarked) ? (tab.homeURL ?? tab.url) : tab.url),
            markRestoring: true
        )
        // A rebuilt engine (discard, crash, extension change) takes back what the tab was set to.
        if tab.isMuted { engine.setMuted(true) }
        engine.isAgentControlled = tab.isAgentControlled

        // A discarded tab's adapter takes the new engine, so extensions keep the tab id they hold, as in
        // Chrome. WebKit asks the adapter for its web view on every lookup, so the swap is enough.
        if let existingAdapter = engineHost.tabAdapter(for: id) {
            existingAdapter.engineTab = engine
            windowAdapter?.add(tab: existingAdapter)
        } else if let registry = extensionRegistry, let window = windowAdapter,
                  let adapter = installExtensionAdapter(tabId: id, engine: engine, window: window) {
            registry.controller.didOpenTab(adapter)
        }

        // An extension tab reloads its page fresh: its saved history may name a stale extension host.
        // A state with no page (a blank tab, or a page whose first load failed) loads the tab's URL instead.
        let savedState = engineHost.consumeSavedInteractionState(for: id)
        stitchTabs.whenWebKitHasStitchCookies(of: dataStore ?? engineFactory.defaultDataStore()) { [weak self, weak engine] in
            guard let self, let engine, engineHost.engine(for: id) === engine else { return }
            if let savedState, requestedURL == nil, engine.extensionHost == nil, engine.restoreInteractionState(savedState) {
                // A state saved before a crash can stop short of the tab's page: that page loads on top of its history.
                if let url = tab.url, engine.wkWebView.backForwardList.currentItem?.url != url { engine.loadURL(url) }
                updateTab(id: id) { $0.isLoading = engine.isLoading }
            } else if let url = loadURL {
                engine.loadURL(url); updateTab(id: id) { $0.isLoading = true }
            }
        }

        return engine
    }

    private func configureEngineRuntime(_ engine: WKWebViewTab) {
        engine.delegate = engineDelegate
        engine.tabManager = self
        engine.adoptExtensionContextMenuItems = { [weak self, weak engine] menu in
            guard let self, let engine, let registry = self.extensionRegistry else { return }
            registry.adoptContextMenuItems(in: menu, tab: self.engineHost.tabAdapter(for: engine.id), isPrivate: engine.isPrivateBrowsing)
        }
    }

    /// Nil for a tab of the other privacy than `window`'s. An unloaded tab (no `engine`) is in the displayed space, whose
    /// privacy the window follows.
    func installExtensionAdapter(tabId: UUID, engine: WKWebViewTab?, window: WindowExtensionAdapter) -> TabExtensionAdapter? {
        // A private tab lives only in the private extension window, which hides it from extensions not allowed there.
        guard engine.map({ $0.isPrivateBrowsing == window.isPrivateWindow }) ?? true else { return nil }
        let adapter = TabExtensionAdapter(tabId: tabId, engineTab: engine, extensionWindow: window, profileId: extensionRegistry?.profileId)
        adapter.tabManager = self
        engineHost.setTabAdapter(adapter, for: tabId)
        window.add(tab: adapter)
        return adapter
    }
}
