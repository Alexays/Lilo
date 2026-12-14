import AppKit
import OSLog
import ScreenCaptureKit

/// App-wide browser services. Windows present them; none of them belongs to a window.
@MainActor
final class BrowserContext {
    static let logger = Logger(liloCategory: "Database")

    struct StartupSnapshot: @unchecked Sendable {
        let profiles: [Profile]
        let spaces: [Space]
        let lastActiveProfileId: UUID?
        var storedSpaceIdsByProfile: [UUID: [String: UUID]]
        var windowBackgroundColor: String?
        /// Read before any window is recorded, so the windows to reopen are never overwritten first.
        var windows: [StoredWindow] = []
    }

    enum StartupBackgroundWork {
        static func runBlocking<T: Sendable>(_ work: @escaping @Sendable () throws -> T) async throws -> T {
            try await withCheckedThrowingContinuation { continuation in
                DispatchQueue.global(qos: .userInitiated).async {
                    do {
                        continuation.resume(returning: try work())
                    } catch {
                        continuation.resume(throwing: error)
                    }
                }
            }
        }
    }

    private struct DatabaseBootstrap: Sendable {
        let dbManager: DatabaseManager
        let appStore: AppStore
        let startupSnapshot: StartupSnapshot
    }

    let browserState: BrowserStateStore
    let engineFactory = WKEngineFactory()
    let downloadManager = DownloadManager()
    /// Above every main window's number, its restore slot plus one.
    private var lastFaviconWindow = 1 << 32
    let terminalHost = TerminalHost()
    let changesHost = ChangesHost()
    let stitchTabs = StitchTabHost()
    /// The system picker every screen or window share asks, one at a time.
    let screenPicker = ScreenContentPicker()
    /// Set by the first window: the terminal host is shared, so one observer serves every window.
    var terminalAppearanceObservation: NSKeyValueObservation?
    var terminalActivityPending = false
    /// Tabs playing media, or paused from the sidebar's media card, for that card.
    /// A tab paused from it (`Tab.pausedFromCardAt`) stays there, ready to play again, until it plays or closes.
    var mediaTabIds: Set<UUID> = []
    /// Tabs capturing the microphone or camera, for the sidebar's call card.
    var callTabIds: Set<UUID> = []
    var mediaActivityPending = false
    /// The media and call tabs last sent to each window, so unchanged lists cost no bridge message.
    var sentMediaActivity: [ObjectIdentifier: NSDictionary] = [:]
    let powerKeeper = PowerKeeper()
    /// Absent under tests, which would fill the menu bar.
    private var keepAwakeStatusItem: KeepAwakeStatusItem?
    var archiveSweepTimer: DispatchSourceTimer?
    /// Pairs each suspend of `archiveSweepTimer` with one resume: an unbalanced call traps.
    var archiveSweepSuspended = false
    var archiveSweepLastPass: Date?
    let profileContexts: ProfileContextCache
    let windows: WindowRegistry
    private(set) lazy var whatsNew = WhatsNewState()
    /// Created on first use: no folder can be unlocked before then, so nothing needs relocking.
    private(set) lazy var folderAutoLock = FolderAutoLock(context: self)
    private var deviceSetup: DeviceSetupController?
    /// One per app: the system device and display observers must not repeat per window. Created by the
    /// first window, after bootstrap; its state reaches every window's settings page.
    func deviceSetupController(settingsStore: SettingsStore) -> DeviceSetupController {
        if let deviceSetup { return deviceSetup }
        let controller = DeviceSetupController(settingsStore: settingsStore)
        controller.onStateChange = { [weak self, unowned controller] in
            guard let self else { return }
            let state = controller.bridgeState
            for window in windows.windows { window.bridgeRouter.send(event: "deviceSetupLoaded", data: state) }
        }
        deviceSetup = controller
        return controller
    }
    private(set) var meetings: MeetingController?
    /// One per app, like the device setup: one calendar read and one timer, its card shown in every window.
    func meetingController(settingsStore: SettingsStore) -> MeetingController {
        if let meetings { return meetings }
        let controller = MeetingController(settingsStore: settingsStore)
        controller.onChange = { [weak self] in self?.windows.windows.forEach { $0.sendMeeting() } }
        controller.onDisabled = { [weak self] in
            let data: [String: Any] = ["settings": settingsStore.allSettings()]
            self?.windows.windows.forEach { $0.bridgeRouter.send(event: "settingsLoaded", data: data) }
        }
        meetings = controller
        return controller
    }
    lazy var agentControl = AgentControl(context: self)
    lazy var conversations: ConversationHost = {
        let host = ConversationHost(directory: URL(fileURLWithPath: BuildIdentity.appSupportDirectory).appending(path: "Agents"))
        host.context = self
        return host
    }()
    let appSupportDirectory: String
    private let makeProfileId: @MainActor () -> UUID

    // Set by bootstrap(), which finishes after the first window shows: nil until then.
    private(set) var dbManager: DatabaseManager?
    private(set) var settingsStore: SettingsStore?
    /// How long Lilo was quit before this launch; nil on a first launch or after a crash, whose relaunch picks up where it was.
    var launchAbsence: TimeInterval?
    /// Site permission answers given in each private space, by "type origin", forgotten with the space.
    var privateSitePermissions: [UUID: [String: Bool]] = [:]
    private(set) var profileManager: ProfileManager?
    private(set) var spaceManager: SpaceManager?
    /// The windows that reopen and every profile's spaces; set by bootstrap().
    private(set) var appStore: AppStore?
    private(set) var startupSnapshot: StartupSnapshot?
    /// Keeps the content blocker's rules current from remote filter lists (EasyList). See FilterListService.
    private(set) var filterListService: FilterListService?
    /// One degraded-database alert per subject (profile id, "settings", "session" or "conversations") per launch.
    private var notifiedDegradedDatabaseSubjects: Set<String> = []
    private var bootstrapTask: Task<Void, Error>?
    /// False from a store write that failed until every write is done: each window's chrome shows it.
    private(set) var storesSaved = true
    /// Tabs whose runtime state a discard reset this turn, shipped to the interface at its end.
    private var discardResetTabIds: Set<UUID> = []

