import Foundation

extension TabManager {
    func restoreVisibleRuntime(
        _ restoredTabs: [Tab],
        engines: [UUID: WKWebViewTab] = [:],
        tabAdapters: [UUID: TabExtensionAdapter] = [:],
        savedInteractionStates: [UUID: Any] = [:],
        restoringTabIds: [UUID: Date] = [:],
        activeTabId targetActiveTabId: UUID?,
        activateRestoredTab: Bool = true
    ) {
        let restoredTabIds = Set(restoredTabs.map(\.id))
        engineHost.replaceSavedInteractionStates(savedInteractionStates, validTabIds: restoredTabIds)
        replaceCurrentSpaceState(with: restoredTabs, engines: engines, tabAdapters: tabAdapters)
        engineHost.replaceRestoringTabIds(restoringTabIds)

        let resolvedActiveTabId: UUID?
        if let targetActiveTabId,
           currentTabs.contains(where: { $0.id == targetActiveTabId && !$0.isClosed }) {
            resolvedActiveTabId = targetActiveTabId
        } else {
            resolvedActiveTabId = openTabs.first?.id
        }

        guard let resolvedActiveTabId else { return }
        if activateRestoredTab {
            activateTabRuntime(id: resolvedActiveTabId)
        } else {
            activeTabId = resolvedActiveTabId
        }
    }

    private func replaceCurrentSpaceState(
        with tabs: [Tab],
        engines: [UUID: WKWebViewTab],
        tabAdapters: [UUID: TabExtensionAdapter]
    ) {
        let tabIds = Set(tabs.map(\.id))
        for tab in tabs {
            runtimeOverlay.setRuntimeState(from: tab)
        }

        let retainedRuntimeTabIds = currentSpaceId == nil ? tabIds : runtimeValidTabIds.union(tabIds)
        runtimeOverlay.retainRuntimeStates(validTabIds: retainedRuntimeTabIds)
        let replaced = engineHost.replaceEngines(engines, validTabIds: tabIds)
        retireAdapters(replaced.adapters)
        attachVisibleExtensionAdapters(for: tabs, ids: tabIds, tabAdapters: tabAdapters)
        activeTabId = nil
        for engine in replaced.engines { engineHost.teardown(engine) }
    }

    /// Retires the extension identity of adapters the engine host dropped; otherwise the controller keeps an "open" tab over a torn-down
    /// web view that `tabs(for:)` filters out but page-proxy lookups such as `getCurrentTab` still reach.
    private func retireAdapters(_ adapters: [TabExtensionAdapter]) {
        guard let registry = extensionRegistry else { return }
        for adapter in adapters {
            registry.controller.didCloseTab(adapter, windowIsClosing: false)
        }
    }

    /// Lists every open web tab, in sidebar order, loaded or not, as Chrome does: an unloaded tab's engine attaches to its adapter
    /// later, with no second `onCreated`.
    private func attachVisibleExtensionAdapters(for tabs: [Tab], ids tabIds: Set<UUID>, tabAdapters: [UUID: TabExtensionAdapter]) {
        guard let window = windowAdapter else { return }

        retireAdapters(engineHost.restoreTabAdapters(tabAdapters, validTabIds: tabIds))
        for tab in tabs {
            let engine = engineHost.engine(for: tab.id)
            if let adapter = engineHost.tabAdapter(for: tab.id) {
                adapter.engineTab = engine
                // A parked space's tabs may still name the closed window that parked them.
                adapter.tabManager = self
                window.add(tab: adapter)
                // Its space's window closed (teardown) and opens again: WebKit closed the tab with it.
                if adapter.extensionWindow !== window {
                    adapter.extensionWindow = window
                    extensionRegistry?.controller.didOpenTab(adapter)
                }
            } else if tab.kind == .web, !tab.isClosed,
                      let adapter = installExtensionAdapter(tabId: tab.id, engine: engine, window: window) {
                extensionRegistry?.controller.didOpenTab(adapter)
            }
        }
    }

    func parkCurrentSpaceRuntimeForSwitch() -> TabRuntimeSnapshot {
        let snapshot = runtimeSnapshot()
        snapshot.engines.values.forEach { $0.view.removeFromSuperview() }
        engineHost.parkRuntimeForSpaceSwitch()
        activeTabId = nil
        return snapshot
    }

