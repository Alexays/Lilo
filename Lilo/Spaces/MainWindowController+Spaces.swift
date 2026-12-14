// Space create, delete, move and switch, and the space delegate.

import AppKit
import os
import WebKit

// MARK: - Spaces

extension MainWindowController {
    /// The chrome's space actions, which the app store runs as posted.
    static let spaceActions: Set<String> = ["createSpace", "updateSpace", "moveSpace", "deleteSpace"]

    /// Hands a space action to the app store as the chrome posted it; what needs a profile or a window runs here. A new
    /// profile the editor asks for is created with the space that uses it.
    func receiveSpaceAction(_ action: String, _ json: Data) {
        guard let spaceManager = context.spaceManager else { return }
        let payload = (try? JSONSerialization.jsonObject(with: json) as? [String: Any])?["payload"] as? [String: Any] ?? [:]
        let id = (payload["id"] as? String).flatMap(UUID.init(uuidString:))
        let profileId = { [self] in createRequestedProfile(payload) ?? (payload["profileId"] as? String).flatMap(UUID.init(uuidString:)) }
        do {
            switch action {
            case "createSpace":
                let manager = context.profileManager
                guard let profileId = profileId() ?? manager?.activeProfileId ?? manager?.defaultProfile?.id ?? manager?.profiles.first?.id
                else { return }
                switchToSpace(try spaceManager.createSpace(json, profileId: profileId).id)
            case "deleteSpace":
                if let id { try deleteSpace(id: id, message: json) }
            case "moveSpace":
                StartupMetrics.trace("space-dnd", "stage=bridgeMoveSpaceReceived order=\(StartupMetrics.spaceOrderDescription(spaceManager.spaces))")
                try spaceManager.moveSpace(json)
            case "updateSpace":
                // An Agents space keeps its profile: each agent switches its own, moving every agent's tabs would switch them all.
                guard let id, let space = spaceManager.space(with: id) else { return }
                if context.settingsStore?.agentsSpaceIds.contains(id) != true, let target = profileId(), target != space.profileId {
                    guard try moveSpaceToProfile(id: id, targetProfileId: target) else { return }
                }
                try spaceManager.updateSpace(json)
            default:
                break
            }
        } catch {
            Self.logger.error("\(action, privacy: .public) failed: \(error.localizedDescription, privacy: .public)")
        }
    }

