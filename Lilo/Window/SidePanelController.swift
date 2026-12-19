import AppKit
import Stitch
import WebKit

/// A window's `chrome.sidePanel`, docked right of the content. One panel at a time, following the active tab: an extension-wide panel
/// stays across switches, a tab-specific one is remembered by its tab. Only the shown panel has a web view, so a hidden one reloads.
@MainActor
final class SidePanelController: NSObject {
    struct Entry: Hashable {
        let extensionId: String
        /// Nil for the extension-wide panel.
        let tabId: UUID?
    }

    /// Chrome's default and minimum width; one width, the user's last, serves every extension panel.
    static let minimumWidth: CGFloat = 360
    private static let widthKey = "sidePanel.width"
    private static let minimumContentWidth: CGFloat = 200

    private unowned let window: MainWindowController
    /// The profile registry of the panels, the window's when the first one opened.
    private weak var registry: ProfileExtensionRegistry?
    /// The extension-wide panel open in the window, and the tab-specific panel open in each tab.
    private var globalEntry: String?
    private var tabEntries: [UUID: String] = [:]
    /// Entries `onOpened` went out for, with the URL their `onClosed` names.
    private var announced: [Entry: URL] = [:]
    private(set) var shown: Entry?
    private var panel: SidePanelView?
    private var loadObservation: NSKeyValueObservation?
    private lazy var divider = makeDivider()
    private var width = unsafe max(CGFloat(UserDefaults.lilo.double(forKey: SidePanelController.widthKey)), SidePanelController.minimumWidth)

    init(window: MainWindowController) {
        self.window = window
    }

    var webView: WKWebView? { panel?.engine?.wkWebView }
    var engineId: UUID? { panel?.engine?.id }
    /// Live Stitch side panel page when showing a `STITCH_VIEW_SIDE_PANEL` view.
    var stitchPage: StitchHostedPage? { panel?.stitchPage }

    /// What the content area leaves on its right for the panel and its divider.
    var reservedWidth: CGFloat { panel.map { $0.frame.width + SplitDividerView.width } ?? 0 }

    private var panelWidth: CGFloat {
        guard let bounds = window.window?.contentView?.bounds else { return width }
        let edges = window.pageEdges()
        let available = bounds.width - edges.left - edges.right
        return max(0, min(width, available - Self.minimumContentWidth - SplitDividerView.width))
    }

    private var handler: SidePanelBridgeHandler { window.context.engineFactory.sidePanelHandler }
    private var activeTabId: UUID? { window.tabManager.activeOpenTabId }

    // MARK: - Requests

    /// `sidePanel.open` and the toolbar action. A tab-specific panel opens in its tab, at once when that
    /// tab is active; an extension-wide one replaces the window's, but leaves a tab-specific panel in
    /// the active tab on screen unless the call named that tab.
    func open(_ extensionId: String, tabSpecific: Bool, in tabId: UUID?) {
        adoptRegistry()
        let active = activeTabId
        if tabSpecific, let tabId {
            setTabEntry(tabId, extensionId)
            if tabId == active { show(Entry(extensionId: extensionId, tabId: tabId), replacing: true) }
            return
        }
        if let tabId, tabId != active { setTabEntry(tabId, nil) }
        setGlobalEntry(extensionId)
        if shown?.tabId != nil, tabId != active { return }
        show(Entry(extensionId: extensionId, tabId: nil), replacing: true)
    }

    /// `sidePanel.close`: only the extension's own panel, for the tab or the window named.
    func close(_ extensionId: String, tabId: UUID?) {
        if let tabId {
            guard tabEntries[tabId] == extensionId else { return }
            if shown == Entry(extensionId: extensionId, tabId: tabId) { closePanel() } else { setTabEntry(tabId, nil) }
        } else if shown == Entry(extensionId: extensionId, tabId: nil) {
            closePanel()
        } else if globalEntry == extensionId {
            setGlobalEntry(nil)
        }
    }