    init(
        browserState: BrowserStateStore = BrowserStateStore(),
        appSupportDirectory: String = BuildIdentity.appSupportDirectory,
        makeProfileId: @escaping @MainActor () -> UUID = UUID.init
    ) {
        self.browserState = browserState
        self.appSupportDirectory = appSupportDirectory
        self.makeProfileId = makeProfileId
        windows = WindowRegistry(browserState: browserState)
        let engineFactory = engineFactory
        weak var weakSelf: BrowserContext?
        profileContexts = ProfileContextCache { profileId in
            guard let dbManager = weakSelf?.dbManager else { throw BrowserContextError.notBootstrapped }
            let context: ProfileContext
            do {
                context = try ProfileContext(
                    profileId: profileId, dbManager: dbManager, gapRouter: engineFactory.gapRouter,
                    tabShare: (engineFactory.tabShareBridge, engineFactory.tabShareFrameSchemeHandler),
                    pageBridges: (engineFactory.geolocationBridge, engineFactory.notificationBridge),
                    spaces: weakSelf?.spaceManager?.spaces ?? []
                )
            } catch {
                BrowserContext.logger.error("profile stores unavailable for \(profileId.uuidString, privacy: .public): \(error.localizedDescription, privacy: .public)")
                // Deferred: the alert's modal loop runs queued work that may ask for this profile again.
                Task { [weak browserContext = weakSelf] in browserContext?.notifyProfileDatabaseFailure(profileId: profileId, error: error) }
                throw error
            }
            context.extensions.settingsStore = weakSelf?.settingsStore
            engineFactory.prepareExtensionRegistry(context.extensions)
            let blockerExtension = weakSelf?.blockerExtensionURL
            Task { await context.extensions.loadBlockerExtension(at: blockerExtension) }
            return context
        }
        weakSelf = self
        profileContexts.isInUse = { [browserState] profileId in
            weakSelf?.spaceManager?.spaces.contains { $0.profileId == profileId && browserState.hasLiveEngine(inSpace: $0.id) } == true
        }
        browserState.core = { spaceId in
            guard let profileId = weakSelf?.spaceManager?.space(with: spaceId)?.profileId else { return nil }
            return try? weakSelf?.profileContexts.context(for: profileId).history
        }
        browserState.cores = { weakSelf?.profileContexts.allContexts.map(\.history) ?? [] }
        browserState.tabCore = { weakSelf?.profileContexts.core(forTab: $0) }
        browserState.allTabIds = { weakSelf.map { Set($0.profileContexts.tabProfiles.keys) } ?? [] }
        engineFactory.profileContexts = profileContexts
        engineFactory.downloadManager = downloadManager
        installDownloadGapEventObservers()
        installTabGroupEventObserver()
        installTabShareRouting()
        installDiscardEmitter()
    }

    /// Ships the tabs a discard reset once the turn ends: a discard runs inside the store's own mutations, which must not be read
    /// mid-way. The state shipped is the one at that time.
    private func installDiscardEmitter() {
        browserState.runtimeOverlay.onDiscard = { [weak self] id in
            guard let self else { return }
            if discardResetTabIds.isEmpty {
                DispatchQueue.main.async { [weak self] in MainActor.assumeIsolated { self?.emitDiscardResetTabs() } }
            }
            discardResetTabIds.insert(id)
        }
    }

    private func emitDiscardResetTabs() {
        let ids = discardResetTabIds
        discardResetTabIds = []
        guard let window = windows.windows.first else { return }
        for id in ids {
            guard let (spaceId, durable) = browserState.durableTab(for: id) else { continue }
            window.emitVisibleTabUpdate(browserState.runtimeOverlay.applied(to: durable), spaceId: spaceId)
        }
    }

    /// The bridge is shared by every window: each call goes to the window holding the page, never
    /// to whichever window registered last, which may be closed.
    private func installTabShareRouting() {
        let windows = windows
        let bridge = engineFactory.tabShareBridge
        bridge.pickerPresenter = { origin, requester, wantsAudio, selfTab in
            await windows.window(for: requester)?.presentTabSharePicker(origin: origin, requester: requester, wantsAudio: wantsAudio, selfTab: selfTab) ?? .cancel
        }
        bridge.sessionStarter = { tabId, requester in
            windows.window(for: requester)?.startTabShare(tabId: tabId, requester: requester)
        }
        bridge.sessionStopper = { token in
            windows.windows.forEach { $0.tabShareSessions.stop(token: token) }
        }
        let capture = engineFactory.captureHandler
        let screenPicker = screenPicker
        bridge.screenStarter = { requester, wantsAudio, maxSize in
            guard windows.window(for: requester) != nil,
                  let filter = await screenPicker.pick(allowing: [.singleDisplay, .singleWindow]) else { return nil }
            // The pick consents to the picture only: sound has its own grant, asked once. Refused, the share has no sound.
            let audio = wantsAudio ? await SystemAudioAccess.request() : false
            let screen = ScreenCaptureStream(filter: filter, maxSize: maxSize)
            guard (try? await screen.start()) != nil else {
                screen.stop()
                return ["mode": "failed"]
            }
            guard let window = windows.window(for: requester) else {
                screen.stop()
                return nil
            }
            return window.tabShareSessions.start(screen: screen, requester: requester, audio: audio)
        }
        capture.picker = { title, sources in
            let modes: SCContentSharingPickerMode = [
                sources.contains("screen") ? .singleDisplay : [],
                sources.contains("window") ? .singleWindow : []
            ]
            if sources.contains("tab"), let window = windows.activeWindow {
                switch await window.presentTabSharePicker(origin: title, requester: nil, allowsSystem: !modes.isEmpty) {
                case .tab(let tabId): return .tab(tabId)
                case .cancel: return nil
                case .system: break
                }
            }
            guard !modes.isEmpty, !Task.isCancelled else { return nil }
            return await screenPicker.pick(allowing: modes).map { .screen($0) }
        }
        bridge.streamOpener = { streamId, mediaSource, origin, requester in
            guard let grant = capture.redeem(streamId, mediaSource: mediaSource, origin: origin) else { return nil }
            let reply: [String: Any]?
            let window: MainWindowController?
            switch grant.source {
            case .tab(let tabId):
                window = windows.window(forTab: tabId)
                reply = window?.startTabShare(tabId: tabId, requester: requester)
            case .screen(let filter):
                let screen = ScreenCaptureStream(filter: filter)
                window = windows.window(for: requester)
                guard window != nil, (try? await screen.start()) != nil else { return nil }
                reply = window?.tabShareSessions.start(screen: screen, requester: requester)
            }
            if let token = reply?["token"] as? String { capture.captureStarted(token: token, grant: grant) }
            return reply
        }
        engineFactory.tabShareFrameSchemeHandler.frameProvider = { token, afterSeq, wantsKey, puller in
            for window in windows.windows {
                let result = window.tabShareSessions.frame(token: token, afterSeq: afterSeq, wantsKey: wantsKey, puller: puller)
                if case .gone = result { continue }
                return result
            }
            return .gone
        }
        engineFactory.tabShareFrameSchemeHandler.audioProvider = { token, puller in
            for window in windows.windows {
                let result = window.tabShareSessions.audio(token: token, puller: puller)
                if case .gone = result { continue }
                return result
            }
            return .gone
        }
    }