    private func createRequestedProfile(_ payload: [String: Any]) -> UUID? {
        guard let name = (payload["newProfileName"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines), !name.isEmpty,
              let profileManager = context.profileManager else { return nil }
        do {
            return try profileManager.createProfile(name: name, color: payload["newProfileColor"] as? String).id
        } catch {
            Self.logger.error("Failed to create profile for space: \(String(describing: error), privacy: .public)")
            return nil
        }
    }

    /// Moves the space and its sidebar to another profile; false when it cannot go, a private space.
    @discardableResult
    func moveSpaceToProfile(id spaceId: UUID, targetProfileId: UUID) throws -> Bool {
        guard let spaceManager = context.spaceManager, let sourceSpace = spaceManager.space(with: spaceId) else { return false }
        guard sourceSpace.profileId != targetProfileId else { return true }

        // Moving a private space to another profile would turn it into a persistent one.
        guard !sourceSpace.isPrivate else {
            bridgeRouter.send(event: "spaceUpdated", data: sourceSpace.bridgeData)
            return false
        }

        let sourceProfileId = sourceSpace.profileId
        let wasCurrentSpace = tabManager.currentSpaceId == spaceId
        let currentActiveTabId = tabManager.activeOpenTabId
        // Into the target profile BEFORE any source-side removal: if this fails the space is untouched.
        do {
            try moveSidebarInCore(of: sourceSpace, to: targetProfileId)
        } catch {
            Self.logger.error("move space \(spaceId.uuidString, privacy: .public) to profile \(targetProfileId.uuidString, privacy: .public) failed: \(error.localizedDescription, privacy: .public)")
            // Resync the chrome so any optimistic move in the UI snaps back to the source profile.
            bridgeRouter.send(event: "spaceUpdated", data: sourceSpace.bridgeData)
            throw error
        }
        context.browserState.removeSpace(id: spaceId, discardEngine: context.discardEngine, discardTabAdapter: context.discardTabAdapter)
        context.profileContexts.existingContext(for: sourceProfileId)?.extensions.notifySpaceRemoved(spaceId)

        try spaceManager.setProfile(id: spaceId, profileId: targetProfileId)

        if wasCurrentSpace,
           let movedSpace = spaceManager.space(with: spaceId) {
            try activateProfileContext(for: movedSpace)
            showInCore(spaceId)
            let restoredTabs = context.browserState.tabs(inSpace: spaceId)
            let restoredActiveTabId = restorableActiveTabId(
                preferred: currentActiveTabId,
                in: restoredTabs
            )
            tabManager.restoreVisibleRuntime(restoredTabs, activeTabId: restoredActiveTabId)
            context.browserState.retainLiveHost(tabManager.engineHost, for: spaceId)
            clearContentViewIfNoActiveTab()
            saveSpaceSelection(movedSpace)
            syncActiveBrowserState()
            emitSpaceBrowserChange(spaceId: spaceId, profileId: targetProfileId)
        }
        // Every other window showing the space was left with its torn-down runtime: it enters it again
        // under the new profile, adopting this window's runtime when there is one.
        for window in context.windows.windows(showing: spaceId) where window !== self {
            window.tabManager.detachSharedRuntime()
            window.tabManager.currentSpaceId = nil
            window.updateDisplayedTabs([])
            window.switchToSpace(spaceId)
        }
        return true
    }

    /// Copies the space's sidebar into the target profile's lilo-core, then drops it from the source's: each root node is
    /// adopted by its id, so a failure before the drop repeats cleanly.
    private func moveSidebarInCore(of space: Space, to profileId: UUID) throws {
        guard let source = context.browserState.core(space.id) else { return }
        let target = try context.profileContexts.context(for: profileId).history
        try target.tabs("spaces.put", space.coreProps)
        for item in source.children(of: nil, inSpace: space.id) {
            let node = try JSONSerialization.jsonObject(with: source.handle("tabs.subtree", ["id": item.itemId.uuidString]))
            try target.tabs("tabs.adopt", ["space": space.id.uuidString, "node": node, "section": item.section.rawValue,
                                           "allowsPinned": true, "keepsBookmark": true])
        }
        try source.tabs("spaces.remove", ["id": space.id.uuidString])
    }

    func createSpace(
        name: String,
        icon: String,
        color: String,
        colorMode: String = Space.fixedColorMode,
        material: String = Space.solidMaterial,
        isPrivate: Bool,
        targetProfileId: UUID?
    ) throws {
        let profileId = targetProfileId
            ?? context.profileManager?.activeProfileId
            ?? context.profileManager?.defaultProfile?.id
            ?? context.profileManager?.profiles.first?.id

        guard let profileId, let spaceManager = context.spaceManager else { return }

        func trimmed(_ s: String, fallback: String) -> String {
            let t = s.trimmingCharacters(in: .whitespacesAndNewlines); return t.isEmpty ? fallback : t
        }
        let resolvedName = trimmed(name, fallback: "New Space")
        let resolvedIcon = trimmed(icon, fallback: "🌐")
        let resolvedColor = trimmed(color, fallback: "#5865f2")

        let newSpace = try spaceManager.createSpace(
            name: resolvedName,
            icon: resolvedIcon,
            color: resolvedColor,
            colorMode: colorMode,
            material: material,
            profileId: profileId,
            isPrivate: isPrivate
        )

        switchToSpace(newSpace.id)
    }

    /// `message` is the chrome's `deleteSpace` as posted, when it asked.
    func deleteSpace(id: UUID, message: Data? = nil) throws {
        guard let spaceManager = context.spaceManager, let space = spaceManager.space(with: id) else { return }
        // The window has no empty state, so the last space is never deleted.
        guard spaceManager.spaces.count > 1 else {
            Self.logger.warning("refused to delete the last space \(id.uuidString, privacy: .public)")
            return
        }

        let sourceProfileId = space.profileId
        context.browserState.removeSpace(id: id, discardEngine: context.discardEngine, discardTabAdapter: context.discardTabAdapter)
        context.profileContexts.existingContext(for: sourceProfileId)?.extensions.notifySpaceRemoved(id)
        tabManager.terminalHost.prune { tabId in tabManager.tab(for: tabId).map { !$0.isClosed } ?? false }
        tabManager.changesHost.prune { tabId in tabManager.tab(for: tabId).map { !$0.isClosed } ?? false }
        if let message { try spaceManager.deleteSpace(message) } else { try spaceManager.deleteSpace(id: id) }
        InteractionStateCodec.archives.withLockUnchecked { $0[id] = nil }
        // A write queued before the delete would archive the space again: clear once more behind it.
        context.profileContexts.existingContext(for: sourceProfileId)?.history.afterQueuedWrites {
            InteractionStateCodec.archives.withLockUnchecked { $0[id] = nil }
        }
    }

    func requestSpaceSwitch(id: UUID, transitionId: String? = nil) {
        StartupMetrics.trace(
            "swipe-native",
            "stage=requestSpaceSwitch target=\(id.uuidString) transition=\(transitionId ?? "") current=\(context.spaceManager?.activeSpaceId?.uuidString ?? "")"
        )

        // Targets this window: every other window keeps the space it shows.
        switchToSpace(id, transitionId: transitionId)
    }

    /// Readies the active tab of the Space a slide brings in, so the switch halfway shows a drawn page: a Stitch tab
    /// wakes and draws its frame, a WebKit tab's view paints under the shown content. Nil lets the last one go.
    func prepareSpaceSwitch(to spaceId: UUID?) {
        releasePreparedSpaceTab()
        // A Space another window shows keeps its views there.
        guard let spaceId, spaceId != tabManager.currentSpaceId, context.browserState.liveHost(for: spaceId) == nil,
              let snapshot = context.browserState.space(id: spaceId),
              let tabId = activeTabBySpace[spaceId] ?? context.browserState.lastActiveTabId(inSpace: spaceId) else { return }
        if let view = tabManager.stitchTabs.view(for: tabId) {
            if view.prepareEmbed(in: chromeView) { preparedSpaceTab = (tabId, view) }
        } else if let engine = snapshot.engines[tabId], unsafe engine.view.superview == nil,
                  tabManager.activeStitchView?.embedder === chromeView || contentContainerView.subviews.contains(where: { !$0.isHidden }) {
            // Shown content covers it until the switch puts it on top.
            engine.fitView(in: contentContainerView.bounds)
            contentContainerView.addSubview(engine.view, positioned: .below, relativeTo: nil)
            preparedSpaceTab = (tabId, engine.view)
        }
    }

    /// Puts the readied tab back as its parked Space keeps it, unless the switch showed it.
    func releasePreparedSpaceTab() {
        guard let prepared = preparedSpaceTab else { return }
        preparedSpaceTab = nil
        if let view = prepared.view as? StitchTabView {
            if view.isPreparingEmbed { view.unembed(from: chromeView, as: "page") }
        } else if tabManager.engineTab(for: prepared.id) == nil, unsafe prepared.view.superview === contentContainerView {
            prepared.view.removeFromSuperview()
        }
    }

    func canCarryTabEngineBetweenSpaces(from sourceSpace: Space, to targetSpace: Space) -> Bool {
        !sourceSpace.isPrivate && !targetSpace.isPrivate && sourceSpace.profileId == targetSpace.profileId
    }

    /// Decides what happens to a detached tab's engine when it crosses spaces: carry it when the
    /// spaces share a (non-private) profile, otherwise discard the engine and keep its interaction state.
    private func resolveTabTransfer(
        engine detachedEngine: WKWebViewTab?,
        from sourceSpace: Space,
        to targetSpace: Space
    ) -> (engine: WKWebViewTab?, interactionState: Any?) {
        if canCarryTabEngineBetweenSpaces(from: sourceSpace, to: targetSpace) {
            return (detachedEngine, nil)
        } else if let engine = detachedEngine {
            return (nil, context.discardEngine(engine))
        } else {
            return (nil, nil)
        }
    }

    func moveToSpace(_ kind: TabTreeItem.Kind, id: UUID, targetSpaceId: UUID) throws {
        guard let spaceManager = context.spaceManager,
              let sourceSpaceId = tabManager.currentSpaceId,
              let sourceSpace = spaceManager.space(with: sourceSpaceId),
              let targetSpace = spaceManager.space(with: targetSpaceId) else {
            return
        }

        guard sourceSpaceId != targetSpaceId else { return }
        // A bookmark keeps its place in a private Space, so it would be lost when that Space closes.
        if kind == .tab, targetSpace.isPrivate, tabManager.tab(for: id)?.isBookmarked == true { return }

        syncActiveBrowserState()
        let tabIds: [UUID]
        switch kind {
        case .tab:
            tabIds = [id]
        case .folder:
            guard let rows = context.browserState.core(sourceSpaceId)?.tabs(inFolder: id, inSpace: sourceSpaceId) else { return }
            tabIds = rows.compactMap { ($0["id"] as? String).flatMap(UUID.init(uuidString:)) }
        }

        // A tab keeps its extension identity into a space of its profile and privacy that is already a window to extensions,
        // and moves there (tabs.onDetached and onAttached); otherwise it closes, and opens again once that space is shown.
        let registry = tabManager.extensionRegistry
        let sourceWindow = tabManager.windowAdapter
        let targetWindow = sourceSpace.profileId == targetSpace.profileId && sourceSpace.isPrivate == targetSpace.isPrivate
            ? registry?.windowAdapters.first { $0.spaceId == targetSpaceId } : nil
        var transfers: [UUID: (engine: WKWebViewTab?, interactionState: Any?, restoringStartedAt: Date?, adapter: TabExtensionAdapter?, index: Int)] = [:]
        for tabId in tabIds {
            let restoringStartedAt = context.browserState.space(id: sourceSpaceId)?.restoringTabIds[tabId]
            let index = tabManager.tabAdapter(for: tabId).flatMap { sourceWindow?.index(of: $0) } ?? 0
            guard let detached = tabManager.detachTabForTransfer(id: tabId) else {
                // A folder still moves its other tabs; a lone tab that cannot detach moves nothing.
                if kind == .tab { return }
                continue
            }
            // A page belongs to its profile's or private space's session: crossing to another ends it.
            if !canCarryTabEngineBetweenSpaces(from: sourceSpace, to: targetSpace) { context.stitchTabs.forget(tabId) }
            let adapter = tabManager.engineHost.removeTabAdapter(for: tabId)
            if targetWindow == nil, let adapter { registry?.controller.didCloseTab(adapter, windowIsClosing: false) }
            let transfer = resolveTabTransfer(engine: detached.engine, from: sourceSpace, to: targetSpace)
            // Only a carried engine keeps its runtime state; a discarded one's is stale.
            if transfer.engine == nil { tabManager.runtimeOverlay.discardRuntimeState(for: tabId) }
            transfers[tabId] = (
                engine: transfer.engine,
                interactionState: transfer.interactionState,
                restoringStartedAt: transfer.engine == nil ? nil : restoringStartedAt,
                adapter: targetWindow == nil ? nil : adapter,
                index: index
            )
        }

        let allowsPinnedTabs = !targetSpace.isPrivate
        let changes = try context.browserState.mutate(kind == .tab
            ? .moveTabToSpace(tabId: id, sourceSpaceId: sourceSpaceId, targetSpaceId: targetSpaceId, allowsPinnedTabs: allowsPinnedTabs)
            : .moveFolderToSpace(folderId: id, sourceSpaceId: sourceSpaceId, targetSpaceId: targetSpaceId, allowsPinnedTabs: allowsPinnedTabs),
            window: coreWindowNumber)
        for (tabId, transfer) in transfers {
            context.browserState.transferTabRuntime(
                tabId: tabId,
                sourceSpaceId: sourceSpaceId,
                targetSpaceId: targetSpaceId,
                engine: transfer.engine,
                interactionState: transfer.interactionState,
                restoringStartedAt: transfer.restoringStartedAt,
                tabAdapter: transfer.adapter
            )
        }
        if let targetWindow, let sourceWindow {
            for (tabId, transfer) in transfers {
                guard let adapter = transfer.adapter else { continue }
                adapter.engineTab = transfer.engine
                adapter.extensionWindow = targetWindow
                targetWindow.add(tab: adapter)
                // A space another window shows looks its tabs up in that window's runtime.
                context.browserState.liveHost(for: targetSpaceId)?.setTabAdapter(adapter, for: tabId)
                registry?.controller.didMoveTab(adapter, from: transfer.index, in: sourceWindow)
            }
        }

        applyTabChanges(changes.changes)
        context.agentControl.refreshControlledTabs()
        clearContentViewIfNoActiveTab()
    }
}

// MARK: - Space and profile changes

// Relayed by the window registry, which is the single SpaceManager and ProfileManager delegate.
extension MainWindowController {
    func spaceWasCreated(_ space: Space) {
        bridgeRouter.send(event: "spaceCreated", data: space.bridgeData)
    }