    func toggle(_ extensionId: String, tabSpecific: Bool) {
        if shown?.extensionId == extensionId { closePanel() } else { open(extensionId, tabSpecific: tabSpecific, in: activeTabId) }
    }

    /// Opens a Stitch `STITCH_VIEW_SIDE_PANEL` panel directly for `extensionId` using the URL resolved in Rust.
    func openStitch(
        _ extensionId: String, tabId: UUID?, session: StitchSessionRef, urlString: String, windowId: Int32 = -1, openerTabId: Int32 = -1
    ) {
        adoptRegistry()
        guard let url = URL(string: urlString), url.scheme == "chrome-extension",
              let contentView = window.window?.contentView else { return }
        if session.isPrivate, registry?.context(for: extensionId)?.hasAccessToPrivateData != true { return }
        let entry = Entry(extensionId: extensionId, tabId: tabId)
        if let tabId { setTabEntry(tabId, extensionId) } else { setGlobalEntry(extensionId) }
        shown = entry
        loadObservation = nil
        panel?.teardown()
        panel?.removeFromSuperview()
        panel = nil

        let host = NSView(frame: NSRect(x: 0, y: 0, width: max(panelWidth, Self.minimumWidth), height: 480))
        host.wantsLayer = true
        let scale = window.window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2
        let flags: UInt32 = session.isPrivate ? UInt32(STITCH_EXTENSION_TAB_INCOGNITO) : 0
        let safeWindow: Int32 = windowId >= 1 ? windowId : 0
        let initialTab = StitchExtensionTab(
            window: safeWindow, index: 0, opener: openerTabId, group: -1, split_view: -1, flags: flags
        )
        guard let page = try? StitchHostedPage(
            session: session,
            url: urlString,
            kind: .sidePanel,
            initialTab: initialTab,
            width: max(Int(host.bounds.width), 320),
            height: max(Int(host.bounds.height), 480),
            scale: scale,
            visibility: .visible
        ) else {
            shown = nil
            divider.removeFromSuperview()
            return
        }
        try? page.attach(to: host)
        unsafe page.onUpdate = { [weak self] update in
            for unsafe event in unsafe UnsafeBufferPointer(start: update.pointee.events, count: update.pointee.event_count)
            where unsafe event.kind == UInt32(STITCH_EVENT_CLOSE)
                || (event.kind == UInt32(STITCH_EVENT_PAGE_ASK) && event.id == UInt64(STITCH_PAGE_ASK_CLOSE)) {
                self?.closePanel()
                return
            }
        }
        let context = registry?.context(for: extensionId)
        let title = context?.webExtension.displayName ?? extensionId
        let icon = context?.webExtension.icon(for: CGSize(width: 16, height: 16))
        let panel = SidePanelView(
            stitchPage: page,
            hostView: host,
            url: url,
            title: title,
            icon: icon,
            background: window.currentContentSurfaceColor
        )
        panel.onClose = { [weak self] in self?.closePanel() }
        panel.autoresizingMask = [.minXMargin, .height]
        divider.autoresizingMask = [.minXMargin, .height]
        contentView.addSubview(panel, positioned: .above, relativeTo: window.windowFrameView)
        contentView.addSubview(divider, positioned: .above, relativeTo: panel)
        self.panel = panel
        layoutPanel()
        window.updateContentContainerFrame(animated: false)
        window.bridgeRouter.send(event: "sidePanelWidthChanged", data: ["width": reservedWidth])
    }

    func toggleStitch(_ extensionId: String, tabId: UUID?, session: StitchSessionRef, urlString: String) {
        if shown?.extensionId == extensionId, panel?.stitchPage != nil {
            closePanel()
        } else {
            openStitch(extensionId, tabId: tabId, session: session, urlString: urlString)
        }
    }

    /// Updates or closes a live Stitch side panel when `sidePanel.setOptions` changes its URL or enabled state.
    func updateStitchOptions(_ extensionId: String, urlString: String?, enabled: Bool) {
        guard shown?.extensionId == extensionId, let panel, panel.stitchPage != nil else { return }
        guard enabled, let urlString, let url = URL(string: urlString), url.scheme == "chrome-extension" else {
            closePanel()
            return
        }
        if panel.url != url { panel.load(url) }
    }