    /// Opens the databases and loads settings, profiles and spaces. Idempotent: every caller awaits one run.
    func bootstrap() async throws {
        if let bootstrapTask { return try await bootstrapTask.value }
        let task = Task { try await performBootstrap() }
        bootstrapTask = task
        try await task.value
    }

    private func performBootstrap() async throws {
        let appSupportDirectory = appSupportDirectory
        let bootstrap = try await StartupBackgroundWork.runBlocking {
            try Self.makeDatabaseBootstrap(appSupportDirectory: appSupportDirectory)
        }
        let dbManager = bootstrap.dbManager
        appStore = bootstrap.appStore
        let settingsStore = SettingsStore(directory: URL(filePath: appSupportDirectory))
        self.dbManager = dbManager
        var startupSnapshot = bootstrap.startupSnapshot
        startupSnapshot.windowBackgroundColor = MainWindowController.normalizedCSSColor(settingsStore.get("windowBackgroundColor"))
        self.startupSnapshot = startupSnapshot
        self.settingsStore = settingsStore
        if settingsStore.sessionCleanShutdown { launchAbsence = settingsStore.lastQuitAt.map { Date().timeIntervalSince($0) } }
        engineFactory.setTrackingPrevention(settingsStore.preventCrossSiteTracking)
        engineFactory.setGlobalPrivacyControl(settingsStore.sendGPC)
        engineFactory.setHTTPSOnly(settingsStore.httpsOnly)
        engineFactory.setMinimumFontSize(settingsStore.minimumFontSize)
        engineFactory.setFullRefreshRate(settingsStore.fullRefreshRate)
        engineFactory.setAutoplayPolicy(settingsStore.get("autoplayPolicy") ?? "audio")
        engineFactory.setFeatureFlagOverrides(settingsStore.featureFlagOverrides)
        engineFactory.agentsProfileId = settingsStore.get(AgentControl.agentsProfileKey).flatMap(UUID.init(uuidString:))
        if let loadError = settingsStore.initialLoadError {
            showDegradedDatabaseAlert(
                subject: "settings",
                message: "Lilo couldn't load its settings".localized,
                informative: "Default settings are in use for this session.".localized,
                error: loadError
            )
        }
        KeyboardShortcuts.load(from: settingsStore)
        terminalHost.powerKeeper = powerKeeper
        terminalHost.changesHost = changesHost
        stitchTabs.settingsStore = settingsStore
        stitchTabs.appSupportDirectory = appSupportDirectory
        if !ProcessInfo.isRunningUnderXCTest {
            keepAwakeStatusItem = KeepAwakeStatusItem(context: self)
            powerKeeper.start(lidActions: { [weak self] in
                SystemLidActions(
                    freezeWebTabs: { [weak self] in self?.browserState.freezeAllEngines() ?? [] },
                    agentProcesses: { [weak self] in self?.agentControl.sessions.map(\.connection.peerPID).filter { $0 > 0 } ?? [] }
                )
            }, monitorSystem: true)
        }
        powerKeeper.apply(PowerKeeper.Settings(get: settingsStore.get))
        // The chrome shows only the helper's status: the other state changes stay native.
        var sentHelperStatus: String?
        powerKeeper.onChange = { [weak self] state in
            self?.keepAwakeStatusItem?.update(state)
            guard state.helperStatus != sentHelperStatus else { return }
            sentHelperStatus = state.helperStatus
            for window in self?.windows.windows ?? [] {
                window.bridgeRouter.send(event: "keepAwakeChanged", data: ["helperStatus": state.helperStatus])
            }
        }
        NotificationCenter.default.addObserver(forName: .storesSaved, object: nil, queue: .main) { [weak self] note in
            let saved = note.object as? Bool
            MainActor.assumeIsolated {
                guard let self, let saved, saved != self.storesSaved else { return }
                self.storesSaved = saved
                self.windows.windows.forEach { $0.sendStoresSaved() }
            }
        }
        NotificationCenter.default.addObserver(forName: NSApplication.didBecomeActiveNotification, object: nil, queue: .main) { [weak self] _ in
            // Approval happens in System Settings, while Lilo is in the background.
            MainActor.assumeIsolated {
                if self?.powerKeeper.state.helperStatus == "requiresApproval" { self?.powerKeeper.refreshHelperStatus() }
                self?.terminalHost.refreshGitStats()
            }
        }
        browserState.allowsNotifications = { [weak self] origin, spaceId in
            guard let self, let space = spaceManager?.space(with: spaceId), !space.isPrivate else { return false }
            return profileContexts.existingContext(for: space.profileId)?.history.permission(origin: origin, type: "notifications") == true
        }
        // A profile's store bears its id; a private space's store bears none and gets no table. WebKit asks as a process starts,
        // which must not load or evict a profile.
        engineFactory.notificationStoreDecisionsHandler = { [weak self] store in
            guard let profileId = store.identifier, let profile = self?.profileContexts.existingContext(for: profileId) else { return [:] }
            return profile.history.permissions(ofType: "notifications")
        }
        // A worker has a profile and no Space: its tab opens in the Space on screen when that one has its profile, else in the profile's first.
        engineFactory.notificationBridge.openWindowHandler = { [weak self] store, url in
            guard let self, let profileId = store.identifier, let window = windows.activeWindow,
                  let spaces = spaceManager?.spaces(for: profileId).filter({ !$0.isPrivate }),
                  let space = spaces.first(where: { $0.id == window.tabManager.currentSpaceId }) ?? spaces.first else { return nil }
            if space.id != window.tabManager.currentSpaceId { window.requestSpaceSwitch(id: space.id) }
            guard let tab = window.createTabStateFirst(url: url, inSpace: space.id) else { return nil }
            window.window?.makeKeyAndOrderFront(nil)
            return window.tabManager.engineTab(for: tab.id)?.wkWebView
        }
        let profileManager = ProfileManager(dbManager: dbManager, engineFactory: engineFactory, makeProfileId: makeProfileId)
        self.profileManager = profileManager
        try profileManager.loadProfiles(
            startupSnapshot.profiles,
            lastActiveProfileId: startupSnapshot.lastActiveProfileId
        )
        profileManager.delegate = self
        let spaceManager = SpaceManager(store: bootstrap.appStore)
        self.spaceManager = spaceManager
        spaceManager.loadSpaces(startupSnapshot.spaces)
        spaceManager.delegate = self
        browserState.appStore = bootstrap.appStore
        browserState.finishMoves()
        // Last: an agent may connect at once, and its calls need the profiles and spaces loaded above.
        if settingsStore.get("agentControlEnabled") == "true" {
            agentControl.setEnabled(true)
            // It reads and may rewrite the agents' configuration files: off the main thread.
            let home = FileManager.default.homeDirectoryForCurrentUser
            Task.detached(priority: .utility) { AgentClientConfig.repairMovedConfigs(home: home) }
        }
    }