    /// Leaves a deleted space this window shows; its tabs are gone, so nothing is parked.
    func spaceWasDeleted(_ space: Space, by manager: SpaceManager) {
        // Pages outside the tabs go with their space, its session with them.
        for little in littleWindows.values where little.spaceId == space.id { little.window.close() }
        if tabManager.currentSpaceId == space.id {
            pagePopups.values.forEach { $0.close(animated: false) }
            tabManager.preloadTopHit(nil)
            for tab in tabManager.discardRuntime(inSpace: space.id) { denyPermissionRequests(forTab: tab.id) }
            tabManager.detachSharedRuntime()
            tabManager.currentSpaceId = nil
            updateDisplayedTabs([])
        }
        bridgeRouter.send(event: "spaceDeleted", data: ["id": space.id.uuidString, "activeSpaceId": tabManager.currentSpaceId?.uuidString ?? "", "spaces": manager.spaces.map(\.bridgeData)])
    }

    func spaceWasUpdated(_ space: Space) {
        bridgeRouter.send(event: "spaceUpdated", data: space.bridgeData)
    }

    func spacesWereReordered(_ spaces: [Space]) {
        bridgeRouter.send(event: "spacesReordered", data: ["spaces": spaces.map(\.bridgeData)])
    }

    /// Takes this window off `oldSpaceId`: the last window to leave parks its runtime into the store,
    /// any other one only lets go of it.
    func leaveSpace(_ oldSpaceId: UUID, previousActiveTabId: UUID?, nextSpaceId: UUID?) {
        guard context.spaceManager != nil else { return }
        endTabGlance(notify: true)
        // A peek and the preload belong to the space shown: they leave with it.
        pagePopups.values.forEach { $0.close(animated: false) }
        tabManager.preloadTopHit(nil)
        activeTabBySpace[oldSpaceId] = previousActiveTabId
        if !context.browserState.releaseLiveHost(for: oldSpaceId) {
            // Another window still shows the leaving space: its runtime stays live there, and the
            // page events and extension tabs this window held go to that window.
            // The engine maps alone: materializing the space's tabs would be wasted here.
            let runtime = tabManager.engineHost.snapshot(tabs: [], activeTabId: nil)
            let heir = context.windows.windows(showing: oldSpaceId).first { $0 !== self }
            for engine in runtime.engines.values {
                if engine.view.isDescendant(of: contentContainerView) { engine.view.removeFromSuperview() }
                if let heir, engine.delegate === self {
                    engine.delegate = heir
                    engine.tabManager = heir.tabManager
                }
            }
            // The space stays one window to extensions, now the heir's.
            if let heir, let spaceWindow = tabManager.windowAdapter, spaceWindow === heir.tabManager.windowAdapter {
                spaceWindow.nsWindow = heir.window
                spaceWindow.tabManager = heir.tabManager
                for adapter in runtime.tabAdapters.values { adapter.tabManager = heir.tabManager }
            }
            updateDisplayedTabs([])
            tabManager.detachSharedRuntime()
        } else {
            // Resolved before parking (which empties the live runtime), popped out after it (which
            // detaches every engine view, panel included). A space switch never reaches the
            // tab-switch path, since a parked engine is no longer in the content view.
            let leavingEngine = previousActiveTabId.flatMap { tabManager.engineTab(for: $0) }
            let inactiveRuntime = tabManager.parkCurrentSpaceRuntimeForSwitch()
            if let leavingEngine {
                leavingEngine.dismissFind()
                popOutBackgroundedTab(leavingEngine)
            }
            // A closing window hands its parked engines to a live one: WebKit callbacks (permission
            // decisions) must not reach a released delegate before the space is shown again.
            if nextSpaceId == nil, let heir = context.windows.windows.first(where: { $0 !== self }) {
                for engine in inactiveRuntime.engines.values where engine.delegate === self {
                    engine.delegate = heir
                    engine.tabManager = heir.tabManager
                }
            }
            // Parking detached every engine view of the old space: re-adopt the ones that live
            // outside the content container (docked call, tab-share source) so they keep rendering.
            tabDock.reattachIfNeeded()
            reattachSharedTabViewIfNeeded()
            context.browserState.cacheInactiveSpaceRuntime(id: oldSpaceId, runtime: inactiveRuntime)
            context.hiddenSpaceLifecycle.scheduleTrim(excluding: nextSpaceId)
        }
    }

