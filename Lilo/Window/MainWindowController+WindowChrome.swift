// Sidebar layout, traffic lights, window chrome, initial state, permissions, external URLs.

import AppKit
import Security
import SecurityInterface

extension MainWindowController {
    // MARK: - Window-level entry points (called by bridge handlers)

    func saveSessionBeforeQuit() {
        syncActiveBrowserState()
        // Terminals of private Spaces leave nothing behind; the others are saved for the next launch.
        let terminals = tabManager.terminalHost
        let privateSpaces = Set((context.spaceManager?.spaces ?? []).filter(\.isPrivate).map(\.id))
        for id in terminals.liveTabIds where context.browserState.durableTab(for: id).map({ privateSpaces.contains($0.spaceId) }) ?? false {
            terminals.forget(id)
        }
        terminals.saveSnapshots(visible: true)
        for space in context.spaceManager?.spaces ?? [] where space.isPrivate {
            context.downloadManager.forgetPrivateDownloads(inSpace: space.id)
        }
        saveWindowFrame()
        if let work = pendingWindowBackgroundPersistWork {
            pendingWindowBackgroundPersistWork = nil
            work.perform()
            work.cancel()
        }
        // Capture the live space's interaction states synchronously so a relaunch restores the active
        // tab and recent tabs to their exact navigation state instead of cold-loading their URLs.
        if let currentSpaceId = tabManager.currentSpaceId {
            persistInteractionStates(forSpace: currentSpaceId, synchronous: true)
        }
    }

    func clearPersistentSiteData() async {
        guard let profileManager = context.profileManager else { return }
        let dataStores = profileManager.profiles.map { profileManager.dataStore(for: $0.id) }
        // Every Stitch clear is asked before any wait: one that reached its open profile is listed there and runs again at
        // its next open if quit cuts it short.
        let stitchClears = dataStores.map { dataStore in Task { await context.stitchTabs.clear(dataStore, StitchSessionRef.allData) } }
        for dataStore in dataStores { await dataStore.removeAllData(modifiedSince: .distantPast) }
        for clear in stitchClears { await clear.value }
    }

    /// The press behind an async chrome request. NSApp.currentEvent may have advanced by the time the
    /// IPC call is processed, so the last mouse-down the overlay web view received stands in.
    var chromeLeftMouseEvent: NSEvent? {
        if let event = NSApp.currentEvent, event.type == .leftMouseDown || event.type == .leftMouseDragged { return event }
        return chromeView.lastMouseDownEvent
    }

    func startWindowDrag() {
        guard let window, let event = chromeLeftMouseEvent else { return }
        window.performDrag(with: event)
    }

    func handleSidebarOverlay(visible: Bool) {
        sidebarOverlayVisible = visible && !sidebarVisible
        syncTrafficLights(animated: !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion)
    }

    /// The sidebar's width as the window lets it be: it narrows before the content gets under `minimumContentWidth`.
    var fittedSidebarWidth: CGFloat {
        guard sidebarVisible, tabLayout.position.isVertical else { return 0 }
        if sidebarRail { return Self.sidebarRailWidth }
        let room = (window?.contentView?.bounds.width ?? .greatestFiniteMagnitude) - Self.contentInset * 2 - Self.minimumContentWidth
        return min(sidebarExpandedWidth, max(Self.sidebarWidthRange.lowerBound, room))
    }

    func applySidebarLayout(animated: Bool, syncTrafficLights: Bool = false) {
        let animated = animated && !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        sidebarWidth = fittedSidebarWidth
        sidePanel.fitToWindow()
        updateContentContainerFrame(animated: animated)
        if syncTrafficLights { self.syncTrafficLights(animated: animated) }
    }

    func applyTabLayout(_ layout: TabLayout, animated: Bool) {
        guard layout != tabLayout else { return }
        // Moving to an address in its own toolbar shows that toolbar, whatever was hidden before.
        if layout.canHideToolbar && !tabLayout.canHideToolbar && !toolbarVisible {
            toolbarVisible = true
            context.settingsStore?.toolbarVisible = true
            unsafe UserDefaults.lilo.set(true, forKey: "cachedToolbarVisible")
            bridgeRouter.send(event: "toolbarVisibilityChanged", data: ["visible": true])
        }
        tabLayout = layout
        applySidebarLayout(animated: animated, syncTrafficLights: true)
        bridgeRouter.send(event: "tabLayoutChanged", data: ["position": layout.position.rawValue, "address": layout.address.rawValue])
    }