    @discardableResult
    func discardRuntime(inSpace spaceId: UUID) -> [Tab] {
        let discardedTabs = tabs(forSpace: spaceId)
        let spaceTabIds = discardedTabs.map(\.id)
        Self.logger.info("""
            space runtime discard tabs=\(spaceTabIds.count, privacy: .public) \
            hosts=\(spaceTabIds.compactMap { self.engineHost.engine(for: $0)?.currentURL?.host }.joined(separator: ","), privacy: .private)
            """)
        let didDiscardActiveTab = activeTabId.map(spaceTabIds.contains) ?? false
        for id in spaceTabIds {
            let engine = engineHost.removeEngine(for: id)
            engineHost.teardown(engine)
            if let adapter = engineHost.removeTabAdapter(for: id) {
                extensionRegistry?.controller.didCloseTab(adapter, windowIsClosing: false)
            }
            runtimeOverlay.removeRuntimeState(for: id)
        }

        if didDiscardActiveTab {
            activeTabId = nil
        }

        return discardedTabs
    }

    /// Trims the active space's LRU engines, keeping the active, protected and most recent tabs up to the caller-owned `maxLiveEngines`;
    /// interaction state is stashed for a silent restore on a discard. `freezesExcessEngines` suspends the
    /// excess instead: the page keeps its state and resumes in place, and frozen engines leave the budget.
    /// Returns whether anything was discarded or frozen.
    @discardableResult
    func trimActiveSpaceEngines(maxLiveEngines: Int, discardThreshold: TimeInterval = .infinity, freezesExcessEngines: Bool = false) -> Bool {
        guard let spaceId = currentSpaceId, let core = browserStateStore?.core(spaceId) else { return false }
        // Frozen engines are already handled: they leave the live-engine budget rather than counting toward it.
        let frozenEngineIds = freezesExcessEngines
            ? Set(engineHost.liveEngineIds.filter { engineHost.engine(for: $0)?.isFrozen == true })
            : []
        let availableEngineIds = engineHost.liveEngineIds.subtracting(frozenEngineIds)
        guard !availableEngineIds.isEmpty else { return false }

        var excluded: Set<UUID> = []
        if let split = activeSplit { excluded.formUnion(split.layout.paneIds) }
        var createdAt: [String: Double] = [:]
        for id in engineHost.liveEngineIds {
            if let engine = engineHost.engine(for: id) {
                createdAt[id.uuidString] = engine.createdAt.timeIntervalSince1970 * 1000
                if engine.isExtensionDebugged { excluded.insert(id) }
            }
        }
        var payload: [String: Any] = [
            "mode": "activeTrim",
            "space": spaceId.uuidString,
            "live": availableEngineIds.map(\.uuidString),
            "frozen": frozenEngineIds.map(\.uuidString),
            "excluded": excluded.map(\.uuidString),
            "maxLiveEngines": maxLiveEngines,
            "maxFrozenEngines": LifecyclePolicyConfig.maxFrozenEngines,
            "freezesExcess": freezesExcessEngines,
            "createdAt": createdAt,
            "now": Date().timeIntervalSince1970 * 1000
        ]
        if let activeTabId { payload["activeTab"] = activeTabId.uuidString }
        if discardThreshold.isFinite { payload["discardThresholdMs"] = discardThreshold * 1000 }
        if !engineHost.restoringTabIds.isEmpty {
            payload["restoring"] = Dictionary(uniqueKeysWithValues: engineHost.restoringTabIds.map { ($0.key.uuidString, $0.value.timeIntervalSince1970 * 1000) })
        }
        guard let plan = core.tabsLifecyclePlan(payload, as: LiloCore.ActiveTrimPlan.self),
              !plan.discard.isEmpty || !plan.freeze.isEmpty else { return false }

        let allAffected = plan.discard + plan.freeze
        Self.logger.info("""
            active-space trim \(freezesExcessEngines ? "freezes" : "discards")=\(allAffected.count, privacy: .public) \
            budget=\(maxLiveEngines, privacy: .public) live=\(availableEngineIds.count, privacy: .public) \
            hosts=\(allAffected.compactMap { self.engineHost.engine(for: $0)?.currentURL?.host }.joined(separator: ","), privacy: .private)
            """)

        if !plan.discard.isEmpty { discardEngines(Set(plan.discard)) }
        for id in plan.freeze {
            // A frozen Web Lock holder stalls every peer waiting for the lock, so the freeze waits
            // for the page's answer like the idle sweep does; the guards re-run in the reply, where a tab
            // shown meanwhile has already been resumed and must stay live.
            guard let engine = engineHost.engine(for: id) else { continue }
            WebViewPrivateAccessors(engine.wkWebView).callAsyncWithoutUserGesture(CompositeFreezer.webLockCheck, arguments: [:], in: PageWorld.bridgeWorld) { [weak self, weak engine] error in
                guard error == nil, let self, let engine, self.engineHost.engine(for: id) === engine, !engine.isLoading,
                      self.activeTabId != id, self.activeSplit?.layout.paneIds.contains(id) != true else { return }
                engine.freeze()
            }
        }
        return true
    }

