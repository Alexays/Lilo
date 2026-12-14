import AppKit
import OSLog
import ScreenTime
import Security
import WebKit

extension Comparable {
    func clamped(to range: ClosedRange<Self>) -> Self {
        min(max(self, range.lowerBound), range.upperBound)
    }
}

private final class LiloWindow: NSWindow {
    // Headless: a window the web views live in, never one the user sees, clicks or types into.
    override var canBecomeKey: Bool { !Headless.isOn && super.canBecomeKey }
    override var canBecomeMain: Bool { !Headless.isOn && super.canBecomeMain }

    override var contentLayoutRect: NSRect {
        contentView?.bounds ?? super.contentLayoutRect
    }

    /// When the window was last ordered in while the system had not yet told whether it shows; 0 once it told or the grace ended.
    private var orderedInAt: UInt64 = 0
    private static let occlusionGrace = DispatchTimeInterval.seconds(2)

    /// A window just ordered in counts as visible until the system tells (its notification can take seconds under
    /// load), as Chrome treats a window it opens: its views draw their first frame at once. One ordered in fully
    /// covered never hears a change, so the system's state stands after a grace period.
    override var occlusionState: NSWindow.OcclusionState {
        let state = super.occlusionState
        guard orderedInAt != 0 else { return state }
        if state.contains(.visible) { orderedInAt = 0 }
        return state.union(.visible)
    }

    override func order(_ place: NSWindow.OrderingMode, relativeTo otherWin: Int) {
        let orderingIn = place != .out && !isVisible
        if place == .out { orderedInAt = 0 }
        super.order(place, relativeTo: otherWin)
        guard orderingIn, !super.occlusionState.contains(.visible) else { return }
        StartupMetrics.markOnce("windowOrderedIn")
        let at = DispatchTime.now().uptimeNanoseconds
        orderedInAt = at
        let center = NotificationCenter.default
        center.post(name: NSWindow.didChangeOcclusionStateNotification, object: self)
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.occlusionGrace) { [weak self] in
            guard let self, orderedInAt == at else { return }
            orderedInAt = 0
            if !occlusionState.contains(.visible) { center.post(name: NSWindow.didChangeOcclusionStateNotification, object: self) }
        }
    }

    /// An agent tab this window does not show never takes the keyboard: WebKit asks for it when an
    /// agent click focuses a field, and granting it would pull focus from what the user is typing in.
    override func makeFirstResponder(_ responder: NSResponder?) -> Bool {
        if let controller = windowController as? MainWindowController, controller.isShowingWhatsNew,
           responder is NSView, !controller.contains(responder: responder) { return false }
        if let view = responder as? NSView,
           let webView = sequence(first: view, next: unsafe \.superview).lazy.compactMap({ $0 as? WKWebView }).first,
           let controller = windowController as? MainWindowController,
           let engine = controller.tabManager.engineTab(forWebView: webView),
           engine.isAgentControlled, !controller.displayedTabIds.contains(engine.id) {
            return false
        }
        // A page under its tab-modal dialog hands the keyboard to the dialog.
        if let page = responder as? NSView, page is WKWebView || page is StitchTabView,
           let dialog = page.subviews.last(where: { $0 is TabModalDialogView }) as? TabModalDialogView {
            return dialog.focus()
        }
        return super.makeFirstResponder(responder)
    }
}

private final class LiloContentView: NSView {
    override var safeAreaInsets: NSEdgeInsets { NSEdgeInsetsZero }
    override var safeAreaRect: NSRect { bounds }
}

/// Holds the page views. A page kept rendering under the shown one (a shared tab, an agent's tab, an
/// inspected tab) stays out of the accessibility tree, so VoiceOver reads only the page on screen.
final class ContentContainerView: NSView {
    /// Under a shown page smaller than the container (an agent set its viewport): an opaque backdrop in the
    /// frame color, so the agent pages kept rendering below it do not show around it.
    private let stage: NSView = {
        let view = NSView()
        view.wantsLayer = true
        view.autoresizingMask = [.width, .height]
        return view
    }()

    var stageColor = NSColor.windowBackgroundColor {
        didSet { stage.layer?.backgroundColor = stageColor.cgColor }
    }

    /// Puts the stage right under `view`, the shown page, when it has a fixed size that leaves part of the
    /// container uncovered; takes it away otherwise. A fixed-size page that is not the shown one changes nothing.
    func updateStage(under view: NSView, fixedSize: Bool) {
        if fixedSize, subviews.last(where: { $0 !== stage }) !== view { return }
        guard fixedSize, unsafe view.superview === self, !view.frame.contains(bounds) else {
            stage.removeFromSuperview()
            return
        }
        stage.frame = bounds
        stage.layer?.backgroundColor = stageColor.cgColor
        addSubview(stage, positioned: .below, relativeTo: view)
    }

    override func accessibilityChildren() -> [Any]? {
        let shown = subviews.filter { !$0.isHidden }
        // Only what VoiceOver reads covers a page: the split focus ring sits on the pane it rings. The stage
        // reads as nothing but covers what is below it.
        let exposed = shown.map { unsafe $0 === stage || !NSAccessibility.unignoredChildren(from: [$0]).isEmpty }
        let uncovered = shown.indices.filter { index in
            // An agent's page keeps its own size and may run past the container; the panes of a
            // split above it cover it together.
            let cover = shown.indices[(index + 1)...].filter { exposed[$0] }.reduce(NSRect.null) { $0.union(shown[$1].frame) }
            // A pane's dock holds the inspector docked beside its page, which no later view covers.
            return shown[index] is SplitPaneDockView || !cover.contains(shown[index].frame.intersection(bounds))
        }.map { shown[$0] }
        guard uncovered.count < shown.count else { return super.accessibilityChildren() }
        // A web view hands VoiceOver a remote element, not itself: resolve each kept view to what it exposes.
        return unsafe NSAccessibility.unignoredChildren(from: uncovered)
    }
}

final class MainWindowController: NSWindowController {
    nonisolated static let logger = Logger(liloCategory: "MainWindowController")

    static let defaultSidebarWidth: CGFloat = 256
    /// Down to the rail's detent: the chrome folds a narrower sidebar to the rail.
    static let sidebarWidthRange: ClosedRange<CGFloat> = 150...480
    /// The icon rail's width, the content inset aside: its icons' column.
    static let sidebarRailWidth: CGFloat = 84
    static let contentInset: CGFloat = 8
    /// Matches the 320px of `--sidebar-fitted-width` in the chrome UI's global.css.
    static let minimumContentWidth: CGFloat = 320
    /// These mirror `--top-strip-height` and `--page-toolbar-height` in global.css; the tabs at the bottom take the top strip's height.
    /// A bar over the page sits inside the content inset, centered on the traffic lights at 26pt.
    static let topStripHeight: CGFloat = 44
    static let pageToolbarHeight: CGFloat = 44
    /// With the tabs at the bottom and no address over the page, the lights sit 15pt in, as in the corner.
    static let compactToolbarHeight: CGFloat = 44
    /// Bounds main-thread archive encoding at switch and quit, and the disk footprint.
    static let maxPersistedInteractionStatesPerSpace = 10