    /// At launch, and when the blocker is turned on in a session that launched with it off (nothing
    /// was compiled and the list service never started then).
    func startContentBlocker() async {
        guard let settingsStore else { return }
        engineFactory.setHiddenElements(settingsStore.hiddenElements)
        let enabled = settingsStore.contentBlockerEnabled
        // With a usable FilterListService cache the bundled list would be compiled only to be
        // replaced moments later by the cached external rules; the bundled compile is the
        // no-cache (first-run) fallback.
        if !enabled {
            engineFactory.applyBlockerChange(enabled: false)
        } else if !FilterListService.hasUsableCache {
            await engineFactory.rebuildBlocker(allowlist: settingsStore.blockerAllowlist)
        }
        // Upgrade the small bundled list to the full EasyList in the background (cache, then network).
        guard enabled, filterListService == nil else { return }
        let service = FilterListService(
            engineFactory: engineFactory,
            allowlistProvider: { [weak self] in self?.settingsStore?.blockerAllowlist ?? BlockerAllowlist() }
        )
        service.listSelection = { [weak self] in self?.settingsStore?.filterListSelection ?? .init() }
        service.onBlockerExtensionChanged = { [weak self] in self?.reloadBlockerExtension() }
        service.onListsFetched = { [weak self] in self?.stitchTabs.filtersChanged() }
        filterListService = service
        service.start()
    }

    /// The blocker was switched on or off in settings.
    func setContentBlockerEnabled(_ enabled: Bool) {
        engineFactory.applyBlockerChange(enabled: enabled)
        // Allowlist edits made while the blocker was off were never compiled.
        if enabled, let settingsStore {
            Task { await engineFactory.rebuildBlocker(allowlist: settingsStore.blockerAllowlist) }
        }
        reloadBlockerExtension()
        if enabled, filterListService == nil {
            Task { await startContentBlocker() }
        }
    }

    /// Keeps `selector` hidden on `host`'s pages from their next load, and tells every window's settings.
    func hideElement(_ selector: String, onHost host: String) {
        guard let settingsStore else { return }
        var elements = settingsStore.hiddenElements
        guard elements[host]?.contains(selector) != true else { return }
        elements[host, default: []].append(selector)
        settingsStore.hiddenElements = elements
        engineFactory.setHiddenElements(settingsStore.hiddenElements)
        let data: [String: Any] = ["settings": settingsStore.allSettings()]
        windows.windows.forEach { $0.bridgeRouter.send(event: "settingsLoaded", data: data) }
    }

    /// The content blocker's built-in extension, while the blocker runs and once written.
    var blockerExtensionURL: URL? {
        let url = FilterListService.blockerExtensionURL
        guard settingsStore?.contentBlockerEnabled == true,
              FileManager.default.fileExists(atPath: url.appendingPathComponent("manifest.json").path) else { return nil }
        return url
    }

    /// Loads the built-in extension into every profile anew, or removes it while the blocker is off.
    func reloadBlockerExtension() {
        let url = blockerExtensionURL
        for context in profileContexts.allContexts {
            Task { await context.extensions.loadBlockerExtension(at: url) }
        }
    }

    /// The content blocker's state for the settings page.
    var contentBlockerStatus: [String: Any] {
        let status = filterListService?.status ?? .init()
        var state: [String: Any] = ["updating": filterListService?.isRefreshing ?? false, "lists": status.lists]
        if let updated = status.updated { state["updated"] = updated.timeIntervalSince1970 }
        return state
    }

    /// Fetches and converts the lists now; nothing while the blocker is off.
    func updateFilterLists() async {
        await filterListService?.refreshNow()
    }

    /// Wakes every suspended page ahead of `closePagesBeforeQuit`, which cannot wait for the wake a teardown starts.
    /// True while a page is still waking: `completion` then runs once, when the last one is live.
    func resumePagesBeforeQuit(completion: @escaping () -> Void) -> Bool {
        let suspended = browserState.allTabIds().compactMap { browserState.liveEngine(forTab: $0) }.filter(\.isFrozen)
        // One more than the pages, released after the loop: a resume answering at once never ends the count early.
        var waking = suspended.count + 1
        for engine in suspended {
            engine.resume {
                waking -= 1
                if waking == 0 { completion() }
            }
        }
        waking -= 1
        return waking > 0
    }

    /// Closes every live page through its beforeunload, pagehide and unload handlers: a site writing its
    /// sign-in back to storage there would otherwise lose it when the quit kills the process.
    func closePagesBeforeQuit() {
        let engines = browserState.allTabIds().compactMap { browserState.liveEngine(forTab: $0) }
        // beforeunload first, waited for: its writes are then on their way before the exit stops the network
        // process, which would drop them. A page still suspended runs it in its teardown, unwaited.
        var running = 0
        for engine in engines where !engine.isFrozen {
            running += 1
            engine.runBeforeUnload { running -= 1 }
        }
        let deadline = Date().addingTimeInterval(0.5)
        while running > 0, Date() < deadline { RunLoop.main.run(mode: .default, before: deadline) }
        for engine in engines { engine.teardown() }
    }