    /// Release the engines of every tab nested in a folder the user just collapsed, instead of waiting
    /// for the idle sweep. The active tab and the idle-discard exemptions (audio/capture/restoring,
    /// pinned) stay live. Returns whether anything was discarded.
    @discardableResult
    func discardEngines(inFolder folderId: UUID, spaceId: UUID) -> Bool {
        struct FolderDiscardReply: Decodable { let discard: [UUID] }
        let live = engineHost.liveEngineIds.union(stitchTabs.views.keys)
        guard !live.isEmpty, let core = browserStateStore?.core(spaceId) else { return false }
        var payload: [String: Any] = [
            "mode": "folderDiscard",
            "space": spaceId.uuidString,
            "folder": folderId.uuidString,
            "live": live.map(\.uuidString),
            "now": Date().timeIntervalSince1970 * 1000
        ]
        if let activeTabId { payload["activeTab"] = activeTabId.uuidString }
        if !engineHost.restoringTabIds.isEmpty {
            payload["restoring"] = Dictionary(uniqueKeysWithValues: engineHost.restoringTabIds.map { ($0.key.uuidString, $0.value.timeIntervalSince1970 * 1000) })
        }
        guard let reply = core.tabsLifecyclePlan(payload, as: FolderDiscardReply.self), !reply.discard.isEmpty else { return false }
        let toDiscard = Set(reply.discard)

        Self.logger.info("""
            collapsed-folder discard tabs=\(toDiscard.count, privacy: .public) \
            hosts=\(toDiscard.compactMap { self.engineHost.engine(for: $0)?.currentURL?.host }.joined(separator: ","), privacy: .private)
            """)

        discardEngines(toDiscard)
        return true
    }

    /// Drop live engines, stashing each one's interaction state first so a later reactivation restores
    /// it silently instead of cold-loading. The durable tabs stay in the sidebar; only the engines go.
    func discardEngines(_ ids: Set<UUID>) {
        // A tab on screen in any window, in its content area or its hover card, keeps its engine, whichever window asked for the discard.
        let onScreen = (browserStateStore?.displayedTabIds ?? []).union(browserStateStore?.glancedTabIds ?? [])
        let ids = ids.subtracting(onScreen)
        releaseStitchPages?(ids)
        for id in ids { discardEngine(id) }
    }

    /// Rebuilds each tab built before its extension loaded, once `extensionRegistry` resolves its page.
    /// A tab another window displays is left to that window's own call.
    func rebuildTabsAwaitingTheirExtension() {
        guard let registry = extensionRegistry else { return }
        let displayed = browserStateStore?.displayedTabIds ?? []
        for id in tabsAwaitingTheirExtension {
            guard let url = tab(for: id)?.url, registry.extensionNavigationTarget(for: url) != nil,
                  id == activeTabId || !displayed.contains(id) else { continue }
            tabsAwaitingTheirExtension.remove(id)
            discardEngine(id)
            if id == activeTabId { activateTabRuntime(id: id) }
        }
    }

    func discardEngine(_ id: UUID) {
        if stitchTabs.view(for: id) != nil { return releaseStitchPages?([id]) ?? stitchTabs.forget(id) }
        // removeEngine first (it clears any stale saved state for this id); the engine object is still
        // alive until the deferred teardown, so read its live interaction state and stash it now.
        guard let engine = engineHost.removeEngine(for: id) else { return }
        if let state = engine.interactionState {
            engineHost.saveInteractionState(state, for: id)
        }
        engineHost.teardown(engine)
        // The tab stays open to extensions under the same id; reactivation hands it a new engine.
        engineHost.tabAdapter(for: id)?.engineTab = nil
        runtimeOverlay.discardRuntimeState(for: id)
    }

    /// The tab's runtime state stays: a carried engine keeps playing, capturing or being driven in its new space.
    func detachTabForTransfer(id: UUID) -> (tab: Tab, engine: WKWebViewTab?)? {
        guard let context = tabContext(for: id) else { return nil }
        let removedEngine = engineHost.removeEngine(for: id)

        removedEngine?.view.removeFromSuperview()
        return (context.tab, removedEngine)
    }
}