    /// AppKit holds the delegate weakly, so the picker must be retained while its popover is up.
    var activeSharePicker: NSSharingServicePicker?
    /// The capture this window's screenshot editor shows, held by `ChromeUIResources`.
    var screenshotCaptureId: String?
    /// Captures copied, held by `ChromeUIResources` while their card can still open or save
    /// them, with the name each saves under.
    var copiedCaptures: [String: (image: URL, filename: String)] = [:]

    /// Screen Time's web usage and its parental limits, one per web page the window shows (the active tab, or each pane of
    /// its split), keyed by tab. Each view sits over its tab's place: it shows the block screen and lets every event through otherwise.
    var screenTime: [UUID: STWebpageController] = [:]
    var screenTimeObservations: [ObjectIdentifier: NSKeyValueObservation] = [:]
    /// Tabs whose page Screen Time blocks: their view never shows in the window, which leaves their place to the block screen.
    var screenTimeBlockedTabIds: Set<UUID> = [] {
        didSet {
            guard screenTimeBlockedTabIds != oldValue else { return }
            if tabManager.activeSplit != nil {
                layoutSplitContent()
            } else if let tab = tabManager.activeTab, let view = tabManager.stitchTabs.view(for: tab.id) {
                showStitchTabView(view, for: tab)
            }
        }
    }

    /// Sized to real memory headroom rather than a flat count: discarding a foreground tab costs a
    /// re-navigation, so a roomy machine keeps tabs live and lets memory pressure do the reclaiming.
    var adaptiveForegroundEngineBudget: Int {
        if context.hiddenSpaceLifecycle.isConstrainedPower { return context.lifecycleConfig.constrainedForegroundEngineBudget }
        let ramGB = Double(ProcessInfo.processInfo.physicalMemory) / 1_073_741_824
        let base: Int
        switch ramGB {
        case 32...: base = 24
        case 16..<32: base = 16
        default: base = 10
        }
        return max(1, Int((Double(base) * context.lifecycleConfig.foregroundEngineBudgetMultiplier).rounded()))
    }

    struct PendingPermissionRequest {
        let id: UUID
        let tabId: UUID
        let type: String
        let origin: String
        let completion: (Bool) -> Void
        let timeoutWork: DispatchWorkItem
    }

    /// Decoded off the main thread during setupDatabase. Consumed once, keyed on the exact profile and
    /// space pair, so a wrong prediction just falls back to the sync load.
    struct PreloadedSpaceRestoreState: Sendable {
        let profileId: UUID
        let spaceId: UUID
        let interactionStates: [UUID: Data]
    }

    var preloadedSpaceRestoreState: PreloadedSpaceRestoreState?
    /// Background decode of the initial space's tab tree, launched during setupDatabase and awaited
    /// before the restore consumes preloadedSpaceRestoreState.
    var preloadedSpaceRestoreTask: Task<PreloadedSpaceRestoreState?, Never>?

    let context: BrowserContext
    /// What the window shows first: the restored session, or a space it was opened on.
    enum Launch: Equatable {
        case restoreSession
        case space(UUID, frame: NSRect?, opening: Opening)
    }
    /// What a window opened on a space shows on it.
    enum Opening: Equatable {
        case nothing
        case newTab
        case urls([URL])
        case tab(UUID)
    }
    let launch: Launch
    /// Context of the profile owning the displayed space; nil before the first space is shown.
    var profileContext: ProfileContext?
    /// This window's number in lilo-core, its restore slot plus one: what the core's sidebar patches name it by. 0 until
    /// the window registry gives it one.
    var coreWindowNumber = 0 {
        didSet { chromeView.coreWindow = coreWindowNumber }
    }
    /// While its import runs and until its page closes, tabs extensions open on their own stay in the background.
    var holdsExtensionTabsInBackground = false
    /// Tabs this window's content area shows (the active tab, or every pane of its split).
    var displayedTabIds: Set<UUID> = []
    /// Selected tab another window shows, offered back through the content placeholder.
    var placeholderTabId: UUID?
    /// The tab this window last selected in each space it left: it returns to it.
    var activeTabBySpace: [UUID: UUID] = [:]
    /// The active tab of the Space a slide brings in, readied until the switch shows it or the slide stops short.
    var preparedSpaceTab: (id: UUID, view: NSView)?
    /// The spaces this window showed, most recent first: a deleted space hands the window back to them.
    var recentSpaceIds: [UUID] = []
    /// The tabs this window showed, most recent first, each with when it was left.
    var recentTabs: [(id: UUID, leftAt: Date?)] = []
    /// The last tab a page opened from a link, while that page stays selected: the next one goes after it.
    var lastTabOpenedFromLink: (openerId: UUID, tabId: UUID)?
    /// The modifiers held when the recent tabs switcher opened; nil while it is closed.
    var tabSwitcherModifiers: NSEvent.ModifierFlags?
    let chromeInteractiveZones = ChromeInteractiveZoneStore()
    /// Whether the find bar was open as the active page's last navigation started: its commit then closes the bar.
    var findBarOpenAtNavigationStart = false
    let bridgeRouter = BridgeRouter()
    /// The chrome page; it loads once the window's views are laid out (loadChromeUI).
    lazy var chromeView = ChromeView(frame: .zero)
    /// Sized and added to the window by setupViews.
    var contentContainerView: NSView = ContentContainerView()
    /// Keeps a backgrounded call visible: its web view moves into an always-on-top panel.
    let floatingTabPanel = FloatingTabPanelController()
    /// Page popups this window opened, keyed by their engine id.
    var pagePopups: [UUID: PagePopupController] = [:]
    /// Little windows this window opened, keyed by their engine id.
    var littleWindows: [UUID: LittleWindowController] = [:]
    /// Tabs whose external app prompt is showing.
    var externalAppPromptTabs: Set<UUID> = []
    /// The extension side panel docked right of the content.
    lazy var sidePanel = SidePanelController(window: self)
    /// The Changes peek over a terminal, if one is open.
    var changesPeek: (tabId: UUID, peek: PagePeekView, view: ChangesView)?
    var changesPeekClosedByClick: (tabId: UUID, time: TimeInterval)?
    /// Terminals whose "waiting for you" notification goes out on the next pass, and the text a
    /// program sent with its own notification, used as the body when the screen shows no question.
    var terminalAttentionPending = Set<UUID>()
    var terminalNotificationTexts: [UUID: (title: String, body: String)] = [:]
    /// Keeps a backgrounded call visible while the app is active: scaled dock in the sidebar.
    let tabDock = TabDockController()
    /// A pinned tab's or a favorite's live page in the sidebar's hover card.
    let tabGlance = TabGlanceController()
    let documentPiP = DocumentPiPController()
    /// The call tab asked for its PiP window on being left, until the window opens or the fallback runs.
    weak var awaitingDocumentPiP: WKWebViewTab?
    /// getDisplayMedia tab-share frame ferry (one session at a time).
    let tabShareSessions = TabShareSessionController()
    /// Pages awaiting a tab-share picker choice from the chrome UI, keyed by request id.
    var pendingTabSharePickerRequests: [String: (requester: NSView?, wantsAudio: Bool, continuation: CheckedContinuation<TabSharePickerChoice, Never>)] = [:]
    /// Opaque native frame between the content web view and the chrome overlay. Click-through.
    var windowFrameView: WindowFrameView?
    /// Under everything while the shown Space is made of glass; the frame above it turns translucent.
    var glassView: NSGlassEffectView?