    /// The header's close button, `window.close()` in the panel and a toolbar toggle: as in Chrome the
    /// window's extension-wide panel and the active tab's own panel close; other tabs keep theirs.
    func closePanel() {
        if let active = activeTabId { setTabEntry(active, nil) }
        setGlobalEntry(nil)
        show(nil, replacing: true)
    }

    // MARK: - Window events

    /// Picks the panel for the newly active tab, in Chrome's order: the tab's own open panel, then
    /// the shown extension's panel, then the window's extension-wide one.
    func activeTabDidChange() {
        guard registry != nil else { return }
        guard registry === window.profileContext?.extensions else { return closeAll() }
        for tabId in tabEntries.keys where window.context.browserState.owningSpaceId(forTab: tabId) == nil {
            setTabEntry(tabId, nil)
        }
        guard let active = activeTabId else { return }
        if let extensionId = tabEntries[active] {
            return show(Entry(extensionId: extensionId, tabId: active), replacing: false)
        }
        guard shown != nil || globalEntry != nil else { return }
        let next = [shown?.extensionId, globalEntry].lazy.compactMap { $0 }.first { self.url(of: Entry(extensionId: $0, tabId: nil)) != nil }
        guard let next else {
            setGlobalEntry(nil)
            return show(nil, replacing: false)
        }
        let tabSpecific = Entry(extensionId: next, tabId: active)
        show(url(of: tabSpecific) != nil ? tabSpecific : Entry(extensionId: next, tabId: nil), replacing: false)
    }

    /// The extension's options changed: a panel they no longer enable closes, the shown one with the
    /// whole panel, and the shown one loads its new path in place.
    func optionsDidChange(of extensionId: String) {
        guard registry != nil else { return }
        if let shown, shown.extensionId == extensionId, url(of: shown) == nil { return closePanel() }
        if globalEntry == extensionId, url(of: Entry(extensionId: extensionId, tabId: nil)) == nil { setGlobalEntry(nil) }
        for (tabId, id) in tabEntries where id == extensionId && url(of: Entry(extensionId: id, tabId: tabId)) == nil {
            setTabEntry(tabId, nil)
        }
        if let shown, shown.extensionId == extensionId, let url = url(of: shown), let panel, panel.url != url {
            panel.load(url)
        }
    }

    func tabWillClose(_ tabId: UUID) {
        setTabEntry(tabId, nil)
    }

    /// The extension's pages are gone with it: its panels close without events.
    func extensionDidUnload(_ extensionId: String) {
        announced = announced.filter { $0.key.extensionId != extensionId }
        if globalEntry == extensionId { globalEntry = nil }
        tabEntries = tabEntries.filter { $0.value != extensionId }
        if shown?.extensionId == extensionId { show(nil, replacing: false) }
    }

    /// The window closes or shows another profile: every panel closes, each with its `onClosed`.
    func closeAll() {
        globalEntry = nil
        tabEntries = [:]
        for entry in announced.keys { retire(entry) }
        show(nil, replacing: false)
        registry = nil
    }

    /// The sidebar's accent, which the divider takes on hover as the sidebar's edge does.
    func setAccentColor(_ css: String) {
        divider.hoverTint = NSColor(cssHex: css)
    }

    /// Hover follows the window's pointer monitor, which sees every move, as the split dividers' does.
    func pointerMoved(to windowPoint: NSPoint) {
        guard panel != nil, let contentView = window.window?.contentView else { return }
        divider.setHovered(divider.frame.contains(contentView.convert(windowPoint, from: nil)))
    }

    /// `color` is the Space's resolved color for the panel's surface; `frameColor` is what the frame bands paint.
    func setFrameColor(_ color: NSColor, frameColor: NSColor) {
        setDividerFrameColor(frameColor)
        guard let panel else { return }
        let surface = color.contentSurfaceColor
        panel.layer?.backgroundColor = surface.cgColor
        panel.engine?.applyPageBackgroundColor(surface)
    }