    /// A tab entering the window shows white until its page has a frame: the leaving page stays on top of it until then,
    /// as long as the engine can tell when. A view parked elsewhere meanwhile (a panel, the dock) or shown again stays.
    private func keepOnScreenUntilShownTabDraws(_ leavingView: NSView?) {
        guard let leavingView = leavingView as? WKWebView, unsafe leavingView.superview == nil, let shown = tabManager.activeTabId else { return }
        leavingView.frame = contentContainerView.bounds
        contentContainerView.addSubview(leavingView, positioned: .above, relativeTo: nil)
        let uncover = { @MainActor [weak self, weak leavingView] in
            guard let self, let leavingView, unsafe leavingView.superview === contentContainerView,
                  tabManager.engineTab(forWebView: leavingView) == nil else { return }
            leavingView.removeFromSuperview()
        }
        let waits = if let engine = tabManager.engineHost.engine(for: shown) {
            engine.afterNextFrame(uncover)
        } else {
            tabManager.stitchTabs.view(for: shown)?.afterNextFrame(uncover) ?? false
        }
        if !waits { uncover() }
    }

    /// `forSessionRestore` suppresses the ready event, selection/session persistence, and the
    /// profile-context reconfiguration the restore path already performed. It also postpones window
    /// chrome colors and restored-tab activation until the chrome has navigated.
    func switchToSpace(
        _ spaceId: UUID,
        transitionId: String? = nil,
        forSessionRestore: Bool = false
    ) {
        guard let spaceManager = context.spaceManager,
              let targetSpace = spaceManager.space(with: spaceId) else { return }

        let switchStart = DispatchTime.now().uptimeNanoseconds
        var laps = ChromeFrameTrace.isEnabled ? ChromeFrameTrace.Laps() : nil
        let signpost = PerfSignposts.energy.beginInterval("switchToSpace")
        defer {
            StartupMetrics.recordDurationSample("switchToSpace", startUptime: switchStart)
            PerfSignposts.energy.endInterval("switchToSpace", signpost)
            if ChromeFrameTrace.isEnabled { chromeView.frameTrace?.marks("a Space switch of \((DispatchTime.now().uptimeNanoseconds - switchStart) / 1000) us\(laps?.text ?? "")") }
        }

        isPerformingSpaceSwitch = true
        defer {
            isPerformingSpaceSwitch = false
            releasePreparedSpaceTab()
        }

        let previousSpaceId = tabManager.currentSpaceId
        let previousActiveTabId = tabManager.activeOpenTabId
        // A private space lists its own downloads, so entering or leaving one (a deleted space may have been one) replaces the list.
        let swapsDownloads = previousSpaceId != spaceId
            && (targetSpace.isPrivate || previousSpaceId.map { spaceManager.space(with: $0)?.isPrivate != false } == true)

        // Capture the leaving space's interaction states while its runtime is still live (we can only
        // read live engine state for the current space). The relaunch / re-entry path restores them.
        if let previousSpaceId, previousSpaceId != spaceId {
            persistInteractionStates(forSpace: previousSpaceId, debounced: true)
        }
        laps?.lap("interactionStates")

        StartupMetrics.trace("swipe-native",
            "stage=switchToSpaceStart target=\(spaceId.uuidString) transition=\(transitionId ?? "") previous=\(previousSpaceId?.uuidString ?? "") previousActiveTab=\(previousActiveTabId?.uuidString ?? "")")

        // Resolved before parking: a profile that cannot load leaves the current space untouched, and
        // activateProfileContext below then finds it cached.
        guard (try? context.profileContexts.context(for: targetSpace.profileId)) != nil else { return }
        laps?.lap("profileCheck")

        var leavingView: NSView?
        if let oldSpaceId = previousSpaceId, oldSpaceId != spaceId {
            leavingView = previousActiveTabId.flatMap { tabManager.engineTab(for: $0) }?.view
            leaveSpace(oldSpaceId, previousActiveTabId: previousActiveTabId, nextSpaceId: spaceId)
        }
        laps?.lap("leave")

        // Activated after parking, so the leaving space is saved through its own profile's persistence.
        guard (try? activateProfileContext(for: targetSpace)) != nil else { return }
        laps?.lap("activate")

        spaceManager.activeSpaceId = spaceId
        tabManager.currentSpaceId = spaceId
        if swapsDownloads {
            bridgeRouter.send(event: "downloadsSnapshot", data: DownloadBridgeHandler.snapshot(of: downloadStore, manager: context.downloadManager))
        }
        recentSpaceIds.removeAll { $0 == spaceId }
        recentSpaceIds.insert(spaceId, at: 0)
        // The frame takes the color the chrome reports for the space it shows: deriving it here too
        // could paint a different one the chrome then never corrects, its report being unchanged.
        if !forSessionRestore { saveSpaceSelection(targetSpace) }
        laps?.lap("selection")

        if previousSpaceId == spaceId, !tabManager.currentTabs.isEmpty {
            // Keep current tabs in memory when only the space metadata changed.
            _ = context.browserState.activateSpace(id: spaceId) { browserSnapshot(for: spaceId) }
            syncActiveBrowserState()
        } else if let sharedHost = context.browserState.liveHost(for: spaceId) {
            tabManager.adoptSharedRuntime(sharedHost, spaceId: spaceId)
            if previousSpaceId != spaceId { context.browserState.retainLiveHost(sharedHost, for: spaceId) }
            _ = context.browserState.activateSpace(id: spaceId) { restoredSpaceSnapshot(for: targetSpace) }
            let preferred = activeTabBySpace[spaceId] ?? context.browserState.lastActiveTabId(inSpace: spaceId)
            if let activeId = freeTab(preferring: preferred) ?? restorableActiveTabId(preferred: preferred, in: tabManager.currentTabs) {
                select(activeId, deferringActivation: forSessionRestore)
            }
            clearContentViewIfNoActiveTab()
            syncActiveBrowserState()
        } else {
            let snapshot = context.browserState.activateSpace(id: spaceId) {
                restoredSpaceSnapshot(for: targetSpace)
            }
            let restoredTabs = context.browserState.tabs(inSpace: spaceId)
            laps?.lap("snapshot")
            let restoredIds = Set(restoredTabs.map(\.id))
            let restoredEngines = snapshot.engines.filter { restoredIds.contains($0.key) }
            let restoredTabAdapters = snapshot.tabAdapters.filter { restoredIds.contains($0.key) }
            let restoredInteractionStates = snapshot.interactionStates.filter { restoredIds.contains($0.key) }
            let activeId = restorableActiveTabId(
                preferred: activeTabBySpace[spaceId] ?? context.browserState.lastActiveTabId(inSpace: spaceId),
                in: restoredTabs
            )

            if restoredTabs.isEmpty {
                tabManager.restoreVisibleRuntime([], engines: [:], activeTabId: nil)
            } else {
                tabManager.restoreVisibleRuntime(
                    restoredTabs,
                    engines: restoredEngines,
                    tabAdapters: restoredTabAdapters,
                    savedInteractionStates: restoredInteractionStates,
                    restoringTabIds: snapshot.restoringTabIds.filter { restoredEngines[$0.key] != nil },
                    activeTabId: activeId,
                    activateRestoredTab: !forSessionRestore
                )
            }
            laps?.lap("restore")
            if previousSpaceId != spaceId { context.browserState.retainLiveHost(tabManager.engineHost, for: spaceId) }
            // Parked engines may still point at the window that parked them, closed since.
            for engine in restoredEngines.values {
                engine.delegate = self
                engine.tabManager = tabManager
            }
            clearContentViewIfNoActiveTab()
            syncActiveBrowserState()
        }
        keepOnScreenUntilShownTabDraws(leavingView)

        laps?.lap("engines")
        if !forSessionRestore {
            emitSpaceBrowserChange(spaceId: spaceId, transitionId: transitionId, profileId: targetSpace.profileId)
            laps?.lap("emit")

            StartupMetrics.trace("swipe-native",
                "stage=browserStateChangedSent id=\(spaceId.uuidString) transition=\(transitionId ?? "") tabs=\(tabManager.currentTabs.count) activeTab=\(tabManager.activeOpenTabId?.uuidString ?? "")")

            laps?.lap("sessionSave")
            sendArchivedTabs()
            laps?.lap("archivedTabs")
            // Tabs left idle while their Space was away go once it is on screen.
            DispatchQueue.main.async { [weak context] in context?.archiveIdleTabs() }
        }
    }
}