    // MARK: - Tab Management

    let tabManager: TabManager
    /// Inputs `syncActiveBrowserState` folds into the store, as of the last sync. Unchanged means the
    /// sync is skipped. Any input that is not cheaply checkable forces a sync, so a false skip is impossible.
    private var lastSyncedActiveStateSignature: ActiveStateSyncSignature?
    /// Tab whose activation the last `.activateTab` command already shipped to the chrome, so the
    /// runtime activation that follows it does not send a second patch.
    private var activationAnnouncedByCommand: UUID?
    /// Tabs currently showing reader mode; toggling reloads the page to exit.
    var readerModeTabs: Set<UUID> = []
    /// The responsive preview the chrome shows, so a tab switch that keeps it sends nothing.
    var sentResponsiveMode: ResponsiveMode?
    /// The terminals last sent to the chrome, so an unchanged list costs no bridge message.
    var sentTerminals: [TerminalSummary]?
    lazy var pageTranslator = PageTranslator()
    lazy var splitPanes = SplitPanesController(controller: self)
    /// Last observed Command-key state, used to push hover-pill "open in background" hints.
    var lastCommandKeyDown = false
    /// The shortcut left to the focused page, which WebKit sends back through the key monitor when the page lets it go.
    var keyLeftToPage: NSEvent?
    /// The shortcut Settings is recording: the next key press binds it instead of reaching anything else.
    var recordingShortcutId: String?
    var sidebarWidth: CGFloat = MainWindowController.defaultSidebarWidth
    var sidebarExpandedWidth: CGFloat = MainWindowController.defaultSidebarWidth
    /// Tabs left or right fold to an icon rail; `sidebarExpandedWidth` keeps the width they unfold to.
    var sidebarRail = false
    var sidebarVisible = true
    var toolbarVisible = true
    var tabLayout = TabLayout.cached
    var sidebarOverlayVisible = false
    var sidebarCollapseLocked = false
    var sidebarRevealedByLock = false
    var restoredStartupSpaceIdsByProfile: [UUID: [String: UUID]] = [:]
    var storedWindowBackgroundColor: String?
    /// The CSS background of the system screen covering the page, which the bar takes over the page's color.
    var systemScreenBarColor: String?
    /// A system screen (Settings, History, Downloads, ...) covers the page in the chrome; ⌘W closes it first.
    var pageShellOpen = false
    /// Set while the chrome shows a Space that follows the wallpaper.
    var wallpaperColorObservers: [(NotificationCenter, NSObjectProtocol)] = []
    /// The wallpaper last read, by path and date, and what it sent: nil while it is read.
    var wallpaperSent: (key: String, payload: [String: String]?)?
    /// The color applyWindowChromeColors last painted everywhere, so a resend of it is a no-op.
    var lastAppliedWindowChromeColor: NSColor?
    /// The color the window frame paints, glass wash included: new dividers take it.
    var currentFrameColor: NSColor {
        windowFrameView?.frameColor.flatMap(NSColor.init(cgColor:)) ?? Self.defaultSidebarBackgroundColor()
    }
    var didStartChromeUILoad = false
    var didReceiveChromeReady = false
    var didChromeVisualReady = false
    /// The last left or middle release in this window, for a page that opens a tab from its own click handler.
    var lastClick: WKWebViewTab.Click?
    /// What the launch archived in this window's Space, offered back once the chrome shows.
    var launchArchived: [Tab] = []
    /// Last href pushed to the chrome overlay. WebKit reports the element under the pointer on every
    /// mouse move, so without this the sidebar would take one bridge message per move for a readout
    /// that only changes when the pointer crosses a link boundary.
    var lastHoveredLinkHref = ""
    var lastPreconnectedHost: String?
    /// When the chrome page failed and was loaded again: bounds a failure-reload loop.
    var chromeReloadAttempts: [Date] = []
    static let chromeReloadMaxAttempts = 3
    static let chromeReloadAttemptWindow: TimeInterval = 60
    var didCompleteSessionRestore = false
    var pendingExternalURLs: [URL] = []
    var hasDispatchedChromeInitialState = false
    let trafficLightAnimator = TrafficLightAnimator()
    lazy var chromeInput = ChromeInputController(controller: self)
    /// Debounces sidebar-width persistence (SQLite + UserDefaults) off the live-resize drag loop.
    var pendingSidebarWidthPersistWork: DispatchWorkItem?
    var pendingWindowBackgroundPersistWork: DispatchWorkItem?
    var pendingWindowFrameSaveWork: DispatchWorkItem?
    /// Last chrome-state visibility sent over the bridge, used to skip no-op windowChromeStateChanged sends.
    var lastSentTrafficLightsVisible: Bool?

    // MARK: - What's New

    var pendingWhatsNewAutomatic: Bool?
    var whatsNewUIReady = false
    var whatsNewRequested = false
    var isShowingWhatsNew = false
    weak var whatsNewReturnResponder: NSResponder?

    // MARK: - Extensions

    /// Site-permission prompts awaiting an answer, each bound to the tab that asked. WebKit's
    /// checked completion handlers crash if deallocated uninvoked, so entries only leave through
    /// finishPermissionRequest (UI answer, tab close, or the timeout backstop).
    var pendingPermissionRequests: [PendingPermissionRequest] = []
    /// Deny backstop for permission requests the UI never answers.
    var permissionRequestTimeout: TimeInterval = 90
    // Handoff state; driven by publishActiveTab in +Lifecycle.swift.
    var browsingActivity: NSUserActivity?
    var handoffURL: URL?
    var isPerformingSpaceSwitch = false
    var popupCloseHandlersByWebViewId: [ObjectIdentifier: () -> Void] = [:]
    let startupNonCriticalUICoordinator = StartupNonCriticalUICoordinator()
    lazy var browserRuntimeCoordinator = BrowserRuntimeCoordinator(
        tabManager: tabManager,
        browserStateStore: context.browserState,
        syncActiveBrowserState: { [weak self] in self?.syncActiveBrowserState() },
        window: { [weak self] in self?.coreWindowNumber ?? 0 },
        applyChanges: { [weak self] changes in self?.applyTabChanges(changes) }
    )
    lazy var faviconCoordinator = FaviconCoordinator(
        store: { [weak self] in self?.context.faviconStore(for: $0) },
        privateSpaceId: { [weak self] in self?.context.profileManager?.privateSpaceId(of: $0) },
        applyFavicon: { [weak self] tabId, dataURL, color, iconURL in
            self?.updateTabFavicon(faviconDataURL: dataURL, dominantColor: color, iconURL: iconURL, forTabId: tabId)
        }
    )
    func enqueueVisibleTabUpdate(_ tab: Tab?) {
        guard let tab, let spaceId = tab.spaceId ?? context.browserState.owningSpaceId(forTab: tab.id) else { return }
        emitVisibleTabUpdate(tab, spaceId: spaceId)
    }