    /// Releases the Stitch pages of every space past the windows' budget, least recently active first, and those idle past
    /// the discard threshold, but the lifecycle's protected tabs (pinned, restoring, with unsaved data). A released tab keeps
    /// its place and loads its page again when shown.
    func trimStitchPages(policy: TabLifecycleCoordinator.Policy, cap: Int?) {
        releaseClosedStitchPages()
        let live = Set(stitchTabs.views.keys)
        guard !live.isEmpty else { return }
        let tabs = live.compactMap(openTab)
        let kept = stitchPagesInUse
            .union(TabLifecycleCoordinator(config: lifecycleConfig).idleDiscardProtectedEngineIds(tabs: tabs, availableEngineIds: live))
        let activeAt = { (tab: Tab) in tab.lastActiveAt ?? self.stitchTabs.view(for: tab.id)?.createdAt ?? .distantPast }
        let candidates = tabs.filter { !kept.contains($0.id) }.sorted { activeAt($0) > activeAt($1) }
        let budget = windows.windows.reduce(0) { $0 + $1.activeSpaceTrimBudget(policy: policy, cap: cap) }
        let room = budget - (live.count - candidates.count)
        let idleSince = Date().addingTimeInterval(-lifecycleConfig.discardThreshold)
        var released: Set<UUID> = []
        // Past the budget a page goes, loading or not; idle, only once it is done loading.
        for (index, tab) in candidates.enumerated() where index >= room || (activeAt(tab) < idleSince && !tab.isLoading) {
            released.insert(tab.id)
        }
        releaseStitchPages(released)
    }

    /// Ends the pages of `ids`: the one path a tab's Stitch page is released by. An open tab in use (on screen, about to be
    /// shown, in Picture in Picture, in a call or shared) keeps its page; a released one stays open to extensions,
    /// discarded, under the same id.
    func releaseStitchPages(_ ids: Set<UUID>) {
        let ids = ids.filter { stitchTabs.view(for: $0) != nil }
        guard !ids.isEmpty else { return }
        let inUse = stitchPagesInUse
        for id in ids {
            let isOpen = openTab(id) != nil
            if isOpen, inUse.contains(id) { continue }
            stitchTabs.forget(id)
            guard isOpen else { continue }
            browserState.runtimeOverlay.discardRuntimeState(for: id)
            if let adapter = browserState.tabAdapter(forTab: id) { adapter.tabManager?.reportExtensionTabChange(of: adapter, ["discarded"]) }
        }
    }

    private var stitchPagesInUse: Set<UUID> {
        // The tabs a page shares with getDisplayMedia, by their page's handle.
        let shared = Set(stitchTabs.views.values.compactMap { $0.sharing.flatMap { $0.surface == .browser ? $0.key : nil } })
        return browserState.displayedTabIds.union(browserState.glancedTabIds).union(browserState.pictureInPictureOpenerIds)
            .union(windows.windows.flatMap { [$0.tabManager.activeTabId, $0.preparedSpaceTab?.id].compactMap { $0 } })
            .union(callTabIds)
            .union(stitchTabs.views.values.filter { $0.page.map { shared.contains($0.handle.raw) } == true }.map(\.id))
    }

    /// Ends the pages of tabs closed, archived or gone with their space.
    func releaseClosedStitchPages() {
        releaseStitchPages(Set(stitchTabs.views.keys.filter { openTab($0) == nil }))
    }

    private func openTab(_ id: UUID) -> Tab? {
        browserState.durableTab(for: id).map { browserState.runtimeOverlay.applied(to: $0.tab) }.flatMap { $0.isClosed ? nil : $0 }
    }

    @discardableResult
    func discardEngine(_ engine: WKWebViewTab) -> Any? {
        let state = engine.interactionState
        engine.teardown()
        return state
    }

    /// Closes a removed space's tab to extensions. Without this WebKit keeps an open extension tab whose
    /// web view is torn down, so content scripts and tab queries hit a zombie.
    func discardTabAdapter(_ adapter: TabExtensionAdapter) {
        (adapter.extensionWindow as? WindowExtensionAdapter)?.remove(tab: adapter)
        let registry = adapter.profileId.flatMap { profileContexts.existingContext(for: $0)?.extensions }
        registry?.controller.didCloseTab(adapter, windowIsClosing: false)
        registry?.forgetTab(adapter.tabId)
    }

    /// Fires `sessions.onChanged` to the listening extensions of the profile whose recently closed changed in `spaceId`,
    /// unless private.
    func recentlyClosedChanged(inSpace spaceId: UUID) {
        guard let space = spaceManager?.space(with: spaceId), !space.isPrivate,
              let registry = profileContexts.existingContext(for: space.profileId)?.extensions else { return }
        registry.emitGapEvent("sessions", "onChanged", args: [], requiredPermission: "sessions")
    }

    /// Opens a browser window on `spaceId`, cascaded from the active window unless a frame is given.
    @discardableResult
    func openWindow(on spaceId: UUID, opening: MainWindowController.Opening, frame: NSRect? = nil) -> MainWindowController {
        let frame = frame ?? windows.activeWindow?.window.map { $0.frame.offsetBy(dx: 24, dy: -24) }
        let controller = MainWindowController(context: self, launch: .space(spaceId, frame: frame, opening: opening))
        windows.add(controller)
        controller.showWindow(nil)
        controller.window?.makeKeyAndOrderFront(nil)
        return controller
    }

    // MARK: - Engine lifecycle

    var lifecycleConfig: LifecyclePolicyConfig = .default