    /// The divider's bites and hover take the frame color; the gap is the frame's own band, so its fill stays clear.
    func setDividerFrameColor(_ color: NSColor, animated: Bool = true) {
        divider.setFrameColor(color, gapColor: .clear, animated: animated)
    }

    // MARK: - State

    private func adoptRegistry() {
        let current = window.profileContext?.extensions
        if registry !== current { closeAll() }
        registry = current
    }

    private func url(of entry: Entry) -> URL? {
        registry.flatMap { handler.panelURL(entry.extensionId, tabId: entry.tabId, registry: $0) }
    }

    private func setTabEntry(_ tabId: UUID, _ extensionId: String?) {
        let previous = tabEntries[tabId]
        guard previous != extensionId else { return }
        tabEntries[tabId] = extensionId
        previous.map { retire(Entry(extensionId: $0, tabId: tabId)) }
    }

    private func setGlobalEntry(_ extensionId: String?) {
        guard globalEntry != extensionId else { return }
        let previous = globalEntry
        globalEntry = extensionId
        previous.map { retire(Entry(extensionId: $0, tabId: nil)) }
    }

    /// Puts `next` on screen, active in its scope. A tab switch keeps the entry it hides open for
    /// later; any other change closes it (`replacing`), as Chrome reports a replaced panel closed.
    private func show(_ next: Entry?, replacing: Bool) {
        if let next {
            if let active = activeTabId { setTabEntry(active, next.tabId == nil ? nil : next.extensionId) }
            if next.tabId == nil { setGlobalEntry(next.extensionId) }
        }
        // A private space is a window the extension cannot see without private access: its panel stays open, hidden there.
        let next = next.flatMap { window.tabManager.windowAdapter?.isPrivateWindow != true
            || registry?.context(for: $0.extensionId)?.hasAccessToPrivateData == true ? $0 : nil }
        guard next != shown else { return }
        if replacing, let shown { retire(shown) }
        shown = next
        loadObservation = nil
        panel?.teardown()
        panel?.removeFromSuperview()
        panel = nil
        if let next, let registry, let context = registry.context(for: next.extensionId), let url = url(of: next) {
            present(next, url: url, context: context)
        } else {
            shown = nil
            divider.removeFromSuperview()
        }
        window.updateContentContainerFrame(animated: false)
        window.bridgeRouter.send(event: "sidePanelWidthChanged", data: ["width": reservedWidth])
    }

    private func present(_ entry: Entry, url: URL, context: WKWebExtensionContext) {
        guard let contentView = window.window?.contentView else { return }
        let configuration = context.pageWebViewConfiguration ?? WKWebViewConfiguration()
        // WKPreferences._setStorageBlockingPolicy: (AllowAll), which KVC resolves: a site the panel frames keeps its own
        // localStorage, as in Chrome, instead of a transient one. The panel only: WebKit groups processes by this policy.
        if configuration.preferences.responds(to: NSSelectorFromString("_setStorageBlockingPolicy:")) {
            configuration.preferences.setValue(0, forKey: "storageBlockingPolicy")
        }
        let engine = WKWebViewTab(webView: PageWebView(frame: .zero, configuration: configuration))
        window.configureEngineIfNeeded(engine)
        engine.wkWebView.isInspectable = context.isInspectable
        engine.applyPageBackgroundColor(window.currentContentSurfaceColor)
        let panel = SidePanelView(
            engine: engine,
            title: context.webExtension.displayName ?? "",
            icon: context.webExtension.icon(for: CGSize(width: 16, height: 16)),
            background: window.currentContentSurfaceColor
        )
        panel.onClose = { [weak self] in self?.closePanel() }
        panel.autoresizingMask = [.minXMargin, .height]
        divider.autoresizingMask = [.minXMargin, .height]
        // The frame's opaque right band includes the room reserved for the panel.
        contentView.addSubview(panel, positioned: .above, relativeTo: window.windowFrameView)
        contentView.addSubview(divider, positioned: .above, relativeTo: panel)
        self.panel = panel
        layoutPanel()
        // `onOpened` waits for the first load, so `runtime.getContexts` in its listener lists the panel.
        if announced[entry] == nil {
            loadObservation = engine.wkWebView.observe(\.isLoading, options: [.new]) { [weak self] _, change in
                guard change.newValue == false else { return }
                MainActor.assumeIsolated {
                    guard let self, self.shown == entry, self.announced[entry] == nil else { return }
                    self.loadObservation = nil
                    let loaded = self.panel?.url ?? url
                    self.announced[entry] = loaded
                    self.emit("onOpened", entry, url: loaded)
                }
            }
        }
        panel.load(url)
    }