    /// Sent to every window whose chrome holds the tab's space: a pager keeps the rows of the Spaces it does not show,
    /// which must not change when one is shown.
    func emitVisibleTabUpdate(_ tab: Tab, spaceId: UUID) {
        let runtime = tab.runtimePatchData
        func send(to window: MainWindowController) {
            let shows = window.tabManager.currentSpaceId == spaceId
            guard shows || window.chromeSyncedSpaceIds.contains(spaceId) else { return }
            window.sendTabUpdate(runtime, spaceId: spaceId)
        }
        send(to: self)
        for window in context.windows.windows where window !== self { send(to: window) }
    }

    /// Ships only the fields that differ from what this window's chrome last received for the tab.
    private func sendTabUpdate(_ tabPayload: [String: Any], spaceId: UUID) {
        guard let id = tabPayload[TabBridgeField.id.rawValue] as? String else { return }
        var patch = tabPayload
        if let sent = sentTabPatches[id] {
            patch = [TabBridgeField.id.rawValue: id]
            for (key, value) in tabPayload where (sent[key] as? AnyHashable) != (value as? AnyHashable) {
                patch[key] = value
            }
            guard patch.count > 1 else { return }
            // The chrome falls back to the url for a blank title.
            if patch[TabBridgeField.title.rawValue] != nil {
                patch[TabBridgeField.url.rawValue] = tabPayload[TabBridgeField.url.rawValue]
            }
        }
        sentTabPatches[id, default: [:]].merge(tabPayload) { $1 }
        // Carries no selection: activation reaches the chrome through sidebarChanged and full state only.
        bridgeRouter.send(state: ["event": "browserStatePatch", "changedSpaceId": spaceId.uuidString, "operations": [
            ["kind": "tabUpdated", "spaceId": spaceId.uuidString, "tab": patch]
        ]])
    }

    /// Discards every engine but the visible tab, split panes, and tabs the lifecycle protects
    /// (audio, capture, restoration, Web Inspector). The tabs stay in the sidebar and reload on return.
    func sleepHiddenTabs() {
        context.browserState.trimInactiveEngines(
            excluding: nil,
            policy: .background,
            maxRetainedEnginesPerHiddenSpace: 0,
            maxHiddenSpacesWithRetainedEngines: 0,
            discardEngine: context.discardEngine
        )
        if tabManager.trimActiveSpaceEngines(maxLiveEngines: 1) {
            syncActiveBrowserState()
        }
    }

    func browserSnapshot(for spaceId: UUID, runtime: TabRuntimeSnapshot? = nil) -> BrowserStateStore.SpaceSnapshot {
        let runtime = runtime ?? tabManager.runtimeSnapshot()
        let tabIds = Set(runtime.tabs.filter { $0.spaceId == spaceId }.map(\.id))
        return BrowserStateStore.SpaceSnapshot(
            engines: runtime.engines.filter { tabIds.contains($0.key) },
            tabAdapters: runtime.tabAdapters.filter { tabIds.contains($0.key) },
            interactionStates: runtime.savedInteractionStates.filter { tabIds.contains($0.key) },
            restoringTabIds: runtime.restoringTabIds.filter { tabIds.contains($0.key) },
            lastAccessedAt: Date()
        )
    }

    /// Equality means the sync would write back exactly the engines the store already holds.
    private struct ActiveStateSyncSignature: Equatable {
        let spaceId: UUID
        let engineHost: ObjectIdentifier
        let engineVersion: UInt64
    }

    func syncActiveBrowserState() {
        guard let spaceId = tabManager.currentSpaceId else { return }
        let signature = ActiveStateSyncSignature(
            spaceId: spaceId, engineHost: ObjectIdentifier(tabManager.engineHost), engineVersion: tabManager.engineHost.mutationVersion
        )
        guard signature != lastSyncedActiveStateSignature else { return }
        // Only the engine maps are read here; materializing the space's tabs would be wasted.
        context.browserState.syncActiveSpaceRuntime(
            id: spaceId, runtime: tabManager.engineHost.snapshot(tabs: [], activeTabId: tabManager.activeTabId)
        )
        lastSyncedActiveStateSignature = signature
    }

    /// Spaces whose full state this window's chrome received. Re-seeded by `sendInitialState`.
    var chromeSyncedSpaceIds: Set<UUID> = []
    /// Tab payloads by id as this window's chrome last received them through `tabUpdated`. Every other
    /// event that seeds a tab's state clears its entry, so the next patch after it is complete.
    var sentTabPatches: [String: [String: Any]] = [:]
    /// Extension rows by id as this window's chrome last received them; `extensionsChanged` ships only the diff.
    var sentExtensionRows: [String: [String: Any]] = [:]
    /// The space shown when `sentExtensionRows` were built, nil when they may not have reached the chrome.
    var sentExtensionRowsSpaceId: UUID?
    /// Names this window's chrome to the profiles' lilo-core, which sends it each favicon once.
    var faviconWindow: Int { coreWindowNumber }
    /// The lilo-core told this window shows a space, and that space: its sidebar hears the changes there.
    private var coreShownSpace: (core: LiloCore, space: UUID)?