    /// One controller for every window: it trims the hidden spaces of the shared store, and asks
    /// each window to trim and sync the space it shows.
    private(set) lazy var hiddenSpaceLifecycle: HiddenSpaceLifecycleController = {
        let controller = HiddenSpaceLifecycleController(
            store: browserState,
            config: lifecycleConfig,
            discardEngine: { [weak self] in self?.discardEngine($0) },
            syncActiveState: { [weak self] in self?.windows.windows.forEach { $0.syncActiveBrowserState() } },
            trimActiveSpaceEngines: { [weak self] policy, cap, freezes in
                self?.windows.windows.forEach { $0.trimActiveSpace(policy: policy, cap: cap, freezesExcessEngines: freezes) }
                self?.trimStitchPages(policy: policy, cap: cap)
            }
        )
        controller.onConstrainedPowerChange = { [weak self] constrained in
            // Low Power Mode / thermal pressure: no speculative prewarming, and no decorative animation
            // or backdrop blur in the chrome.
            self?.engineFactory.suppressWarmPool = constrained
            self?.windows.windows.forEach { $0.sendPowerMode(constrained) }
        }
        controller.onBatteryPowerChange = { [weak self] _ in
            // Nil until settings load, which applies the preset with the current power source.
            guard let preset = self?.settingsStore?.lifecyclePreset else { return }
            self?.applyLifecyclePreset(preset)
        }
        controller.onMemoryPressure = { [weak self] in self?.engineFactory.dropWarmPool() }
        controller.onBackgrounded = { [weak self] in
            self?.engineFactory.releaseWarmPool(after: .seconds(60))
            self?.windows.windows.forEach { $0.moveDockedCallToPanel() }
        }
        controller.onForegrounded = { [weak self] in
            guard let self else { return }
            windows.windows.forEach { $0.moveFloatingCallToDock() }
            let window = windows.activeWindow
            engineFactory.resumeWarmPool(
                dataStore: window?.tabManager.dataStore ?? engineFactory.defaultDataStore(),
                profileId: window?.tabManager.profileId
            )
        }
        controller.setupObservers()
        if controller.isConstrainedPower { engineFactory.suppressWarmPool = true }
        return controller
    }()

    /// Re-arms the idle sweep with new thresholds; called at startup and live on Settings change.
    func applyLifecyclePreset(_ preset: LifecyclePreset) {
        lifecycleConfig = .config(for: preset, onBatteryPower: hiddenSpaceLifecycle.isOnBatteryPower)
        hiddenSpaceLifecycle.applyConfig(lifecycleConfig)
    }

    /// Engines follow the foreground policy while any window is on screen. Element fullscreen moves the active page to
    /// a window and Space of its own: the window it left still counts, or the video would be put in PiP and backgrounded.
    var anyWindowVisible: Bool {
        windows.windows.contains {
            $0.window?.occlusionState.contains(.visible) == true
                || $0.tabManager.activeEngineTab.map { $0.wkWebView.fullscreenState != .notInFullscreen } == true
        }
    }

    func windowVisibilityChanged() {
        let anyVisible = anyWindowVisible
        guard anyVisible != hiddenSpaceLifecycle.isWindowVisible else { return }
        hiddenSpaceLifecycle.windowOcclusionChanged(isVisible: anyVisible)
    }

    /// Set when the app quits: windows closing then must not be forgotten.
    var isQuitting = false
    /// Set by applicationWillTerminate: everything is saved and the databases are closed.
    var isTerminating = false

    // MARK: - Database alerts

    /// Non-fatal cousin of `showFatalDatabaseAlert`: shown at most once per `subject` per launch.
    /// "Continue" keeps the current degraded behavior; "Quit" terminates. No automatic repair.
    /// A full disk shows none: macOS reports it, and each write that failed is logged and tried again.
    func showDegradedDatabaseAlert(
        subject: String,
        message: String,
        informative: String,
        error: Error
    ) {
        guard (error as? POSIXError)?.code != .ENOSPC, (error as? CocoaError)?.code != .fileWriteOutOfSpace,
              notifiedDegradedDatabaseSubjects.insert(subject).inserted else { return }
        Self.logger.error("degraded database (\(subject, privacy: .public)): \(error.localizedDescription, privacy: .public)")
        // A modal alert would block the test runner until it times out.
        guard !ProcessInfo.isRunningUnderXCTest else { return }
        let alert = NSAlert()
        alert.messageText = message
        alert.informativeText = unsafe String(format: "%@\n\nError: %@".localized, informative, error.localizedDescription)
        alert.alertStyle = .critical
        alert.addButton(withTitle: "Continue".localized)
        alert.addButton(withTitle: "Quit".localized)
        if alert.runModal() == .alertSecondButtonReturn {
            NSApp.terminate(nil)
        }
    }

    func notifyProfileDatabaseFailure(profileId: UUID, error: Error) {
        let name = profileManager?.profiles.first(where: { $0.id == profileId })?.name ?? profileId.uuidString
        unsafe showDegradedDatabaseAlert(
            subject: profileId.uuidString,
            message: String(format: "Lilo can't open the database for the profile \"%@\"".localized, name),
            informative: "Its tabs, history and downloads are unavailable this session.".localized,
            error: error
        )
    }

    func showFatalDatabaseAlert(_ error: Error) {
        let alert = NSAlert()
        alert.messageText = "Lilo can't open its database".localized
        alert.informativeText = unsafe String(
            format: "A database error occurred. Check that your disk has free space, then open Lilo again. If it keeps happening, please report this issue.\n\nError: %@".localized,
            error.localizedDescription
        )
        alert.alertStyle = .critical
        alert.addButton(withTitle: "Quit".localized)
        alert.runModal()
        NSApp.terminate(nil)
    }

    // MARK: - Startup snapshot

    nonisolated private static func makeDatabaseBootstrap(appSupportDirectory: String) throws -> DatabaseBootstrap {
        let dbManager = try DatabaseManager(appSupportDirectory: appSupportDirectory)
        let appStore = dbManager.appStore
        var startupSnapshot = try loadStartupSnapshot(from: appStore)
        if let profileId = preferredProfileId(from: startupSnapshot) {
            startupSnapshot.storedSpaceIdsByProfile = [profileId: loadStoredSpaceIds(of: profileId, from: appStore)]
        }
        return DatabaseBootstrap(
            dbManager: dbManager,
            appStore: appStore,
            startupSnapshot: startupSnapshot
        )
    }

    /// The window background color is the settings', read once they open.
    nonisolated static func loadStartupSnapshot(from store: AppStore) throws -> StartupSnapshot {
        StartupSnapshot(
            profiles: Profile.all(in: store),
            spaces: try store.spaces(),
            lastActiveProfileId: (store.state("app")["lastActiveProfileId"] as? String).flatMap(UUID.init(uuidString:)),
            storedSpaceIdsByProfile: [:],
            windowBackgroundColor: nil,
            windows: try store.windows()
        )
    }

    nonisolated static func preferredProfileId(from snapshot: StartupSnapshot) -> UUID? {
        snapshot.lastActiveProfileId
            ?? snapshot.profiles.first(where: \.isDefault)?.id
            ?? snapshot.profiles.first?.id
    }