    /// The setting is app-wide: every window moves, and the next launch paints the new layout first.
    func applyStoredTabLayoutEverywhere() {
        guard let layout = context.settingsStore?.tabLayout else { return }
        layout.cache()
        context.windows.windows.forEach { $0.applyTabLayout(layout, animated: true) }
    }

    func setTabPosition(_ position: TabPosition) {
        context.settingsStore?.set("tabPosition", value: position.rawValue)
        applyStoredTabLayoutEverywhere()
    }

    func updateSidebarWidth(_ width: CGFloat) {
        sidebarExpandedWidth = width.clamped(to: Self.sidebarWidthRange)
        // The folded rail's edge holds still whatever width it unfolds to: only a change of the
        // fitted width relayouts, so the width a fold remembers cannot cut its slide short.
        if fittedSidebarWidth != sidebarWidth {
            applySidebarLayout(animated: false)
        }

        // Persist only after the drag comes to rest (~500ms trailing) to avoid a synchronous
        // SQLite INSERT OR REPLACE + UserDefaults write on every rAF frame during live resize.
        pendingSidebarWidthPersistWork?.cancel()
        let work = DispatchWorkItem { [weak self] in
            guard let self else { return }
            context.settingsStore?.sidebarWidth = sidebarExpandedWidth
            unsafe UserDefaults.lilo.set(Double(sidebarExpandedWidth), forKey: "cachedSidebarWidth")
        }
        pendingSidebarWidthPersistWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.5, execute: work)
    }

    /// Folding to the rail or out of it moves the page edge with it; the lights stay over it.
    func setSidebarRail(_ rail: Bool) {
        guard rail != sidebarRail else { return }
        sidebarRail = rail
        context.settingsStore?.sidebarRail = rail
        unsafe UserDefaults.lilo.set(rail, forKey: "cachedSidebarRail")
        applySidebarLayout(animated: true, syncTrafficLights: true)
    }

    func setSidebarCollapseLocked(_ locked: Bool) {
        guard locked != sidebarCollapseLocked else { return }
        sidebarCollapseLocked = locked

        // A panel shows a hidden sidebar only while it is open: the choice stays unpersisted and is restored on close.
        guard locked ? !sidebarVisible : sidebarRevealedByLock else { return }
        sidebarRevealedByLock = locked
        sidebarVisible = locked
        sidebarOverlayVisible = false
        applySidebarLayout(animated: true, syncTrafficLights: true)
        bridgeRouter.send(event: "sidebarVisibilityChanged", data: ["visible": locked, "width": sidebarExpandedWidth])
    }

    func toggleToolbar() {
        guard tabLayout.canHideToolbar else { return }

        toolbarVisible.toggle()
        context.settingsStore?.toolbarVisible = toolbarVisible
        unsafe UserDefaults.lilo.set(toolbarVisible, forKey: "cachedToolbarVisible")
        applySidebarLayout(animated: true, syncTrafficLights: true)

        bridgeRouter.send(event: "toolbarVisibilityChanged", data: ["visible": toolbarVisible])
    }

    func toggleSidebar() {
        guard !sidebarCollapseLocked else { return }

        sidebarVisible.toggle()
        sidebarOverlayVisible = false
        context.settingsStore?.sidebarVisible = sidebarVisible
        unsafe UserDefaults.lilo.set(sidebarVisible, forKey: "cachedSidebarVisible")
        applySidebarLayout(animated: true, syncTrafficLights: true)

        bridgeRouter.send(event: "sidebarVisibilityChanged", data: ["visible": sidebarVisible, "width": sidebarExpandedWidth])
    }

    /// A floating overlay covers the lights' top-left corner only when it comes from the left or the top.
    func areTrafficLightsVisible() -> Bool {
        let overlayCoversLights = sidebarOverlayVisible && (tabLayout.position == .left || tabLayout.position == .top)
        let toolbarHoldsLights = tabLayout.canHideToolbar && toolbarVisible
        let sidebarHoldsLights = sidebarVisible
        return window?.styleMask.contains(.fullScreen) != true && (sidebarHoldsLights || overlayCoversLights || toolbarHoldsLights)
    }

    func showActiveTabSecurityInfo() {
        guard let window,
              window.attachedSheet == nil,
              let activeTab = tabManager.activeTab,
              activeTab.url?.scheme?.lowercased() == "https",
              let engineTab = tabManager.activeEngineTab,
              let trust = engineTab.wkWebView.serverTrust,
              let panel = SFCertificatePanel.shared() else {
            NSSound.beep()
            return
        }

        unsafe panel.beginSheet(
            for: window,
            modalDelegate: nil,
            didEnd: nil,
            contextInfo: nil,
            trust: trust,
            showGroup: true
        )
    }

    /// How far in from the window's left edge the lights sit over the sidebar, in every layout.
    static let trafficLightsInset: CGFloat = 15

    /// Shows the traffic lights with the sidebar, and hides them when it is collapsed.
    func syncTrafficLights(animated: Bool) {
        let visible = areTrafficLightsVisible()
        // Skip the bridge send when the visibility hasn't changed (common during live resize).
        if lastSentTrafficLightsVisible != visible {
            lastSentTrafficLightsVisible = visible
            bridgeRouter.send(event: "windowChromeStateChanged", data: ["trafficLightsVisible": visible])
        }
        guard let window else { return }
        placeTrafficLights()
        trafficLightAnimator.sync(
            window: window,
            visible: visible,
            animated: animated,
            duration: WindowFrameView.toggleDuration
        )
    }

    /// Over the sidebar the lights line up with its content, 10pt in. The default layout's address bar comes
    /// up under them, in a 44pt header: there they sit as far from the top as from the left, 15pt.
    func placeTrafficLights() {
        guard let window else { return }
        let overlayCoversLights = sidebarOverlayVisible && (tabLayout.position == .left || tabLayout.position == .top)
        // The folded rail holds them as the sidebar does, centered over its column.
        let overSidebar = !window.styleMask.contains(.fullScreen) && ((tabLayout.position == .left && sidebarVisible) || overlayCoversLights)
        let compactBar = !window.styleMask.contains(.fullScreen) && sidebarVisible && hasCompactPageToolbar
        let corner = (overSidebar && tabLayout.shown(toolbarVisible: toolbarVisible) == .default) || compactBar
        let inset: CGFloat? = overSidebar || compactBar ? Self.trafficLightsInset : nil
        trafficLightAnimator.place(window: window, inset: inset, square: corner)
    }

    func sendInitialState() {
        hasDispatchedChromeInitialState = true
        let data = makeChromeInitialState()
        chromeSyncedSpaceIds = tabManager.currentSpaceId.map { [$0] } ?? []
        sentTabPatches = [:]
        sentExtensionRows = [:]
        sentExtensionRowsSpaceId = tabManager.currentSpaceId
        context.forgetFavicons(window: faviconWindow)
        // A reloaded chrome starts with no system screen open, and reports one only when it opens.
        pageShellOpen = false
        // A reloaded chrome has lost its capture cards: nothing can open their captures any more.
        copiedCaptures.keys.forEach(ChromeUIResources.discardScreenshot)
        copiedCaptures = [:]
        for row in data["extensions"] as? [[String: Any]] ?? [] {
            if let id = row["id"] as? String { sentExtensionRows[id] = row }
        }

        StartupMetrics.mark("chromeInitialStateSent")
        // In the same batch as the state, ahead of it: the first frame with tabs already follows the stored settings.
        if let settingsStore = context.settingsStore { bridgeRouter.send(event: "settingsLoaded", data: ["settings": settingsStore.allSettings()]) }
        StartupMetrics.mark("chromeInitialStateSettingsPosted")
        // One message: the sidebar goes in as lilo-core wrote it, each tab with its runtime fields, beside the others.
        let overlay = tabManager.runtimeOverlay
        var runtime: [String: Any] = [:]
        for id in overlay.tabIds {
            let fields = overlay.applied(to: Tab(id: id)).snapshotData(excluding: TabBridgeField.durable)
            if !fields.isEmpty { runtime[id.uuidString] = fields }
        }
        let sidebar = tabManager.currentSpaceId.flatMap { spaceId in
            try? context.browserState.core(spaceId)?.handle(
                "tabs.initialState", ["space": spaceId.uuidString, "window": coreWindowNumber, "runtime": runtime]
            )
        } ?? Data(#""activeTabId":"","tabs":[],"folders":[],"treeItems":[]"#.utf8)
        StartupMetrics.mark("chromeInitialStateSidebarRead")
        var json = (try? JSONSerialization.data(withJSONObject: data.merging(["event": "initialState"]) { $1 })) ?? Data(#"{"event":"initialState"}"#.utf8)
        json.removeLast()
        json.append(UInt8(ascii: ","))
        json.append(sidebar)
        json.append(UInt8(ascii: "}"))
        bridgeRouter.send(json: json)
        StartupMetrics.mark("chromeInitialStatePosted")
        sendShortcutKeys()
        if (NSApp.delegate as? AppDelegate)?.readyUpdate != nil { sendUpdateReady() }
        if context.meetings?.current != nil { sendMeeting() }
        // A reloaded chrome starts blank: it needs the split panes and the placeholder again.
        splitPanes.sentPaneFrames = [:]
        splitPanes.applyFrames(animatesFocus: false)
        if let placeholderTabId {
            let folder = tabManager.tab(for: placeholderTabId).flatMap { tabManager.protectingFolder(of: $0) }
            showContentPlaceholder(for: placeholderTabId, lockedFolderId: folder?.isLocked == true ? folder?.id : nil)
        }
        // The active tab's web view waits for the chrome to apply this state (its initialStateApplied
        // message): the chrome's load and first frames need this thread, which building that view holds.
        // A chrome that never reports back (failed bundle) still gets its tab here.
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [weak self] in self?.restoreExtensionsThenActiveTab() }
        // A terminal has no URL either, but it is not a new tab waiting for one. The onboarding opens
        // the bar itself when it ends: shown now, it would stack over the onboarding.
        if context.settingsStore?.shouldShowOnboarding == false, tabManager.activeTab.map({ $0.url == nil && $0.kind == .web }) ?? false {
            bridgeRouter.send(event: "openCommandBar", data: ["newTab": true])
        }
        // A reloaded chrome lost its prompts: permissions ship again, and pickers close so their page can ask again.
        for request in pendingPermissionRequests {
            bridgeRouter.send(event: "permissionRequest", data: [
                "requestId": request.id.uuidString, "tabId": request.tabId.uuidString, "type": request.type, "origin": request.origin
            ])
        }
        for requestId in pendingTabSharePickerRequests.keys { dismissTabSharePicker(requestId: requestId) }
    }

    func handleChromeReady() {
        whatsNewUIReady = false
        didReceiveChromeReady = true
        dispatchChromeInitialStateIfPossible()
    }

    func handleChromeVisualReady(occurredAt epochMilliseconds: Double?) {
        StartupMetrics.mark("chromeVisualReady", occurredAt: epochMilliseconds)
        if !didChromeVisualReady {
            didChromeVisualReady = true
            restoreExtensionsThenActiveTab()
            if let first = launchArchived.first {
                bridgeRouter.send(event: "tabClosedUndoable", data: [
                    "title": first.title, "count": launchArchived.count, "archivedIds": launchArchived.map(\.id.uuidString)
                ])
                launchArchived = []
            }
        }
        // Launch benchmark (scripts/bench_startup.sh): dump the marks once the late ones have landed, then quit.
        let environment = ProcessInfo.processInfo.environment
        guard let path = environment["LILO_STARTUP_BENCH_OUT"], !path.isEmpty else { return }
        let linger = environment["LILO_STARTUP_BENCH_LINGER"].flatMap(Double.init) ?? 0.5
        DispatchQueue.main.asyncAfter(deadline: .now() + linger) {
            if let data = try? JSONSerialization.data(withJSONObject: StartupMetrics.bridgeSnapshot()) {
                try? data.write(to: URL(fileURLWithPath: path))
            }
            NSApp.terminate(nil)
        }
    }

    func enqueuePermissionRequest(tabId: UUID, type: String, origin: String, completion: @escaping (Bool) -> Void) {
        let id = UUID()
        let timeoutWork = DispatchWorkItem { [weak self] in
            MainActor.assumeIsolated {
                // A released window took its queue along: WebKit still needs its answer.
                guard let self else { return completion(false) }
                self.finishPermissionRequest(id: id, granted: false, answeredByUser: false)
            }
        }
        pendingPermissionRequests.append(PendingPermissionRequest(
            id: id, tabId: tabId, type: type, origin: origin,
            completion: completion, timeoutWork: timeoutWork
        ))
        DispatchQueue.main.asyncAfter(deadline: .now() + permissionRequestTimeout, execute: timeoutWork)
        // The chrome UI anchors the prompt to its tab and only renders it while that tab is on
        // screen, so every request ships right away instead of waiting for its turn at the front.
        bridgeRouter.send(event: "permissionRequest", data: [
            "requestId": id.uuidString, "tabId": tabId.uuidString, "type": type, "origin": origin
        ])
    }

    /// The chrome UI names the request it is showing: it can belong to any tab, not just the front.
    /// `remember` false is a dismissal: denied for now, no decision stored, so the site may ask again.
    func resolvePermissionRequest(requestId: UUID, granted: Bool, remember: Bool = true) {
        finishPermissionRequest(id: requestId, granted: granted, answeredByUser: remember)
    }

    /// A closing tab can never receive its answer; deny so the WebKit handlers are still invoked.
    func denyPermissionRequests(forTab tabId: UUID) {
        for request in pendingPermissionRequests.filter({ $0.tabId == tabId }) {
            finishPermissionRequest(id: request.id, granted: false, answeredByUser: false)
        }
    }

    /// A main-frame commit on another origin leaves the requesting page gone; its prompts are
    /// denied without storing a decision.
    func denyPermissionRequests(forTab tabId: UUID, notFromOrigin origin: String) {
        for request in pendingPermissionRequests.filter({ $0.tabId == tabId && $0.origin != origin }) {
            finishPermissionRequest(id: request.id, granted: false, answeredByUser: false)
        }
    }

    /// Sole exit point for a queued request: removal precedes the completion call, so every WebKit
    /// handler runs exactly once and a late resolve for an already-finished id is a no-op.
    private func finishPermissionRequest(id: UUID, granted: Bool, answeredByUser: Bool) {
        guard let index = pendingPermissionRequests.firstIndex(where: { $0.id == id }) else { return }
        let request = pendingPermissionRequests.remove(at: index)
        request.timeoutWork.cancel()
        request.completion(granted)
        if answeredByUser {
            rememberPermission(origin: request.origin, type: request.type, granted: granted, tabId: request.tabId)
        } else if !answeredByUser {
            // Tab close or timeout: retract the prompt, nothing can answer it now.
            bridgeRouter.send(event: "permissionRequestClosed", data: ["requestId": id.uuidString])
        }
    }

    /// Where links from other apps and new Little windows go: the shown Space, or the last non-private
    /// one this window showed, as a private Space's pages leave with it.
    var externalLinkSpaceId: UUID? {
        guard let current = tabManager.currentSpaceId, let spaces = context.spaceManager?.spaces,
              spaces.first(where: { $0.id == current })?.isPrivate == true else { return tabManager.currentSpaceId }
        let shared = spaces.filter { !$0.isPrivate }
        return recentSpaceIds.first { id in shared.contains { $0.id == id } } ?? shared.first?.id ?? current
    }

    func openExternalURL(_ url: URL) {
        guard let scheme = url.scheme?.lowercased(), scheme == "http" || scheme == "https" || scheme == "file" else { return }
        let destination = didCompleteSessionRestore
            ? context.settingsStore?.externalLinkDestination(for: url) { [context] in context.spaceManager?.space(with: $0) != nil } ?? .currentSpace
            : .currentSpace
        // Without Stitch the link opens as a tab, whose page shows the engine's error.
        if destination == .littleWindow, openLittleWindow(url: url) != nil {
            NSApp.activate(ignoringOtherApps: true)
            return
        }
        showWindow(nil)
        window?.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        guard didCompleteSessionRestore else {
            pendingExternalURLs.append(url)
            return
        }
        let spaceId = if case .space(let id) = destination { id } else { externalLinkSpaceId }
        if let spaceId, spaceId != tabManager.currentSpaceId { switchToSpace(spaceId) }
        bridgeRouter.send(event: "closeCommandBarAfterNavigation")
        if tabManager.activeTab?.url == nil, let engine = tabManager.activeEngineTab {
            engine.loadURL(url)
            return
        }
        createTabStateFirst(url: url)
    }

    func flushPendingExternalURLs() {
        guard didCompleteSessionRestore, !pendingExternalURLs.isEmpty else { return }
        let urls = pendingExternalURLs
        pendingExternalURLs.removeAll()
        urls.forEach { openExternalURL($0) }
    }
}