    /// Tells the profile's lilo-core which space this window shows, and the previous profile's that it shows none there.
    func showInCore(_ spaceId: UUID?) {
        let core = spaceId.flatMap(context.browserState.core)
        if let shown = coreShownSpace, shown.core !== core || spaceId == nil {
            _ = try? shown.core.handle(Data(#"{"action":"windows.show","payload":{"window":\#(coreWindowNumber),"space":null}}"#.utf8))
        }
        coreShownSpace = nil
        guard let core, let spaceId else { return }
        _ = try? core.tabs("windows.show", ["window": coreWindowNumber, "space": spaceId.uuidString])
        coreShownSpace = (core, spaceId)
        recordWindow()
    }

    /// Sends the full state of `spaceId`, or of the active space when it is nil or not loaded, favicons included: the
    /// chrome lost what it held of it.
    func resyncBrowserState(_ spaceId: UUID?) {
        guard let resolvedSpaceId = StateSyncBridgeHandler.resolvedSpaceId(
            requested: spaceId,
            isCached: { [weak self] id in self?.context.browserState.core(id) != nil },
            activeSpaceId: tabManager.currentSpaceId
        ) else { return }
        emitSpaceBrowserChange(spaceId: resolvedSpaceId)
    }

    /// Each window that lost its selected tab, this one included, shows the one lilo-core picked for it instead.
    func applyTabChanges(_ changes: TabChanges) {
        for window in context.windows.windows {
            guard let spaceId = window.tabManager.currentSpaceId else { continue }
            let pick = changes.active.first { $0.window == window.coreWindowNumber && $0.space == spaceId }
            // A pick the window already selects is an activation it shows itself.
            guard changes.spaces.contains(spaceId) || pick.map({ $0.tab != window.tabManager.activeTabId }) == true else { continue }
            window.moveOnIfSelectionLeft(preferring: pick?.tab)
        }
    }

    private static let actionPrefix = Data(#"{"action":""#.utf8)

    /// Hands a sidebar action to the lilo-core of the space this window shows, as the chrome posted it on the `core`
    /// channel, then does what needs AppKit from what it changed.
    func receiveSidebarAction(_ action: String, _ json: Data) {
        guard let spaceId = tabManager.currentSpaceId else { return }
        if action == "commitSidebarDrop" { syncActiveBrowserState() }
        let reply: (changes: TabChanges, result: UUID?)
        do { reply = try context.browserState.forward(json, window: coreWindowNumber, spaceId: spaceId) } catch {
            return Self.logger.error("\(action, privacy: .public) failed: \(error.localizedDescription, privacy: .public)")
        }
        if action == "switchTab", let id = reply.result { tabManager.activeTabId = id }
        applyTabChanges(reply.changes)
        switch action {
        case "switchTab":
            guard let id = reply.result else { return }
            activationAnnouncedByCommand = id
            tabManager.activateTabRuntime(id: id)
        case "setTabFolderCollapsed":
            if let id = reply.result, tabManager.discardEngines(inFolder: id, spaceId: spaceId) { persistInteractionStates(forSpace: spaceId) }
        case "commitSidebarDrop":
            if reply.changes.spaces.contains(spaceId) { tabManager.emitTabMovedEventsIfNeeded() }
            if tabManager.activeSplit != splitPanes.split { layoutSplitContent() }
            // A tab the user moves out of an agent's folder goes back to normal.
            context.agentControl.refreshControlledTabs()
        default:
            break
        }
    }

    /// Has lilo-core send the space's whole sidebar as it keeps it, with the icons this window's chrome lacks.
    func emitSpaceBrowserChange(spaceId: UUID, transitionId: String? = nil, profileId: UUID? = nil) {
        guard let core = context.browserState.core(spaceId) else { return }
        var payload: [String: Any] = ["space": spaceId.uuidString, "window": coreWindowNumber]
        payload["transitionId"] = transitionId
        payload["profileId"] = profileId?.uuidString
        guard (try? core.handle("tabs.state", payload)) != nil else { return }
        chromeSyncedSpaceIds.insert(spaceId)
        // The space shown brings its extension rows while the chrome holds another space's: both land in one frame.
        if spaceId == tabManager.currentSpaceId, sentExtensionRowsSpaceId != spaceId {
            bridgeRouter.send(event: "extensionsChanged", data: extensionsChangedData(activeTabId: tabManager.activeTabId))
        }
    }

    /// The chrome, shown again, skipped sidebar events while hidden: each space it holds goes to it whole.
    func resyncSkippedBrowserState() {
        sentExtensionRows = [:]
        sentExtensionRowsSpaceId = nil
        for spaceId in chromeSyncedSpaceIds { emitSpaceBrowserChange(spaceId: spaceId) }
    }

    @discardableResult
    func applyBrowserCommand(_ command: BrowserCommand) throws -> BrowserChangeSet {
        // A terminal closed takes its saved screen along, shown or not, unless the recently closed keeps it.
        var closingTerminal: UUID?
        if case let .closeTab(_, tabId, records) = command, tabManager.tab(for: tabId)?.kind == .terminal {
            closingTerminal = tabId
            if records { _ = tabManager.terminalHost.keepScreen(of: tabId) }
        }
        // Unpinning a closed pinned tab, or unbookmarking a closed bookmark, takes it out of the sidebar: lilo-core keeps
        // it in the recently closed, which Undo and Reopen Closed Tab bring back.
        var removedTab: Tab?
        var wasPinned: Bool?
        if case let .setPinned(_, tabId, _) = command { wasPinned = tabManager.tab(for: tabId)?.isPinned }
        if case let .setPinned(_, tabId, false) = command, let tab = tabManager.tab(for: tabId), tab.isClosed, tab.isPinned { removedTab = tab }
        if case let .setBookmarked(_, tabId, false) = command, let tab = tabManager.tab(for: tabId), tab.isClosed, tab.isBookmarked { removedTab = tab }
        // A folder deleted with its tabs takes their pages along, or one a window shows stays on screen. They go before the
        // command, during which the window showing one moves on: a page still live there would be docked or put in PiP.
        if case let .deleteFolderWithTabs(spaceId, folderId) = command {
            let ids = Set(context.browserState.tabIds(inFolder: folderId, spaceId: spaceId))
            if let host = context.windows.windows(showing: spaceId).first {
                ids.forEach(host.tabManager.discardPreparedTabRuntime)
            } else {
                context.browserState.discardParkedEngines(ids, spaceId: spaceId) { context.discardEngine($0) }
            }
        }
        let changes = try browserRuntimeCoordinator.apply(command)
        if let removedTab { announceUndoableClose(of: removedTab) }
        if let closingTerminal, tabManager.tab(for: closingTerminal) == nil { tabManager.terminalHost.forget(closingTerminal) }
        changes.changes.forget.forEach(tabManager.terminalHost.dropScreen)
        if changes.changes.closed { context.recentlyClosedChanged(inSpace: command.spaceId) }
        if !changes.changes.archive.isEmpty { context.archiveChanged(changes.changes.archive) }
        if case let .activateTab(_, tabId) = command { activationAnnouncedByCommand = tabId }
        if case let .setPinned(_, tabId, isPinned) = command, wasPinned != isPinned, let adapter = tabManager.tabAdapter(for: tabId),
           let registry = tabManager.extensionRegistry, registry.hasLoadedExtensions {
            registry.controller.didChangeTabProperties(.pinned, for: adapter)
        }
        // Closing a tab, a folder or a whole space ends the shells it held.
        tabManager.terminalHost.prune { id in tabManager.tab(for: id).map { !$0.isClosed } ?? false }
        tabManager.changesHost.prune { id in tabManager.tab(for: id).map { !$0.isClosed } ?? false }
        context.releaseClosedStitchPages()
        if !context.conversations.conversations.isEmpty { pruneConversations() }
        discardCollapsedFolderEngines(after: command)
        // Activation lays the split out through showContentView; other commands can form or break one.
        if case .activateTab = command {} else if tabManager.activeSplit != splitPanes.split { layoutSplitContent() }
        // A tab the user moves out of an agent's folder goes back to normal, its fixed viewport included.
        if case .activateTab = command {} else { context.agentControl.refreshControlledTabs() }
        return changes
    }

    func isVisibleTab(_ id: UUID) -> Bool {
        guard let spaceId = tabManager.currentSpaceId else { return false }
        return context.browserState.space(spaceId, contains: id)
    }

    // MARK: - Init

    init(context: BrowserContext = BrowserContext(), launch: Launch = .restoreSession) {
        self.context = context
        self.launch = launch
        tabManager = TabManager(
            engineFactory: context.engineFactory, terminalHost: context.terminalHost, changesHost: context.changesHost, stitchTabs: context.stitchTabs
        )
        StartupMetrics.mark("mainWindowInitStart")
        var frame: NSRect?
        if case let .space(_, savedFrame, _) = launch { frame = savedFrame }
        let window = Self.makeWindow(frame: frame)
        // Own mark: NSWindow creation is ~30ms of the launch on its own.
        StartupMetrics.mark("mainWindowCreated")
        super.init(window: window)
        window.delegate = self
        placeTrafficLights()
        bridgeRouter.chrome = chromeView
        bridgeRouter.resyncState = { [weak self] in self?.resyncSkippedBrowserState() }
        chromeView.onMessage = { [weak bridgeRouter] in bridgeRouter?.receive(json: $0) }
        chromeView.onCoreMessage = { [weak self] json in
            // The chrome writes the action first.
            guard let self,
                  let action = String(bytes: json.dropFirst(Self.actionPrefix.count).prefix { $0 != UInt8(ascii: "\"") }, encoding: .utf8)
            else { return }
            if Self.spaceActions.contains(action) {
                receiveSpaceAction(action, json)
            } else if BridgeRouter.historyActions.contains(action) {
                bridgeRouter.read(json, in: profileContext?.history, window: coreWindowNumber)
            } else {
                receiveSidebarAction(action, json)
            }
        }
        chromeView.openURL = { [weak self] url, inBackground in self?.createTabStateFirst(url: url, activate: !inBackground) }
        chromeView.onFailure = { [weak self] in self?.chromePageFailed() }
        chromeView.routesDragToChrome = { [weak self] in self?.splitPanes.isLinkDrag($0) ?? false }
        chromeView.chromeDragChanged = { [weak self] sender in
            // The chrome's drop events read no file path, so the links come from the pasteboard, and go as the drag
            // leaves. Text goes as is: the chrome tells an address from other text as its address bar does.
            let pasteboard = sender?.draggingPasteboard
            // Finder hands file reference URLs (file:///.file/id=...): the tab shows and loads the file's path instead.
            let urls = (pasteboard?.readObjects(forClasses: [NSURL.self]) as? [NSURL] ?? []).map { $0.filePathURL ?? $0 as URL }
            let text = urls.isEmpty ? pasteboard?.string(forType: .string).flatMap { $0.count <= 2048 ? $0 : nil } : nil
            self?.bridgeRouter.send(event: "linkDrag", data: ["urls": urls.map(\.absoluteString), "text": text ?? ""])
        }
        tabManager.browserStateStore = context.browserState
        tabManager.delegate = self
        tabManager.onSpaceChange = { [weak self] in self.map { $0.showInCore($0.tabManager.currentSpaceId) } }
        tabManager.engineDelegate = self
        tabManager.bindStitchView = { [weak self] view in self?.bindStitchView(view) }
        tabManager.releaseStitchPages = { [weak context] ids in context?.releaseStitchPages(ids) }
        tabManager.pageContainer = contentContainerView
        setupTerminalHost()
        guard !ProcessInfo.isRunningUnderXCTest else { return }
        runStartupSequence()
    }

    private static let windowFrameKey = "liloWindowFrame"

    /// AppKit's frame autosave never persists this window (the key is absent after moves, resizes
    /// and zooms), so the frame is written by hand from the delegate callbacks and on quit.
    private static func savedWindowFrame() -> NSRect? {
        guard let s = unsafe UserDefaults.lilo.string(forKey: windowFrameKey) else { return nil }
        let r = NSRectFromString(s)
        guard !r.isEmpty,
              NSScreen.screens.contains(where: { $0.visibleFrame.intersects(r) }) else { return nil }
        return r
    }

    /// The first window opens before the app store does, so its frame is also kept in UserDefaults.
    func saveWindowFrame() {
        recordWindow()
        guard context.windows.windows.first === self, let frame = window?.frame else { return }
        unsafe UserDefaults.lilo.set(NSStringFromRect(frame), forKey: Self.windowFrameKey)
    }

    /// Records the window as it reopens next launch, under its number: its frame and the space it shows.
    func recordWindow() {
        guard let frame = window?.frame else { return }
        context.appStore?.put(StoredWindow(number: coreWindowNumber, frame: frame, spaceId: tabManager.currentSpaceId))
    }

    private static func makeWindow(frame: NSRect?) -> NSWindow {
        let window = LiloWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1280, height: 800),
            styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
            backing: .buffered,
            defer: false
        )
        window.title = "Lilo"
        window.titlebarAppearsTransparent = true
        window.titleVisibility = .hidden
        // An empty unified toolbar makes AppKit center the traffic lights in the 52pt chrome header.
        window.toolbar = NSToolbar(identifier: "LiloChrome")
        window.toolbarStyle = .unified
        let contentView = LiloContentView(frame: window.contentView?.bounds ?? .zero)
        contentView.autoresizingMask = [.width, .height]
        window.contentView = contentView
        window.backgroundColor = Self.defaultSidebarBackgroundColor()
        window.minSize = NSSize(width: 600, height: 400)
        if let saved = frame ?? savedWindowFrame() {
            window.setFrame(saved, display: false)
        } else {
            window.center()
        }
        window.identifier = NSUserInterfaceItemIdentifier("LiloMainWindow")
        if Headless.isOn {
            window.alphaValue = 0
            window.ignoresMouseEvents = true
            window.collectionBehavior = [.transient, .ignoresCycle, .stationary]
        }
        window.restorationClass = MainWindowController.self
        return window
    }

    private func runStartupSequence() {
        // Synchronous: start chrome navigation before setupViews to give WebKit maximum warm-up time
        performStartupStep("restoreWindowChromeState", restoreWindowChromeState)
        syncTrafficLights(animated: false)
        performStartupStep("setupBridgeEarly", setupBridgeEarly)
        performStartupStep("loadChromeUI", loadChromeUI)
        performStartupStep("setupViews", setupViews)
        performStartupStep("setupKeyboardShortcuts", chromeInput.startMonitoring)

        // Heavy init runs while WebKit processes the first navigation; the yields keep its process-spawn
        // and navigation callbacks from starving behind the whole tail.
        Task { @MainActor in
            await performStartupStep("setupDatabase") {
                await setupDatabase()
            }
            reconcileBootstrapCacheWithDB()
            await Task.yield()
            performStartupStep("setupExtensions", setupExtensions)
            performStartupStep("setupDownloads", setupDownloads)
            performStartupStep("setupBridgeLate", setupBridgeLate)
            await Task.yield()
            // Consume the overlapped background tab-tree decode before restore reads it.
            preloadedSpaceRestoreState = await preloadedSpaceRestoreTask?.value
            if case let .space(spaceId, _, opening) = launch {
                openOnSpace(spaceId, opening: opening)
                return
            }
            StartupMetrics.mark("restoreSession")
            await restoreSession()
            await Task.yield()
            // Other profiles are swept when one of their spaces is deleted: opening each database here costs every launch.
            if let profileId = profileContext?.profileId { context.deleteOrphanedSpaceStates(inProfile: profileId) }
        }
    }

    private func performStartupStep(_ metric: String, _ step: () -> Void) {
        step()
        StartupMetrics.mark(metric)
    }

    private func performStartupStep(_ metric: String, _ step: () async -> Void) async {
        await step()
        StartupMetrics.mark(metric)
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }
}

// MARK: - TabManager.Delegate

extension MainWindowController: TabManager.Delegate {
    func tabManager(_ manager: TabManager, didActivateTab id: UUID) {
        noteRecentTab(id)
        if id != lastTabOpenedFromLink?.openerId { lastTabOpenedFromLink = nil }
        defer {
            refreshPagePeeks()
            sidePanel.activeTabDidChange()
            // Focusing a split pane shows no new view: the bar follows the active tab here.
            syncPageBar()
            sendResponsiveMode()
            if let changesPeek, changesPeek.tabId != id { dismissChangesPeek() }
        }
        let announcedByCommand = activationAnnouncedByCommand == id
        activationAnnouncedByCommand = nil
        manager.stitchTabs.unembed(from: chromeView, except: id)
        if let tab = manager.activeTab, let folder = manager.protectingFolder(of: tab), folder.isLocked {
            contentContainerView.subviews.forEach { $0.removeFromSuperview() }
            reportShownPageToScreenTime()
            updateDisplayedTabs([])
            showContentPlaceholder(for: tab.id, lockedFolderId: folder.id)
            bridgeRouter.send(latest: "trackersBlockedChanged", data: ["count": 0])
            publishActiveTab()
            return
        }
        // A blank tab never outlives its focus, unless it is another pane of the visible split.
        // A loading tab with no URL yet is a popup about to commit its first page, not a blank tab.
        defer {
            if didCompleteSessionRestore, !isPerformingSpaceSwitch {
                // Another window's selection, shown or offered back there, is not this window's to sweep.
                let keep = Set(manager.activeSplit?.layout.paneIds ?? [])
                    .union(context.browserState.displayedTabIds)
                    .union(context.windows.windows.compactMap { $0 === self ? nil : $0.tabManager.activeTabId })
                for tab in manager.openTabs where tab.id != id && !keep.contains(tab.id) && tab.kind == .web
                    && tab.url == nil && !tab.isLoading && !tab.isPinned && !tab.isBookmarked {
                    closeTabStateFirst(id: tab.id, undoable: false)
                }
            }
        }
        reportShownPageToScreenTime()
        let stitchView = manager.stitchTabs.view(for: id)
        if let tab = manager.activeTab, tab.kind != .web || stitchView != nil {
            switch tab.kind {
            case .terminal: showTerminalView(for: tab)
            case .agent: showAgentChatView(for: tab)
            case .web: if let stitchView { showStitchTabView(stitchView, for: tab) }
            default: showChangesTabView(for: tab)
            }
            // Nothing a page left on screen may outlive it: tracker count, Handoff.
            bridgeRouter.send(latest: "trackersBlockedChanged", data: ["count": 0])
            publishActiveTab()
            syncActiveBrowserState()
            guard didCompleteSessionRestore, !isPerformingSpaceSwitch else { return }
            if !announcedByCommand, let spaceId = tab.spaceId ?? manager.currentSpaceId { activateInCore(tab.id, spaceId: spaceId) }
            return
        }
        guard let engine = manager.engineTab(for: id),
              var tab = manager.activeTab else { return }
        if engine.visitAwaitsShowing { recordVisit(of: engine, state: tab, renamableUntil: engine.isLoading ? nil : .now + .seconds(5)) }
        // Background loads skip their fractional progress ticks (see didUpdateProgress).
        if tab.estimatedProgress != engine.estimatedProgress,
           let synced = updateRuntimeTab(id: id, mutate: { $0.estimatedProgress = engine.estimatedProgress }) {
            tab = synced
        }

        configureEngineIfNeeded(engine)
        showContentView(for: engine)
        // A blank tab has no page to type into and always opens with the command bar, so keyboard focus
        // belongs to the chrome. Handing it to the content view instead also blurs the command bar input.
        if tab.url == nil { focusChrome() } else { focusContent(engine.view) }
        // WKDownload resume needs a live web view to host it; keep it on the active tab.
        context.downloadManager.webView = engine.wkWebView
        bridgeRouter.send(latest: "trackersBlockedChanged", data: ["count": engine.trackersBlocked])

        syncActiveBrowserState()
        publishActiveTab()
        guard didCompleteSessionRestore, !isPerformingSpaceSwitch else { return }
        // Reclaim engines pushed past the active-space budget by this activation: active space only
        // (no hidden space changed), and debounced, so a burst of clicks collapses to one trim.
        context.hiddenSpaceLifecycle.scheduleActiveSpaceTrim()
        // The command path already told lilo-core; this covers the command-less activations (space transfer, restore).
        if !announcedByCommand, let spaceId = tab.spaceId ?? manager.currentSpaceId {
            activateInCore(tab.id, spaceId: spaceId)
        } else if tab.isLoading {
            // A background load's progress never reached the chrome, and the command's diff does not carry it.
            enqueueVisibleTabUpdate(tab)
        }
    }