    /// The spaces `profileId` last showed: `lastActiveSpaceId` and `lastPersistentSpaceId`.
    nonisolated static func loadStoredSpaceIds(of profileId: UUID, from store: AppStore) -> [String: UUID] {
        store.state(profileId.uuidString).reduce(into: [:]) { ids, entry in
            guard entry.key.hasSuffix("SpaceId"), let id = (entry.value as? String).flatMap(UUID.init(uuidString:)) else { return }
            ids[entry.key] = id
        }
    }
}

enum BrowserContextError: Error {
    case notBootstrapped
}

// MARK: - Space and profile changes

// Spaces and profiles are shared by every window: each change reaches all of them.
extension BrowserContext {
    func spaceManager(_ manager: SpaceManager, didCreateSpace space: Space) {
        putInCore(space)
        windows.windows.forEach { $0.spaceWasCreated(space) }
        if !space.isPrivate { keepAgentsSpacesLast(manager) }
    }

    func spaceManager(_ manager: SpaceManager, didDeleteSpace space: Space) {
        _ = try? profileContexts.context(for: space.profileId).history.tabs("spaces.remove", ["id": space.id.uuidString])
        let showingWindows = windows.windows(showing: space.id)
        // A shown space's engines live in its shared host and leave with the first window's discard.
        browserState.removeSpace(
            id: space.id,
            discardEngine: showingWindows.isEmpty ? { [self] in discardEngine($0) } : nil,
            discardTabAdapter: discardTabAdapter
        )
        releaseClosedStitchPages()
        if space.isPrivate {
            profileManager?.releaseEphemeralDataStore(for: space.id)
            profileContexts.existingContext(for: space.profileId)?.history.dropPartition(space.id.uuidString)
            downloadManager.forgetPrivateDownloads(inSpace: space.id)
            privateSitePermissions[space.id] = nil
        } else {
            deleteOrphanedSpaceStates(inProfile: space.profileId)
        }
        windows.windows.forEach { $0.spaceWasDeleted(space, by: manager) }
        // Each window goes back to the user space it last showed; an Agents space only when nothing else is left.
        let agentsSpaceIds = settingsStore?.agentsSpaceIds ?? []
        let userSpaceIds = Set(manager.spaces.filter { !$0.isPrivate && !agentsSpaceIds.contains($0.id) }.map(\.id))
        for window in showingWindows {
            let replacement = window.recentSpaceIds.first(where: userSpaceIds.contains)
                ?? manager.spaces.first { userSpaceIds.contains($0.id) }?.id
                ?? manager.spaces.first?.id
            if let replacement { window.switchToSpace(replacement) }
        }
    }

    /// Gives the profile's lilo-core the space's props; a private space's tabs are never written.
    private func putInCore(_ space: Space) {
        do { try profileContexts.context(for: space.profileId).history.tabs("spaces.put", space.coreProps) } catch {
            Self.logger.error("space write failed: \(error.localizedDescription, privacy: .public)")
        }
    }

    /// Drops the saved interaction states of the profile's gone spaces, queued behind every earlier save. A space's row
    /// leaves global.db before this runs: a crash in between only leaves states a later sweep drops.
    func deleteOrphanedSpaceStates(inProfile profileId: UUID) {
        guard let spaceManager else { return }
        let core: LiloCore
        do { core = try profileContexts.context(for: profileId).history } catch {
            Self.logger.error("orphaned space state sweep skipped a profile: \(error.localizedDescription, privacy: .public)")
            return
        }
        core.retainInteractionStates(spaces: Set(spaceManager.spaces(for: profileId).filter { !$0.isPrivate }.map(\.id)))
    }

    func spaceManager(_ manager: SpaceManager, didUpdateSpace space: Space) {
        putInCore(space)
        windows.windows.forEach { $0.spaceWasUpdated(space) }
    }

    /// Only a space created while no window shows any space reaches here: a window switches itself.
    func spaceManager(_ manager: SpaceManager, didActivateSpace id: UUID) {
        windows.windows.filter { $0.tabManager.currentSpaceId == nil }.forEach { $0.switchToSpace(id) }
    }

    /// The Agents spaces stay after the user's own spaces, where the bar draws them apart. True when one
    /// had to move.
    @discardableResult
    private func keepAgentsSpacesLast(_ manager: SpaceManager) -> Bool {
        let agentsSpaceIds = settingsStore?.agentsSpaceIds ?? []
        guard let lastUserSpace = manager.spaces.lastIndex(where: { !$0.isPrivate && !agentsSpaceIds.contains($0.id) }),
              let misplaced = manager.spaces[..<lastUserSpace].first(where: { agentsSpaceIds.contains($0.id) }) else { return false }
        // One at a time: each move reports back here, which moves the next.
        try? manager.moveSpace(id: misplaced.id, toIndex: .max)
        return true
    }

    func spaceManager(_ manager: SpaceManager, didReorderSpaces spaces: [Space]) {
        // The move back reports the final order itself.
        guard !keepAgentsSpacesLast(manager) else { return }
        StartupMetrics.trace("space-dnd", "stage=delegateDidReorderSpaces order=\(StartupMetrics.spaceOrderDescription(spaces))")
        windows.windows.forEach { $0.spacesWereReordered(spaces) }
    }
}

extension BrowserContext {
    func profileManager(_ manager: ProfileManager, didCreateProfile profile: Profile) {
        windows.windows.forEach { $0.profileWasCreated(profile) }
    }

    func profileManager(_ manager: ProfileManager, didDeleteProfile profile: Profile) {
        profileContexts.removeContext(for: profile.id)
        StitchSessionRef.end("persistent:\(profile.id.uuidString)")
        windows.windows.forEach { $0.profileWasDeleted(profile) }
    }

    func profileManager(_ manager: ProfileManager, didUpdateProfile profile: Profile) {
        windows.windows.forEach { $0.profileWasUpdated(profile) }
    }

    func profileManager(_ manager: ProfileManager, didActivateProfile id: UUID) {
        windows.windows.forEach { $0.profileWasActivated(id) }
    }
}

// MARK: - App-wide observers