    /// Fits the panel to the room the window and the sidebar leave it, and tells the chrome when its width changes.
    func fitToWindow() {
        let reserved = reservedWidth
        layoutPanel()
        if reservedWidth != reserved { window.bridgeRouter.send(event: "sidePanelWidthChanged", data: ["width": reservedWidth]) }
    }

    private func layoutPanel() {
        guard let panel, let bounds = window.window?.contentView?.bounds else { return }
        let edges = window.pageEdges()
        let width = panelWidth
        // A card of its own beside the page and the bar over it, from the top inset; a strip on top spans it, so it starts below.
        let top = window.tabLayout.position == .top ? edges.top : MainWindowController.contentInset
        panel.frame = NSRect(x: bounds.maxX - edges.right - width, y: edges.bottom, width: width, height: max(0, bounds.height - top - edges.bottom))
        divider.frame = NSRect(x: panel.frame.minX - SplitDividerView.width, y: edges.bottom, width: SplitDividerView.width, height: panel.frame.height)
    }

    private func retire(_ entry: Entry) {
        guard let url = announced.removeValue(forKey: entry) else { return }
        emit("onClosed", entry, url: url)
    }

    /// Native knows windows and tabs by their place in WebKit's lists; JS turns those into ids.
    private func emit(_ event: String, _ entry: Entry, url: URL) {
        guard let registry else { return }
        var info: [String: Any] = ["path": url.path]
        // A tab's own position names its window: a private tab's is not the window's first extension window.
        if let tabId = entry.tabId, let adapter = window.tabManager.tabAdapter(for: tabId),
           let position = registry.tabPosition(of: adapter, extensionId: entry.extensionId) {
            info["windowPosition"] = position["windowPosition"]
            info["index"] = position["index"]
        } else {
            info["windowPosition"] = window.tabManager.windowAdapter.flatMap { registry.windowPosition(of: $0, extensionId: entry.extensionId) } ?? -1
        }
        registry.gapEvents.emit("sidePanel", event, args: [info], to: [entry.extensionId])
    }

    // MARK: - Resizing

    private func makeDivider() -> SplitDividerView {
        let divider = SplitDividerView()
        divider.setFrameColor(window.currentFrameColor, gapColor: .clear, animated: false)
        divider.addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .cursorUpdate, .activeInKeyWindow, .inVisibleRect], owner: self))
        divider.onSuperviewResize = { [weak self] in
            guard let self else { return }
            let reserved = reservedWidth
            fitToWindow()
            // The window's own resize already lays out the content and its frame: only a new panel width moves them.
            if reservedWidth != reserved { window.updateContentContainerFrame(animated: false) }
        }
        divider.onDrag = { [weak self] point in
            guard let self, let bounds = window.window?.contentView?.bounds else { return }
            width = max(Self.minimumWidth, bounds.maxX - window.pageEdges().right - point.x - SplitDividerView.width / 2)
            layoutPanel()
            window.updateContentContainerFrame(animated: false)
        }
        divider.onDragEnd = { [weak self] in
            guard let self else { return }
            width = max(Self.minimumWidth, panelWidth)
            unsafe UserDefaults.lilo.set(Double(width), forKey: Self.widthKey)
            window.bridgeRouter.send(event: "sidePanelWidthChanged", data: ["width": reservedWidth])
        }
        return divider
    }

    @objc func mouseEntered(with event: NSEvent) { divider.setHovered(true) }
    @objc func mouseExited(with event: NSEvent) { divider.setHovered(false) }
    @objc func cursorUpdate(with event: NSEvent) { NSCursor.resizeLeftRight.set() }
}