    /// lilo-core keeps each window's selection and sends the sidebar its patch.
    private func activateInCore(_ tabId: UUID, spaceId: UUID) {
        _ = try? context.browserState.core(spaceId)?.tabs(
            "tabs.activate", ["window": coreWindowNumber, "space": spaceId.uuidString, "tab": tabId.uuidString]
        )
    }

    func tabManager(_ manager: TabManager, didUpdateTab tab: Tab) {
        // Mute/mic-mute only touch the runtime overlay; a tabUpdated patch is enough for the UI.
        // syncActiveBrowserState + scheduleSave stay: they bake the overlay into durable state,
        // which is what persists mute across restarts.
        syncActiveBrowserState()
        publishActiveTab()
        enqueueVisibleTabUpdate(tab)
        if context.mediaTabIds.contains(tab.id) || context.callTabIds.contains(tab.id) { context.mediaActivityChanged() }
    }
}

// MARK: - NSWindowDelegate

extension MainWindowController: NSWindowDelegate {
    /// A running command keeps Lilo alive: the window hides instead of closing, and the Dock icon
    /// brings it back. With Settings > Agents > "Stay open for agents" on, it hides to the menu bar for the
    /// agents instead. With neither, closing it quits.
    func windowShouldClose(_ sender: NSWindow) -> Bool {
        let host = tabManager.terminalHost
        guard context.windows.windows.count == 1 else { return true }
        // Shells and Little windows outlive any window but the last one, which hides instead of quitting the app.
        if !littleWindows.isEmpty || host.liveTabIds.contains(where: host.isBusy) {
            sender.orderOut(nil)
            return false
        }
        let settings = context.settingsStore
        guard settings?.get("agentControlEnabled") == "true", settings?.get(AgentBackgroundHost.settingKey) == "true" else { return true }
        context.agentControl.backgroundHost.enter(hiding: sender, context: context)
        return false
    }