// Installed once, whatever the number of windows: each event goes to the window it concerns.
extension BrowserContext {
    /// Bridges DownloadManager activity to chrome.downloads.on{Created,Changed,Erased}, for the extensions of the download's
    /// own profile. Every download source converges on DownloadManager's observer chokepoint, so one observer covers user- and
    /// extension-initiated downloads. onChanged diffs only `DownloadGapEventTracker.diffFields`.
    private func installDownloadGapEventObservers() {
        let tracker = DownloadGapEventTracker()
        downloadManager.addObserver { [weak self] item in
            guard let self, let id = item.id, !downloadManager.isPrivateDownload(profileId: item.profileId) else { return }
            // Ids are per profile database.
            let key = DownloadGapEventTracker.Key(profileId: item.profileId, id: id)
            // Bookkeeping runs for every download so an extension loaded later never sees a stale
            // onCreated; only the emit is gated on a listener being present.
            let previous = tracker.lastItems.updateValue(item, forKey: key)
            if previous == nil, tracker.lastItems.count > DownloadGapEventTracker.pruneThreshold { tracker.pruneFinished(keeping: key) }
            // Progress ticks only move bytes, which no diff field reports: skip them before building
            // any Chrome dictionary or resolving listeners.
            if let previous, previous.state == item.state, previous.destinationPath == item.destinationPath,
               previous.error == item.error, previous.fileMissing == item.fileMissing, previous.endedAt == item.endedAt {
                return
            }
            let registry = item.profileId.flatMap { self.profileContexts.existingContext(for: $0)?.extensions }
            let hasListener = registry.map { !$0.extensionIds(withPermission: "downloads").isEmpty } ?? false
            let current = DownloadsBridgeHandler.chromeDownloadItem(item)
            guard let previous else {
                // An item started before the prune horizon was already announced, then pruned.
                if hasListener, item.startedAt > tracker.pruneHorizon {
                    registry?.emitGapEvent("downloads", "onCreated", args: [current], requiredPermission: "downloads")
                }
                return
            }
            let prev = DownloadsBridgeHandler.chromeDownloadItem(previous)
            var delta: [String: Any] = ["id": Int(id)]
            var changed = false
            for field in DownloadGapEventTracker.diffFields where !downloadChromeFieldEqual(prev[field], current[field]) {
                delta[field] = ["previous": prev[field] ?? NSNull(), "current": current[field] ?? NSNull()]
                changed = true
            }
            if changed, hasListener {
                registry?.emitGapEvent("downloads", "onChanged", args: [delta], requiredPermission: "downloads")
            }
        }
        downloadManager.onErased = { [weak self] id, profileId in
            tracker.lastItems[DownloadGapEventTracker.Key(profileId: profileId, id: id)] = nil
            guard let self else { return }
            for window in windows.windows where window.downloadStore?.profileId == profileId {
                window.bridgeRouter.send(event: "downloadErased", data: ["id": Int(id)])
            }
            guard !downloadManager.isPrivateDownload(profileId: profileId), let profileId else { return }
            profileContexts.existingContext(for: profileId)?.extensions.emitGapEvent("downloads", "onErased", args: [Int(id)], requiredPermission: "downloads")
        }
    }
}

extension BrowserContext {
    /// Bridges every folder change, from the sidebar or an extension, to chrome.tabGroups events for the extensions of the
    /// space's profile.
    private func installTabGroupEventObserver() {
        browserState.observesFolders = { [weak self] spaceId in
            guard let self, let space = spaceManager?.space(with: spaceId),
                  let registry = profileContexts.existingContext(for: space.profileId)?.extensions else { return false }
            return !registry.extensionIds(withPermission: "tabGroups").isEmpty
        }
        browserState.onFoldersChanged = { [weak self] spaceId, old, new in
            guard let self, let space = spaceManager?.space(with: spaceId),
                  let registry = profileContexts.existingContext(for: space.profileId)?.extensions else { return }
            engineFactory.tabGroupsHandler.foldersChanged(from: old, to: new, isPrivate: space.isPrivate, registry: registry)
        }
    }
}

/// Accumulator for chrome.downloads events: the last item per download id (onCreated fired for it,
/// and the base onChanged diffs against). Held by the observer closure.
private final class DownloadGapEventTracker {
    /// Discrete Chrome DownloadItem fields that warrant an onChanged. Byte-progress fields
    /// (bytesReceived/totalBytes/fileSize) are intentionally excluded: Chrome doesn't fire onChanged
    /// for raw progress, and including them would emit several events per second per active download.
    static let diffFields = ["state", "paused", "filename", "danger", "error", "exists", "endTime"]
    static let pruneThreshold = 200

    struct Key: Hashable {
        let profileId: UUID?
        let id: Int64
    }

    var lastItems: [Key: DownloadItem] = [:]
    /// The latest start among pruned items; a new download always starts after it.
    private(set) var pruneHorizon = Date.distantPast

    /// Interrupted items younger than this stay: they are usually resumed soon, and a pruned one
    /// would resume without its first onChanged.
    static let interruptedRetention: TimeInterval = 86_400

    /// Drops finished items, which only a rare later change (file removed, resume) would diff against.
    func pruneFinished(keeping key: Key) {
        let interruptedCutoff = Date().addingTimeInterval(-Self.interruptedRetention)
        for (tracked, item) in lastItems where tracked != key && (item.state == .complete
            || (item.state == .interrupted && (item.endedAt ?? item.startedAt) < interruptedCutoff)) {
            lastItems[tracked] = nil
            if item.startedAt > pruneHorizon { pruneHorizon = item.startedAt }
        }
    }
}

/// Equality for a single Chrome download field across snapshots (nil-aware; values are String/Bool/Int).
private func downloadChromeFieldEqual(_ a: Any?, _ b: Any?) -> Bool {
    switch (a, b) {
    case (nil, nil): return true
    case let (x?, y?): return (x as? NSObject) == (y as? NSObject)
    default: return false
    }
}

extension BrowserContext {
    /// Where a data store's favicons live: its profile's lilo-core, within the private space's own partition for an
    /// ephemeral store. Nil while the profile is not loaded.
    func faviconStore(for dataStoreId: UUID) -> (core: LiloCore, partition: String?)? {
        if let profile = profileContexts.existingContext(for: dataStoreId) { return (profile.history, nil) }
        guard let space = spaceManager?.space(with: dataStoreId), space.isPrivate,
              let profile = profileContexts.existingContext(for: space.profileId) else { return nil }
        return (profile.history, dataStoreId.uuidString)
    }

    /// A number for a chrome other than a main window's, which lilo-core sends each favicon once.
    func newFaviconWindow() -> Int {
        lastFaviconWindow += 1
        return lastFaviconWindow
    }

    /// Forgets the favicons a chrome holds, in every loaded profile: it closed, or reloaded.
    func forgetFavicons(window: Int) {
        profileContexts.allContexts.forEach { $0.history.forgetFavicons(window: window) }
    }
}