/// The side panel: a header with the extension's icon, name and a close button, above its page.
@MainActor
final class SidePanelView: NSView {
    private static let headerHeight: CGFloat = 36

    let engine: WKWebViewTab?
    private(set) var stitchPage: StitchHostedPage?
    private var stitchURL: URL?
    private let bodyView: NSView
    var onClose: (() -> Void)?
    private let header = NSView()
    private let iconView = NSImageView()
    private let titleField: NSTextField
    private let closeButton: NSButton

    var url: URL? { engine?.wkWebView.url ?? stitchURL }

    init(engine: WKWebViewTab, title: String, icon: NSImage?, background: NSColor) {
        self.engine = engine
        self.stitchPage = nil
        self.bodyView = engine.view
        titleField = NSTextField(labelWithString: title)
        closeButton = NSButton(image: NSImage(systemSymbolName: "xmark", accessibilityDescription: "Close".localized) ?? NSImage(), target: nil, action: nil)
        super.init(frame: .zero)
        configure(icon: icon, background: background)
    }

    init(stitchPage: StitchHostedPage, hostView: NSView, url: URL, title: String, icon: NSImage?, background: NSColor) {
        self.engine = nil
        self.stitchPage = stitchPage
        self.stitchURL = url
        self.bodyView = hostView
        titleField = NSTextField(labelWithString: title)
        closeButton = NSButton(image: NSImage(systemSymbolName: "xmark", accessibilityDescription: "Close".localized) ?? NSImage(), target: nil, action: nil)
        super.init(frame: .zero)
        configure(icon: icon, background: background)
    }

    private func configure(icon: NSImage?, background: NSColor) {
        wantsLayer = true
        layer?.backgroundColor = background.cgColor
        // The panel sits above the window frame, so it rounds its own corners like the content's.
        layer?.cornerRadius = WindowFrameView.contentCornerRadius
        layer?.masksToBounds = true
        iconView.image = icon
        // The extension's name follows it.
        iconView.setAccessibilityElement(false)
        titleField.font = .systemFont(ofSize: 13, weight: .semibold)
        titleField.lineBreakMode = .byTruncatingTail
        closeButton.isBordered = false
        closeButton.toolTip = "Close".localized
        closeButton.target = self
        closeButton.action = #selector(closeAction(_:))
        [iconView, titleField, closeButton].forEach(header.addSubview)
        addSubview(header)
        addSubview(bodyView)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }

    override var isFlipped: Bool { true }

    func load(_ url: URL) {
        if let engine {
            engine.loadURL(url)
        } else if let stitchPage {
            stitchURL = url
            try? stitchPage.load(url.absoluteString)
        }
    }

    func teardown() {
        engine?.teardown()
        stitchPage = nil
    }

    override func layout() {
        super.layout()
        let height = Self.headerHeight
        header.frame = NSRect(x: 0, y: 0, width: bounds.width, height: height)
        iconView.frame = NSRect(x: 12, y: (height - 16) / 2, width: 16, height: 16)
        closeButton.frame = NSRect(x: bounds.width - 34, y: (height - 26) / 2, width: 26, height: 26)
        let titleHeight = titleField.intrinsicContentSize.height
        titleField.frame = NSRect(x: iconView.frame.maxX + 8, y: ((height - titleHeight) / 2).rounded(), width: max(0, closeButton.frame.minX - iconView.frame.maxX - 16), height: titleHeight)
        bodyView.frame = NSRect(x: 0, y: height, width: bounds.width, height: max(0, bounds.height - height))
        try? stitchPage?.hostChanged()
    }

    @objc private func closeAction(_ sender: Any?) { onClose?() }
}