    func windowDidBecomeKey(_ notification: Notification) {
        context.windows.noteActive(self)
        presentPendingWhatsNew()
        acknowledgeVisibleWhatsNew()
        // A tab another window took and has let go of since comes back without a click.
        if let placeholderTabId, context.windows.displayingWindow(ofTab: placeholderTabId) == nil {
            reclaimDisplayedTab(placeholderTabId)
        }
        if let profileContext, let spaceId = tabManager.currentSpaceId { bindExtensionRegistry(profileContext.extensions, spaceId: spaceId) }
        profileContext?.extensions.notifyWindowFocused(true)
        bridgeRouter.send(event: "windowFocusChanged", data: ["focused": true])
        // Handoff offers the page of the window the user is in.
        browsingActivity?.becomeCurrent()
    }

    func windowDidResignKey(_ notification: Notification) {
        if tabSwitcherModifiers != nil { closeTabSwitcher(commit: false) }
        // An extension action popover taking key focus is not a real window blur: the popup's own
        // tabs.query/lastFocusedWindow calls must keep resolving to this window. Focus is
        // re-synced when the popover closes (ExtensionControllerDelegate.popoverDidClose).
        if profileContext?.extensions.delegate.hasOpenActionPopover == true { return }
        profileContext?.extensions.notifyWindowFocused(false)
        // The chrome UI cannot read this from its own DOM `blur`: that also fires when the content
        // WebView takes the first responder on a plain tab activation, with the window still key
        // (see lib/hoverClear.ts). Only the native window-key transition means "focus really left".
        bridgeRouter.send(event: "windowFocusChanged", data: ["focused": false])
    }

    func windowDidResize(_ notification: Notification) {
        if fittedSidebarWidth != sidebarWidth { applySidebarLayout(animated: false) }
        if window?.inLiveResize == false { scheduleWindowFrameSave() }
    }

    func windowDidEndLiveResize(_ notification: Notification) {
        saveWindowFrame()
        reportBoundsChanged()
    }

    func windowDidMove(_ notification: Notification) {
        scheduleWindowFrameSave()
    }

    /// Debounced: a drag or a zoom animation reports many intermediate frames.
    private func scheduleWindowFrameSave() {
        pendingWindowFrameSaveWork?.cancel()
        let work = DispatchWorkItem { [weak self] in
            self?.saveWindowFrame()
            self?.reportBoundsChanged()
        }
        pendingWindowFrameSaveWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.5, execute: work)
    }

    /// `windows.onBoundsChanged` for the space shown, once the frame settles as Chrome commits it. WebKit owns
    /// window ids, so it carries the window's place in `windows.getAll()`.
    private func reportBoundsChanged() {
        guard let spaceWindow = tabManager.windowAdapter, let registry = profileContext?.extensions else { return }
        let ids = registry.listeningExtensionIds("windows", "onBoundsChanged")
        guard !ids.isEmpty else { return }
        registry.emitPositioned("windows", "onBoundsChanged", to: ids) { extensionId in
            registry.windowPosition(of: spaceWindow, extensionId: extensionId).map { ["windowPosition": $0] }
        }
    }

    func windowWillClose(_ notification: Notification) {
        // AppKit closes the windows after applicationWillTerminate: saving now would hit closed databases.
        guard !context.isTerminating else { return }
        // Every profile forgets the window's active tabs; the recently closed keeps it, unless closing it quits. Written
        // directly: on a window close's path, serializing a dictionary costs more than the action.
        let close = Data(#"{"action":"windows.close","payload":{"window":\#(coreWindowNumber),"recent":\#(context.windows.windows.count > 1)}}"#.utf8)
        for core in context.browserState.cores() { _ = try? core.handle(close) }
        showInCore(nil)
        chromeView.coreWindow = 0
        context.forgetFavicons(window: faviconWindow)
        documentPiP.close()
        endTabGlance()
        saveWindowFrame()
        browsingActivity?.invalidate()
        browsingActivity = nil
        // WebKit must get an answer for every permission request; an open prompt dies with the window.
        for tabId in Set(pendingPermissionRequests.map(\.tabId)) { denyPermissionRequests(forTab: tabId) }
        profileContext?.extensions.denyPermissionRequests(shownIn: self)
        pagePopups.values.forEach { $0.close(animated: false) }
        tabManager.preloadTopHit(nil)
        // Their pages are served by a browser window's delegate methods: another one takes them over.
        if let heir = context.windows.windows.first(where: { $0 !== self }) {
            for (id, little) in littleWindows {
                little.owner = heir
                heir.littleWindows[id] = little
                heir.bindLittleWindow(little)
            }
            littleWindows = [:]
        } else {
            littleWindows.values.forEach { $0.window.close() }
        }
        sidePanel.closeAll()
        context.conversations.windowClosed(self)
        setWallpaperColorWatch(false)
        // Closing the last window quits the app, after this window has left the registry.
        if context.windows.windows.count == 1 { saveSessionBeforeQuit() }
        if let spaceId = tabManager.currentSpaceId {
            syncActiveBrowserState()
            leaveSpace(spaceId, previousActiveTabId: tabManager.activeOpenTabId, nextSpaceId: nil)
        }
        context.windows.remove(self)
        context.profileContexts.pinnedProfileIds = Set(context.windows.windows.compactMap { $0.profileContext?.profileId })
        // A window the quit closes reopens next launch.
        if !context.isQuitting { _ = try? context.appStore?.handle("windows.remove", ["window": coreWindowNumber]) }
        teardownTabShare()
        screenshotCaptureId.map(ChromeUIResources.discardScreenshot)
        copiedCaptures.keys.forEach(ChromeUIResources.discardScreenshot)
        floatingTabPanel.dismiss()
        if let window {
            for profile in context.profileContexts.allContexts { profile.extensions.notifyWindowClosed(for: window) }
        }
        chromeInput.stop()
        // Whatever still holds this controller, the chrome page ends with the window.
        chromeView.close()
    }

    /// The empty toolbar only sizes the windowed title bar: shown for good in full screen, it would cover the
    /// sidebar's header. It comes down with the menu bar instead.
    func window(_ window: NSWindow, willUseFullScreenPresentationOptions proposedOptions: NSApplication.PresentationOptions) -> NSApplication.PresentationOptions {
        proposedOptions.union(.autoHideToolbar)
    }

    func windowDidEnterFullScreen(_ notification: Notification) {
        syncTrafficLights(animated: false)
        bridgeRouter.send(event: "windowFullscreenChanged", data: ["isFullscreen": true])
    }

    func windowDidExitFullScreen(_ notification: Notification) {
        syncTrafficLights(animated: false)
        bridgeRouter.send(event: "windowFullscreenChanged", data: ["isFullscreen": false])
    }

    func windowDidChangeOcclusionState(_ notification: Notification) {
        guard let window else { return }
        let isVisible = window.occlusionState.contains(.visible)
        // A window loaded before its setup (an extension's windows.create) can hear this before it has a router.
        bridgeRouter.isHidden = !isVisible
        context.windowVisibilityChanged()
        if isVisible { context.agentControl.backgroundHost.leave() }
    }

    /// `isWindowVisible` boots true, and a window ordered in fully obscured never emits an occlusion change, so adopt the real state here.
    /// A lagging read is harmless: the sync has no side effects and the next occlusion notification corrects it.
    override func showWindow(_ sender: Any?) {
        super.showWindow(sender)
        context.hiddenSpaceLifecycle.syncWindowVisibility(context.anyWindowVisible)
    }
}

extension MainWindowController: NSWindowRestoration {
    @MainActor
    static func restoreWindow(
        withIdentifier identifier: NSUserInterfaceItemIdentifier,
        state: NSCoder,
        completionHandler: @escaping (NSWindow?, Error?) -> Void
    ) {
        let delegate = NSApp.delegate as? AppDelegate
        if let existing = delegate?.mainWindowController { completionHandler(existing.window, nil) } else {
            let context = delegate?.browserContext ?? BrowserContext()
            let controller = MainWindowController(context: context)
            context.windows.add(controller)
            completionHandler(controller.window, nil)
        }
    }
}
