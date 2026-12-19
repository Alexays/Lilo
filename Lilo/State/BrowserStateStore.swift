import Foundation
import OSLog

/// The runtime of every space (engines, extension adapters, saved page states) and the tab commands, which lilo-core
/// of the space's profile keeps: tabs, folders and sidebars are read from it, never mirrored here.
@MainActor
final class BrowserStateStore {
    private static let logger = Logger(liloCategory: "lifecycle")

    @MainActor
    struct SpaceSnapshot {
        var engines: [UUID: WKWebViewTab] = [:]
        var tabAdapters: [UUID: TabExtensionAdapter] = [:]
        var interactionStates: [UUID: Any] = [:]
        /// When `applyEngineDiscard` stashed each blob; bounds `interactionStates` oldest-first.
        var interactionStateStashedAt: [UUID: Date] = [:]
        var restoringTabIds: [UUID: Date] = [:]
        var lastAccessedAt: Date = Date()

        /// Per-tab lifecycle classification (active/loadedHidden/frozen/restoring/discarded) of `tabs`, shared by the
        /// lifecycle-diagnostics and the process-snapshot builders, which each fold the result differently.
        func lifecycleByTabId(tabs: [Tab], activeTabId: UUID?) -> [UUID: TabLifecycleCoordinator.LifecycleState] {
            // A pure classification: it reads none of the coordinator's preset-derived fields.
            TabLifecycleCoordinator(config: .default).lifecycleStates(
                tabs: tabs,
                availableEngineIds: Set(engines.keys),
                activeTabId: activeTabId,
                restoringTabIds: restoringTabIds,
                frozenTabIds: Set(engines.filter { $0.value.isFrozen }.map(\.key))
            )
        }
    }

    private var spaces: [UUID: SpaceSnapshot] = [:]
    /// Bumped by each command that changed a space's tabs or folders: what caches of its tab order key on.
    var structureVersions: [UUID: UInt64] = [:]
    /// The back/forward list of each closed page lilo-core keeps in the recently closed, until it forgets the tab.
    var closedInteractionStates: [UUID: Any] = [:]

    func structureVersion(of spaceId: UUID) -> UInt64 { structureVersions[spaceId] ?? 0 }
    /// The lilo-core keeping a space's tabs: its profile's, private spaces included. Nil while the profile is not loaded.
    var core: (_ spaceId: UUID) -> LiloCore? = { _ in nil }
    /// Every loaded profile's lilo-core.
    var cores: () -> [LiloCore] = { [] }
    /// The loaded profile's lilo-core holding a tab, nil when none does.
    var tabCore: (_ tabId: UUID) -> LiloCore? = { _ in nil }
    /// Records each move to another profile until both halves ran; set once bootstrapped.
    var appStore: AppStore?
    /// Whether someone hears the folder changes of a space: only then are its folders read before a command.
    var observesFolders: (_ spaceId: UUID) -> Bool = { _ in false }
    /// Told of every change to an observed space's folders, whichever command made it.
    var onFoldersChanged: ((_ spaceId: UUID, _ old: [TabFolder], _ new: [TabFolder]) -> Void)?
    /// Spaces some window shows. Their runtime is live, so hidden-space trims never touch them.
    private(set) var visibleSpaceIds: Set<UUID> = []
    /// Tabs on screen in some window, maintained by the window registry: never frozen or discarded.
    var displayedTabIds: Set<UUID> = []
    /// Tabs whose live page a window's sidebar hover card shows: on screen, outside the content area.
    var glancedTabIds: Set<UUID> = []
    /// Live runtime of each shown space and how many windows show it; every one of them uses this host.
    private var liveHosts: [UUID: (host: EngineHost, viewers: Int)] = [:]

    func liveHost(for spaceId: UUID) -> EngineHost? { liveHosts[spaceId]?.host }

    func retainLiveHost(_ host: EngineHost, for spaceId: UUID) {
        liveHosts[spaceId] = (host, (liveHosts[spaceId]?.viewers ?? 0) + 1)
    }

    /// True when the last window showing `spaceId` leaves it: that window parks the runtime.
    @discardableResult
    func releaseLiveHost(for spaceId: UUID) -> Bool {
        guard let entry = liveHosts[spaceId] else { return true }
        guard entry.viewers > 1 else {
            liveHosts.removeValue(forKey: spaceId)
            return true
        }
        liveHosts[spaceId] = (entry.host, entry.viewers - 1)
        return false
    }
    /// Same bound as EngineHost's saved-state LRU: a discarded-but-open tab keeps its blob for its
    /// whole life, so a large session would otherwise retain one per tab.
    private static let maxInteractionStatesPerSpace = 50

    /// Single, flat owner of every tab's runtime overlay (keyed by global tab id). Shared by
    /// reference with `TabManager` so runtime state has exactly one home; chrome-visible fields
    /// sync into each profile's `lilo-core` overlay, which emits authoritative `browserStatePatch` frames.
    let runtimeOverlay = RuntimeOverlayStore()

    init() {
        runtimeOverlay.onSync = { [weak self] id, fields in
            self?.tabCore(id)?.updateRuntime(id, fields: fields)
        }
        runtimeOverlay.onDiscard = { [weak self] id in
            self?.tabCore(id)?.discardRuntime(id)
        }
    }

    func space(id: UUID) -> SpaceSnapshot? {
        spaces[id]
    }

    // MARK: - Reads

    /// The space's activation history, newest last.
    func history(of spaceId: UUID) -> [UUID] {
        core(spaceId)?.activity(of: spaceId)?.history ?? []
    }

    /// The tabs anywhere under `folderId`, in sidebar order.
    func tabIds(inFolder folderId: UUID, spaceId: UUID) -> [UUID] {
        core(spaceId)?.tabs(inFolder: folderId, inSpace: spaceId)?.compactMap { ($0["id"] as? String).flatMap(UUID.init(uuidString:)) } ?? []
    }

    /// The space's tabs in sidebar order, runtime applied.
    func tabs(inSpace spaceId: UUID) -> [Tab] {
        (core(spaceId)?.tabs(inSpace: spaceId) ?? []).map(runtimeOverlay.applied(to:))
    }

    /// Evaluates lifecycle protection and `lastActiveAt` for each space's live/restoring tabs directly in `lilo-core`
    /// in one call per profile (zero `Tab` allocations or `RuntimeOverlayStore` mirroring).
    private func lifecycle(inSpaces spaceIds: some Sequence<UUID>, now: Date) -> [UUID: LiloCore.SpaceLifecycle] {
        var byCore: [ObjectIdentifier: (core: LiloCore, spaces: [UUID], tabs: Set<UUID>, restoring: [UUID: Date])] = [:]
        for spaceId in spaceIds {
            guard let snapshot = spaces[spaceId], let core = core(spaceId) else { continue }
            let key = ObjectIdentifier(core)
            byCore[key, default: (core, [], [], [:])].spaces.append(spaceId)
            byCore[key]?.tabs.formUnion(snapshot.engines.keys)
            byCore[key]?.tabs.formUnion(snapshot.restoringTabIds.keys)
            for (tabId, startedAt) in snapshot.restoringTabIds { byCore[key]?.restoring[tabId] = startedAt }
        }
        var bySpace: [UUID: LiloCore.SpaceLifecycle] = [:]
        for (core, spaces, tabs, restoring) in byCore.values {
            for (spaceId, evaluated) in core.tabsLifecycle(inSpaces: spaces, only: tabs, restoring: restoring, now: now) {
                bySpace[spaceId] = evaluated
            }
        }
        return bySpace
    }

    /// A tab and its space as lilo-core keeps it, runtime not applied: the caller owns the overlay.
    func durableTab(for id: UUID) -> (spaceId: UUID, tab: Tab)? {
        guard let tab = tabCore(id)?.tab(id), let spaceId = tab.spaceId else { return nil }
        return (spaceId, tab)
    }

    func owningSpaceId(forTab id: UUID) -> UUID? {
        (tabCore(id)?.tab(id, fields: ["spaceId"])?["spaceId"] as? String).flatMap(UUID.init(uuidString:))
    }

    func space(_ spaceId: UUID, contains id: UUID) -> Bool {
        (core(spaceId)?.tab(id, fields: ["spaceId"])?["spaceId"] as? String).flatMap(UUID.init(uuidString:)) == spaceId
    }

    /// Every tab of every loaded profile.
    var allTabIds: () -> Set<UUID> = { [] }

    func storeSpace(id: UUID, snapshot: SpaceSnapshot) {
        spaces[id] = snapshot
    }

    /// Folds the visible space's live runtime into the store's snapshot.
    func syncActiveSpaceRuntime(id: UUID, runtime: TabRuntimeSnapshot) {
        visibleSpaceIds.insert(id)
        var snapshot = spaces[id] ?? SpaceSnapshot()
        snapshot.engines = runtime.engines
        snapshot.tabAdapters = runtime.tabAdapters
        snapshot.interactionStates = runtime.savedInteractionStates
        snapshot.interactionStateStashedAt = snapshot.interactionStateStashedAt.filter { snapshot.interactionStates[$0.key] != nil }
        snapshot.restoringTabIds = runtime.restoringTabIds
        snapshot.lastAccessedAt = Date()
        spaces[id] = snapshot
    }

    // MARK: - Commands

    /// Runs `command` in the space's lilo-core for the window numbered `window`; each window showing a space it touched
    /// hears its sidebar patch before this returns. The tabs gone for good leave the runtime here.
    @discardableResult
    func mutate(_ command: BrowserCommand, window: Int = 0) throws -> BrowserChangeSet {
        let interval = PerfSignposts.browserState.beginInterval("mutate")
        defer { PerfSignposts.browserState.endInterval("mutate", interval) }
        let spaceId = command.spaceId
        guard let core = core(spaceId) else { throw BrowserMutationError.missingSpace(spaceId) }
        var touched = [spaceId]
        if case let .moveTabToSpace(_, _, target, _) = command { touched.append(target) }
        if case let .moveFolderToSpace(_, _, target, _) = command { touched.append(target) }
        let foldersBefore = command.changesFolders ? touched.filter(observesFolders).map { ($0, folders(of: $0)) } : []
        let changes: TabChanges
        switch command {
        case let .moveTabToSpace(id, sourceSpaceId, targetSpaceId, allowsPinnedTabs),
             let .moveFolderToSpace(id, sourceSpaceId, targetSpaceId, allowsPinnedTabs):
            changes = try moveToSpace(id, from: sourceSpaceId, to: targetSpaceId, allowsPinnedTabs: allowsPinnedTabs, isTab: {
                if case .moveTabToSpace = command { return true }
                return false
            }())
        default:
            let (action, payload) = Self.action(for: command, window: window)
            changes = try core.tabs(action, payload)
        }
        apply(changes, foldersBefore: foldersBefore)
        return BrowserChangeSet(spaceId: spaceId, changes: changes)
    }

    /// Runs a sidebar action the chrome of the window numbered `window` posted, as posted, in the lilo-core of `spaceId`,
    /// the space that window shows: what it changed, and the id its reply names.
    func forward(_ message: Data, window: Int, spaceId: UUID) throws -> (changes: TabChanges, result: UUID?) {
        guard let core = core(spaceId) else { throw BrowserMutationError.missingSpace(spaceId) }
        let foldersBefore = observesFolders(spaceId) ? [(spaceId, folders(of: spaceId))] : []
        let reply = try core.tabs(message, window: window)
        apply(reply.changes, foldersBefore: foldersBefore)
        return reply
    }

    /// The folders of a space, in sidebar order.
    func folders(of spaceId: UUID) -> [TabFolder] {
        core(spaceId)?.folders(of: spaceId) ?? []
    }

    /// Takes in what a command changed: the tabs gone for good leave the runtime here, closed pages lose theirs.
    private func apply(_ changes: TabChanges, foldersBefore: [(UUID, [TabFolder])]) {
        forget(changes.forget)
        // A closed tab's page is gone, whether its row stays or leaves: it reopens without the runtime it had.
        for id in changes.closedTabs { runtimeOverlay.removeRuntimeState(for: id) }
        for id in changes.spaces { structureVersions[id, default: 0] &+= 1 }
        for (id, old) in foldersBefore where changes.spaces.contains(id) {
            onFoldersChanged?(id, old, folders(of: id))
        }
    }

    /// The lilo-core action and payload of a command run in one space.
    private static func action(for command: BrowserCommand, window: Int) -> (String, [String: Any]) {
        func insert(_ position: SidebarInsertPosition, into payload: inout [String: Any]) {
            switch position {
            case let .index(index):
                payload["index"] = index
            case let .anchored(fallbackIndex, before, after):
                payload["fallbackIndex"] = fallbackIndex
                payload["insertBeforeId"] = before?.uuidString
                payload["insertAfterId"] = after?.uuidString
            }
        }
        switch command {
        case let .createTab(spaceId, tab, activate):
            return ("tabs.create", ["space": spaceId.uuidString, "window": window, "activate": activate, "tab": tab.coreFields])
        case let .activateTab(spaceId, tabId):
            return ("tabs.activate", ["window": window, "space": spaceId.uuidString, "tab": tabId.uuidString])
        case let .closeTab(_, tabId, records):
            return ("tabs.close", ["tab": tabId.uuidString, "record": records])
        case let .setPinned(_, tabId, isPinned):
            return ("tabs.pin", ["tab": tabId.uuidString, "pinned": isPinned])
        case let .setBookmarked(_, tabId, isBookmarked):
            return ("tabs.bookmark", ["tab": tabId.uuidString, "bookmarked": isBookmarked])
        case let .setTabHomeURL(_, tabId, url):
            return ("tabs.setHome", ["tab": tabId.uuidString, "url": url?.absoluteString ?? NSNull()])
        case let .setNeverSleep(_, tabId, neverSleep):
            return ("tabs.neverSleep", ["tab": tabId.uuidString, "neverSleep": neverSleep])
        case let .createFolder(spaceId, folder, section, parentFolderId):
            return ("folders.create", ["space": spaceId.uuidString, "folder": folder.coreFields, "section": section.rawValue,
                                       "parentFolderId": parentFolderId?.uuidString ?? NSNull()])
        case let .updateFolder(_, folderId, name, color, isCollapsed):
            var payload: [String: Any] = ["folder": folderId.uuidString]
            payload["name"] = name
            payload["color"] = color
            payload["isCollapsed"] = isCollapsed
            return ("folders.update", payload)
        case let .setFolderCollapsed(_, folderId, isCollapsed):
            return ("folders.update", ["folder": folderId.uuidString, "isCollapsed": isCollapsed])
        case let .setFolderLock(_, folderId, lock):
            return ("folders.update", ["folder": folderId.uuidString,
                                       "lock": lock.map { ["allowsBiometrics": $0.allowsBiometrics] as Any } ?? NSNull()])
        case let .setFolderAllowsBiometrics(_, folderId, allowsBiometrics):
            return ("folders.update", ["folder": folderId.uuidString, "allowsBiometrics": allowsBiometrics])
        case let .setFolderUnlocked(_, folderId, isUnlocked):
            return ("folders.update", ["folder": folderId.uuidString, "isUnlocked": isUnlocked])
        case let .deleteFolder(_, folderId):
            return ("folders.delete", ["folder": folderId.uuidString])
        case let .deleteFolderWithTabs(_, folderId):
            return ("folders.delete", ["folder": folderId.uuidString, "withTabs": true])
        case let .moveTabToBookmarked(_, tabId, position):
            var payload: [String: Any] = ["tab": tabId.uuidString]
            insert(position, into: &payload)
            return ("tabs.moveToBookmarked", payload)
        case let .setSplitLayout(_, folderId, layout):
            return ("folders.layout", ["folder": folderId.uuidString, "layout": layout.coreFields])
        case let .splitTabs(_, tabId, targetTabId, vertical, before):
            return ("tabs.split", ["tab": tabId.uuidString, "target": targetTabId.uuidString, "vertical": vertical, "before": before,
                                   "folderId": UUID().uuidString])
        case let .replaceSplitPane(_, targetTabId, tabId):
            return ("tabs.replacePane", ["target": targetTabId.uuidString, "tab": tabId.uuidString])
        case let .unsplitTab(_, tabId):
            return ("tabs.unsplit", ["tab": tabId.uuidString])
        case let .importSidebarNodes(spaceId, nodes, section):
            return ("tabs.import", ["space": spaceId.uuidString, "section": section.rawValue, "nodes": nodes.map(\.coreFields)])
        case let .moveSidebarItem(_, _, itemId, parentFolderId, section, position):
            var payload: [String: Any] = ["id": itemId.uuidString, "section": section.rawValue,
                                          "parentFolderId": parentFolderId?.uuidString ?? NSNull()]
            insert(position, into: &payload)
            return ("tabs.move", payload)
        case let .reopenClosed(spaceId, entry):
            return ("closed.reopen", ["entry": entry, "window": window, "fallbackSpace": spaceId.uuidString])
        case let .archiveTabs(spaceId, tabIds, keepsIndex):
            return ("archive.add", ["space": spaceId.uuidString, "tabs": tabIds.map(\.uuidString), "keepIndex": keepsIndex])
        case let .restoreArchivedTabs(_, ids):
            return ("archive.restore", ["ids": ids.map(\.uuidString)])
        case .moveTabToSpace, .moveFolderToSpace:
            preconditionFailure("a move to another space runs in two cores")
        }
    }

    /// Finishes the moves to another profile that a quit or a crash cut in two: each half runs again, as both are
    /// idempotent.
    func finishMoves() {
        guard let appStore, let reply = try? appStore.handle("moves.list"),
              let moves = try? JSONSerialization.jsonObject(with: reply) as? [[String: Any]] else { return }
        for move in moves {
            guard let id = (move["id"] as? String).flatMap(UUID.init(uuidString:)),
                  let from = (move["from"] as? String).flatMap(UUID.init(uuidString:)),
                  let to = (move["space"] as? String).flatMap(UUID.init(uuidString:)) else { continue }
            // A source that no longer holds the node had run its half, and a deleted space has nothing to move: the move
            // only ends. Any other failure leaves it for the next launch.
            do {
                _ = try moveToSpace(id, from: from, to: to, allowsPinnedTabs: move["allowsPinned"] as? Bool ?? false, isTab: move["isTab"] as? Bool ?? true)
            } catch BrowserMutationError.missingTab, BrowserMutationError.missingSpace {
            } catch {
                continue
            }
            _ = try? appStore.handle("moves.end", ["id": id.uuidString])
        }
    }

    /// Within one profile one action moves the node; across two, the target adopts the source's copy, then the source
    /// lets it go, the app store recording the move until both ran: each half is idempotent, so a move cut in between
    /// runs again at the next launch (`finishMoves`).
    private func moveToSpace(_ id: UUID, from sourceSpaceId: UUID, to targetSpaceId: UUID, allowsPinnedTabs: Bool, isTab: Bool) throws -> TabChanges {
        guard sourceSpaceId != targetSpaceId else { return TabChanges() }
        guard let source = core(sourceSpaceId) else { throw BrowserMutationError.missingSpace(sourceSpaceId) }
        guard let target = core(targetSpaceId) else { throw BrowserMutationError.missingSpace(targetSpaceId) }
        guard source !== target else {
            return try source.tabs("tabs.moveToSpace", ["id": id.uuidString, "space": targetSpaceId.uuidString, "allowsPinned": allowsPinnedTabs])
        }
        guard var node = try JSONSerialization.jsonObject(with: source.handle("tabs.subtree", ["id": id.uuidString])) as? [String: Any]
        else { throw BrowserMutationError.missingTab(id) }
        let section = node.removeValue(forKey: "section") ?? "unpinned"
        try appStore?.handle("moves.begin", ["id": id.uuidString, "from": sourceSpaceId.uuidString, "space": targetSpaceId.uuidString,
                                             "allowsPinned": allowsPinnedTabs, "isTab": isTab])
        var changes = try target.tabs("tabs.adopt", ["space": targetSpaceId.uuidString, "node": node, "section": section,
                                                     "allowsPinned": allowsPinnedTabs, "keepsBookmark": isTab])
        let runtimeFields = runtimeOverlay.coreFields(for: id)
        if !runtimeFields.isEmpty { target.updateRuntime(id, fields: runtimeFields) }
        let removed = try source.tabs("tabs.remove", ["id": id.uuidString])
        try appStore?.handle("moves.end", ["id": id.uuidString])
        changes.spaces += removed.spaces
        return changes
    }

    /// Drops the runtime of tabs gone for good: their engines, adapters, saved page states and runtime fields.
    func forget(_ ids: [UUID]) {
        guard !ids.isEmpty else { return }
        for (spaceId, var snapshot) in spaces {
            var changed = false
            for id in ids {
                changed = snapshot.engines.removeValue(forKey: id) != nil || changed
                changed = snapshot.tabAdapters.removeValue(forKey: id) != nil || changed
                changed = snapshot.interactionStates.removeValue(forKey: id) != nil || changed
                snapshot.interactionStateStashedAt.removeValue(forKey: id)
                snapshot.restoringTabIds.removeValue(forKey: id)
            }
            if changed { spaces[spaceId] = snapshot }
        }
        for id in ids { closedInteractionStates.removeValue(forKey: id) }
        ids.forEach(runtimeOverlay.removeRuntimeState(for:))
    }

    func activateSpace(id: UUID, loadSnapshot: () -> SpaceSnapshot) -> SpaceSnapshot {
        var snapshot = spaces[id] ?? loadSnapshot()
        visibleSpaceIds.insert(id)
        snapshot.lastAccessedAt = Date()
        spaces[id] = snapshot
        return snapshot
    }

    @discardableResult
    func removeSpace(
        id: UUID,
        discardEngine: ((WKWebViewTab) -> Any?)?,
        discardTabAdapter: ((TabExtensionAdapter) -> Void)? = nil
    ) -> SpaceSnapshot? {
        visibleSpaceIds.remove(id)
        liveHosts.removeValue(forKey: id)
        guard let snapshot = spaces.removeValue(forKey: id) else { return nil }
        if let discardEngine {
            snapshot.engines.values.forEach { _ = discardEngine($0) }
        }
        if let discardTabAdapter {
            snapshot.tabAdapters.values.forEach(discardTabAdapter)
        }
        return snapshot
    }

    /// Every protected folder currently unlocked, in the spaces holding runtime.
    func unlockedFolders() -> [(spaceId: UUID, folderId: UUID)] {
        spaces.keys.flatMap { spaceId in
            folders(of: spaceId).filter { $0.lock != nil && $0.isUnlocked }.map { (spaceId, $0.id) }
        }
    }

    /// Drops the engines a hidden space keeps parked for `ids`, stashing their interaction state.
    func discardParkedEngines(_ ids: Set<UUID>, spaceId: UUID, discardEngine: (WKWebViewTab) -> Any?) {
        guard var snapshot = spaces[spaceId] else { return }
        for id in ids {
            guard let engine = snapshot.engines[id] else { continue }
            applyEngineDiscard(tabId: id, engine: engine, in: &snapshot, discardEngine: discardEngine)
        }
        spaces[spaceId] = snapshot
    }

    func transferTabRuntime(
        tabId: UUID,
        sourceSpaceId: UUID,
        targetSpaceId: UUID,
        engine: WKWebViewTab?,
        interactionState: Any?,
        restoringStartedAt: Date?,
        tabAdapter: TabExtensionAdapter? = nil
    ) {
        var sourceSnapshot = spaces[sourceSpaceId] ?? SpaceSnapshot()
        var targetSnapshot = spaces[targetSpaceId] ?? SpaceSnapshot()
        sourceSnapshot.engines.removeValue(forKey: tabId)
        sourceSnapshot.tabAdapters.removeValue(forKey: tabId)
        sourceSnapshot.interactionStates.removeValue(forKey: tabId)
        sourceSnapshot.interactionStateStashedAt.removeValue(forKey: tabId)
        sourceSnapshot.restoringTabIds.removeValue(forKey: tabId)

        targetSnapshot.tabAdapters[tabId] = tabAdapter
        if let engine {
            targetSnapshot.engines[tabId] = engine
            targetSnapshot.interactionStates.removeValue(forKey: tabId)
            targetSnapshot.interactionStateStashedAt.removeValue(forKey: tabId)
            if let restoringStartedAt {
                targetSnapshot.restoringTabIds[tabId] = restoringStartedAt
            }
        } else {
            targetSnapshot.engines.removeValue(forKey: tabId)
            targetSnapshot.restoringTabIds.removeValue(forKey: tabId)
            if let interactionState {
                targetSnapshot.interactionStates[tabId] = interactionState
                targetSnapshot.interactionStateStashedAt[tabId] = Date()
            } else {
                targetSnapshot.interactionStates.removeValue(forKey: tabId)
                targetSnapshot.interactionStateStashedAt.removeValue(forKey: tabId)
            }
        }
        spaces[sourceSpaceId] = sourceSnapshot
        spaces[targetSpaceId] = targetSnapshot
    }

    /// Applies `mutate` on top of the runtime overlay: lilo-core takes the durable fields that changed, the overlay the rest.
    @discardableResult
    func updateTab(
        id: UUID,
        mutate: (inout Tab) -> Void
    ) -> (old: Tab, new: Tab)? {
        guard let (spaceId, durable) = durableTab(for: id) else { return nil }
        let oldTab = runtimeOverlay.applied(to: durable)
        var updatedTab = oldTab
        mutate(&updatedTab)
        var payload = updatedTab.durableUpdatePayload(from: oldTab)
        if !payload.isEmpty {
            payload["tab"] = id.uuidString
            // What changed is not read: `handle` skips decoding it.
            do { try core(spaceId)?.handle("tabs.update", payload) } catch {
                Self.logger.error("tab update failed: \(error.localizedDescription, privacy: .public)")
            }
        }
        runtimeOverlay.setRuntimeState(from: updatedTab)
        return (oldTab, updatedTab)
    }

    /// Updates runtime-only overlay fields without reading durable state from lilo-core.
    /// Returns nil when no loaded profile holds `id`.
    @discardableResult
    func updateRuntimeState(
        id: UUID,
        mutate: (inout Tab) -> Void
    ) -> (old: Tab, new: Tab)? {
        guard tabCore(id) != nil else { return nil }
        let oldTab = runtimeOverlay.applied(to: Tab(id: id))
        var updatedTab = oldTab
        mutate(&updatedTab)
        if updatedTab != oldTab {
            runtimeOverlay.setRuntimeState(from: updatedTab)
        }
        return (oldTab, updatedTab)
    }

    /// Stamps the runtime `lastActiveAt` of the activated tab and of the tab it replaces, which stops being active now: idle
    /// time counts from when a tab was left.
    func noteTabActivated(_ tabId: UUID, leaving previousTabId: UUID? = nil) {
        let now = Date()
        for id in [previousTabId, tabId] {
            guard let id else { continue }
            var tab = runtimeOverlay.applied(to: Tab(id: id))
            tab.lastActiveAt = now
            runtimeOverlay.setRuntimeState(from: tab)
        }
    }

    /// Parks a space no window shows any more: its engines stay, its shown tabs' idle time starts now.
    func cacheInactiveSpaceRuntime(id: UUID, runtime: TabRuntimeSnapshot) {
        visibleSpaceIds.remove(id)
        let now = Date()
        // The active tab and its split panes were all on screen: their idle time starts here.
        var shownTabIds = Set([runtime.activeTabId].compactMap { $0 })
        if let activeTabId = runtime.activeTabId, let split = core(id)?.splitGroup(containing: activeTabId) {
            shownTabIds.formUnion(split.layout.paneIds)
        }
        for var tab in runtime.tabs {
            if shownTabIds.contains(tab.id) { tab.lastActiveAt = now }
            runtimeOverlay.setRuntimeState(from: tab)
        }
        var snapshot = spaces[id] ?? SpaceSnapshot()
        snapshot.engines = runtime.engines
        snapshot.tabAdapters = runtime.tabAdapters
        snapshot.interactionStates = runtime.savedInteractionStates
        snapshot.interactionStateStashedAt = snapshot.interactionStateStashedAt.filter { runtime.savedInteractionStates[$0.key] != nil }
        snapshot.restoringTabIds = runtime.restoringTabIds.filter { runtime.engines[$0.key] != nil }
        snapshot.lastAccessedAt = now
        spaces[id] = snapshot
    }

    /// The tab a hidden space shows when it is shown again: the last one activated there.
    func lastActiveTabId(inSpace spaceId: UUID) -> UUID? {
        history(of: spaceId).last
    }

    /// Freeze (suspend in place, not discard) idle engines in hidden spaces whose runtime `lastActiveAt`
    /// is older than `freezeThreshold` and which aren't protected (audio/capture/restoration/inspected, loading,
    /// allowed to notify, holding a WebRTC peer or a Web Lock) or already frozen. A frozen engine stays in memory (instant resume)
    /// but stops spending CPU/energy. The freeze lands once the page said it holds no Web Lock.
    func freezeIdleEngines(freezeThreshold: TimeInterval, now: Date = Date()) {
        guard freezeThreshold.isFinite else { return }
        struct FreezeReply: Decodable { let freeze: [LiloCore.SpaceTabTarget] }
        let excluded = displayedTabIds.union(glancedTabIds)
        var byCore: [ObjectIdentifier: (core: LiloCore, spaces: [[String: Any]], excluded: Set<UUID>, createdAt: [String: Double], restoring: [String: Double])] = [:]
        for (spaceId, snapshot) in spaces where !snapshot.engines.isEmpty {
            guard let core = core(spaceId) else { continue }
            let live = snapshot.engines.filter { !$0.value.isFrozen && !$0.value.isLoading }
            guard !live.isEmpty else { continue }
            let key = ObjectIdentifier(core)
            var bucket = byCore[key] ?? (core, [], excluded, [:], [:])
            bucket.spaces.append(["space": spaceId.uuidString, "live": live.keys.map(\.uuidString)])
            bucket.excluded.formUnion(inspectedEngineIds(in: snapshot.engines))
            for (tabId, engine) in live { bucket.createdAt[tabId.uuidString] = engine.createdAt.timeIntervalSince1970 * 1000 }
            for (tabId, startedAt) in snapshot.restoringTabIds { bucket.restoring[tabId.uuidString] = startedAt.timeIntervalSince1970 * 1000 }
            byCore[key] = bucket
        }
        for bucket in byCore.values {
            var payload: [String: Any] = [
                "mode": "freeze",
                "now": now.timeIntervalSince1970 * 1000,
                "freezeThresholdMs": freezeThreshold * 1000,
                "spaces": bucket.spaces,
                "excluded": bucket.excluded.map(\.uuidString),
                "createdAt": bucket.createdAt
            ]
            if !bucket.restoring.isEmpty { payload["restoring"] = bucket.restoring }
            guard let plan = bucket.core.tabsLifecyclePlan(payload, as: FreezeReply.self) else { continue }
            for target in plan.freeze {
                guard let engine = spaces[target.space]?.engines[target.tab] else { continue }
                freezeParkedEngine(tabId: target.tab, spaceId: target.space, engine: engine, now: now)
            }
        }
    }

    /// Freezes a parked engine once its page reports holding no Web Lock: a frozen lock holder would
    /// hold up every tab waiting for the lock. The page answers later: a tab shown, loading or
    /// discarded meanwhile stays as it is.
    private func freezeParkedEngine(tabId: UUID, spaceId: UUID, engine: WKWebViewTab, now: Date) {
        WebViewPrivateAccessors(engine.wkWebView).callAsyncWithoutUserGesture(CompositeFreezer.webLockCheck, arguments: [:], in: PageWorld.bridgeWorld) { [weak self] error in
            guard let self, error == nil, self.spaces[spaceId]?.engines[tabId] === engine, !self.displayedTabIds.contains(tabId),
                  !self.glancedTabIds.contains(tabId), !engine.isLoading else { return }
            engine.freeze(now: now)
        }
    }

    /// Freezes every live engine of every Space but agent tabs and calls, visible ones included, for a closed lid.
    /// Returns only the engines this call froze, so a resume leaves the idle-frozen ones frozen.
    func freezeAllEngines() -> [WKWebViewTab] {
        var frozen: [WKWebViewTab] = []
        for snapshot in spaces.values {
            for engine in snapshot.engines.values where !engine.isFrozen && !engine.isAgentControlled && !engine.hasActiveCapture {
                engine.freeze()
                frozen.append(engine)
            }
        }
        return frozen
    }

    /// `freezesExcessEngines` switches the reclaim flavor: routine trims (a space switch, the idle
    /// sweep under normal memory) suspend engines beyond the budgets in place instead of discarding
    /// them, so a returning user loses no page state; the budgets then bound live engines only and
    /// real memory pressure, constrained power and forced trims keep discarding.
    func trimInactiveEngines(
        excluding protectedSpaceId: UUID?,
        policy: TabLifecycleCoordinator.Policy,
        maxRetainedEnginesPerHiddenSpace: Int,
        maxHiddenSpacesWithRetainedEngines: Int,
        discardEngine: (WKWebViewTab) -> Any?,
        discardThreshold: TimeInterval = .infinity,
        freezesExcessEngines: Bool = false
    ) {
        let inactiveSpaces = spaces.filter { !$0.value.engines.isEmpty && !visibleSpaceIds.contains($0.key) }
        guard !inactiveSpaces.isEmpty else { return }
        let now = Date()

        var byCore: [ObjectIdentifier: (core: LiloCore, spaces: [[String: Any]], createdAt: [String: Double], restoring: [String: Double])] = [:]
        for (spaceId, snapshot) in inactiveSpaces {
            guard let core = core(spaceId) else { continue }
            let key = ObjectIdentifier(core)
            var bucket = byCore[key] ?? (core, [], [:], [:])
            let live = snapshot.engines.filter { !$0.value.isFrozen }.map(\.key.uuidString)
            let frozen = snapshot.engines.filter { $0.value.isFrozen }.map(\.key.uuidString)
            let loading = snapshot.engines.filter { $0.value.isLoading }.map(\.key.uuidString)
            let inspected = inspectedEngineIds(in: snapshot.engines).map(\.uuidString)
            bucket.spaces.append([
                "space": spaceId.uuidString,
                "lastAccessedAt": snapshot.lastAccessedAt.timeIntervalSince1970 * 1000,
                "live": live,
                "frozen": frozen,
                "loading": loading,
                "inspected": inspected
            ])
            for (tabId, engine) in snapshot.engines { bucket.createdAt[tabId.uuidString] = engine.createdAt.timeIntervalSince1970 * 1000 }
            for (tabId, startedAt) in snapshot.restoringTabIds { bucket.restoring[tabId.uuidString] = startedAt.timeIntervalSince1970 * 1000 }
            byCore[key] = bucket
        }
        guard !byCore.isEmpty else { return }

        let basePayload: (LiloCore, [[String: Any]], [String: Double], [String: Double], Bool) -> [String: Any] = { _, spaces, createdAt, restoring, globalCaps in
            var payload: [String: Any] = [
                "mode": "inactiveTrim",
                "now": now.timeIntervalSince1970 * 1000,
                "policy": policy.wireValue,
                "maxRetainedPerSpace": maxRetainedEnginesPerHiddenSpace,
                "maxHiddenSpaces": maxHiddenSpacesWithRetainedEngines,
                "maxFrozenEngines": LifecyclePolicyConfig.maxFrozenEngines,
                "freezesExcess": freezesExcessEngines,
                "applyGlobalCaps": globalCaps,
                "spaces": spaces,
                "createdAt": createdAt
            ]
            if let protectedSpaceId { payload["protectedSpace"] = protectedSpaceId.uuidString }
            if discardThreshold.isFinite { payload["discardThresholdMs"] = discardThreshold * 1000 }
            if !restoring.isEmpty { payload["restoring"] = restoring }
            return payload
        }

        let plan: LiloCore.InactiveTrimPlan
        if byCore.count == 1, let only = byCore.values.first {
            guard let resolved = only.core.tabsLifecyclePlan(
                basePayload(only.core, only.spaces, only.createdAt, only.restoring, true),
                as: LiloCore.InactiveTrimPlan.self
            ) else { return }
            plan = resolved
        } else {
            struct MultiReply: Decodable { let spaces: [LiloCore.InactiveTrimSpaceEval] }
            let evals = byCore.values.flatMap { bucket in
                bucket.core.tabsLifecyclePlan(
                    basePayload(bucket.core, bucket.spaces, bucket.createdAt, bucket.restoring, false),
                    as: MultiReply.self
                )?.spaces ?? []
            }
            plan = Self.mergeInactiveTrimAcrossProfiles(
                evals,
                maxHiddenSpaces: policy == .foreground ? maxHiddenSpacesWithRetainedEngines : 0,
                freezesExcess: freezesExcessEngines,
                now: now
            )
        }

        let evictedSet = Set(plan.evictedSpaces)
        for target in plan.discard {
            guard var snapshot = spaces[target.space], let engine = snapshot.engines[target.tab] else { continue }
            applyEngineDiscard(tabId: target.tab, engine: engine, in: &snapshot, discardEngine: discardEngine)
            if evictedSet.contains(target.space), snapshot.engines.isEmpty { snapshot.lastAccessedAt = now }
            spaces[target.space] = snapshot
        }
        for target in plan.freeze {
            guard let engine = spaces[target.space]?.engines[target.tab] else { continue }
            freezeParkedEngine(tabId: target.tab, spaceId: target.space, engine: engine, now: now)
        }
    }

    /// Combines per-profile pre-filtered, pre-sorted `inactiveTrim` evaluations when inactive spaces span multiple profiles.
    private static func mergeInactiveTrimAcrossProfiles(
        _ evals: [LiloCore.InactiveTrimSpaceEval],
        maxHiddenSpaces: Int,
        freezesExcess: Bool,
        now: Date
    ) -> LiloCore.InactiveTrimPlan {
        let evictable = evals.filter(\.hasEvictable).sorted { $0.lastAccessedAt < $1.lastAccessedAt }
        let evicted = Set(evictable.prefix(max(0, evictable.count - maxHiddenSpaces)).map(\.space))
        var toFreeze: [LiloCore.SpaceTabTarget] = []
        var toDiscard: [LiloCore.SpaceTabTarget] = []
        var discarded: Set<UUID> = []
        let lastActiveBySpace = Dictionary(uniqueKeysWithValues: evals.map { ($0.space, $0.lastActiveByTab) })

        for ev in evals {
            for tab in (evicted.contains(ev.space) ? ev.evictable : ev.overBudget) {
                if freezesExcess {
                    toFreeze.append(.init(space: ev.space, tab: tab))
                } else if discarded.insert(tab).inserted {
                    toDiscard.append(.init(space: ev.space, tab: tab))
                }
            }
        }
        if !toFreeze.isEmpty {
            let overflow = evals.reduce(0) { $0 + $1.alreadyFrozenCount } + toFreeze.count - LifecyclePolicyConfig.maxFrozenEngines
            if overflow > 0 {
                var candidates: [(space: UUID, tab: UUID, ts: Double)] = evals.flatMap { ev in
                    ev.frozenCandidates.map { (ev.space, $0.tab, $0.lastActiveAt) }
                }
                let fallback = now.timeIntervalSince1970 * 1000
                candidates.append(contentsOf: toFreeze.map { ($0.space, $0.tab, lastActiveBySpace[$0.space]?[$0.tab.uuidString] ?? fallback) })
                for item in candidates.sorted(by: { $0.ts < $1.ts }).prefix(overflow) where discarded.insert(item.tab).inserted {
                    toDiscard.append(.init(space: item.space, tab: item.tab))
                }
            }
        }
        for ev in evals where !evicted.contains(ev.space) {
            for tab in ev.idleDiscard where discarded.insert(tab).inserted {
                toDiscard.append(.init(space: ev.space, tab: tab))
            }
        }
        return LiloCore.InactiveTrimPlan(
            freeze: toFreeze.filter { !discarded.contains($0.tab) },
            discard: toDiscard,
            evictedSpaces: Array(evicted)
        )
    }

    /// Real footprint sampler: sums each live engine's WebContent physical footprint, split evenly across
    /// tabs that share a process so the same pages aren't counted once per tab. One `proc_pid_rusage`
    /// syscall per unique WebContent pid, so this is called at most once per idle sweep.
    @MainActor
    static func sampleWebContentFootprint(_ engines: [UUID: WKWebViewTab]) -> [UUID: UInt64] {
        var pidByTab: [UUID: Int] = [:]
        for (tabId, engine) in engines {
            if let pid = WebViewPrivateAccessors(engine.wkWebView).pid("_webProcessIdentifier"), pid > 0 {
                pidByTab[tabId] = pid
            }
        }
        var tabsPerPid: [Int: Int] = [:]
        for pid in pidByTab.values { tabsPerPid[pid, default: 0] += 1 }
        var footprintByPid: [Int: UInt64] = [:]
        for pid in Set(pidByTab.values) { footprintByPid[pid] = ProcessTaskInfoSampler.physicalFootprint(pid: pid) ?? 0 }
        var result: [UUID: UInt64] = [:]
        for (tabId, pid) in pidByTab {
            result[tabId] = (footprintByPid[pid] ?? 0) / UInt64(tabsPerPid[pid] ?? 1)
        }
        return result
    }

    /// When the summed WebContent footprint exceeds `ceilingBytes`, discards hidden-space engines oldest-active first, through the coordinator's
    /// idle-discard protections. Returns the sampled total, for hysteresis, and the projected total the caller takes from visible spaces.
    @discardableResult
    func trimEnginesExceedingFootprintCeiling(
        ceilingBytes: UInt64,
        discardEngine: (WKWebViewTab) -> Any?,
        footprintSampler: @MainActor ([UUID: WKWebViewTab]) -> [UUID: UInt64] = BrowserStateStore.sampleWebContentFootprint,
        now: Date = Date()
    ) -> (total: UInt64, remaining: UInt64) {
        guard ceilingBytes > 0 else { return (0, 0) }
        let allEngines = enginesAcrossSpaces
        guard !allEngines.isEmpty else { return (0, 0) }

        let footprintByTab = footprintSampler(allEngines)
        let total = footprintByTab.values.reduce(0, +)
        guard total > ceilingBytes else { return (total, total) }

        struct FootprintReply: Decodable { let discard: [LiloCore.FootprintCandidate] }
        let excluded = displayedTabIds.union(glancedTabIds)
        var byCore: [ObjectIdentifier: (core: LiloCore, spaces: [[String: Any]], excluded: Set<UUID>, createdAt: [String: Double], restoring: [String: Double])] = [:]
        // Visible spaces are left to the window's own trim: their EngineHost still holds the engine.
        for (spaceId, snapshot) in spaces where !visibleSpaceIds.contains(spaceId) && !snapshot.engines.isEmpty {
            guard let core = core(spaceId) else { continue }
            let key = ObjectIdentifier(core)
            var bucket = byCore[key] ?? (core, [], excluded, [:], [:])
            bucket.spaces.append(["space": spaceId.uuidString, "live": snapshot.engines.keys.map(\.uuidString)])
            bucket.excluded.formUnion(inspectedEngineIds(in: snapshot.engines))
            for (tabId, engine) in snapshot.engines { bucket.createdAt[tabId.uuidString] = engine.createdAt.timeIntervalSince1970 * 1000 }
            for (tabId, startedAt) in snapshot.restoringTabIds { bucket.restoring[tabId.uuidString] = startedAt.timeIntervalSince1970 * 1000 }
            byCore[key] = bucket
        }
        var candidates: [LiloCore.FootprintCandidate] = byCore.values.flatMap { bucket in
            var payload: [String: Any] = [
                "mode": "footprint",
                "now": now.timeIntervalSince1970 * 1000,
                "spaces": bucket.spaces,
                "excluded": bucket.excluded.map(\.uuidString),
                "createdAt": bucket.createdAt
            ]
            if !bucket.restoring.isEmpty { payload["restoring"] = bucket.restoring }
            return bucket.core.tabsLifecyclePlan(payload, as: FootprintReply.self)?.discard ?? []
        }
        if byCore.count > 1 { candidates.sort { $0.lastActiveAt < $1.lastActiveAt } }

        var projected = total
        for candidate in candidates {
            guard projected > ceilingBytes else { break }
            guard var snapshot = spaces[candidate.space], let engine = snapshot.engines[candidate.tab] else { continue }
            applyEngineDiscard(tabId: candidate.tab, engine: engine, in: &snapshot, discardEngine: discardEngine)
            spaces[candidate.space] = snapshot
            projected -= min(projected, footprintByTab[candidate.tab] ?? 0)
        }
        return (total, projected)
    }

    /// Discards hidden-space engines whose process exceeded `maxCPUPercent` or `maxFootprintBytes` on two sweeps in a row, unless it hosts a protected
    /// engine too. An off-screen engine of a visible space busy past `maxCPUPercent` is frozen instead, notifications and Web Locks notwithstanding.
    func discardBusyBackgroundEngines(
        maxCPUPercent: Double,
        maxFootprintBytes: UInt64,
        previouslyBusyTabIds: inout Set<UUID>,
        cpuSampler: @MainActor ([UUID: WKWebViewTab]) -> [UUID: WebContentCPUSampler.EngineUsage],
        discardEngine: (WKWebViewTab) -> Any?,
        now: Date = Date()
    ) {
        let allEngines = enginesAcrossSpaces
        let cpuByTab = cpuSampler(allEngines)
        var protectedTabIds: Set<UUID> = []
        var spaceByTab: [UUID: UUID] = [:]
        // Visible spaces are left to the window's own trim, since their EngineHost still holds the engine: a runaway there is frozen in place.
        var visibleEngines: [UUID: WKWebViewTab] = [:]
        var freezeProtectedTabIds = displayedTabIds.union(glancedTabIds)
        let engineSpaces = spaces.filter { !$0.value.engines.isEmpty }
        let lifecycleBySpace = lifecycle(inSpaces: engineSpaces.keys, now: now)
        for (spaceId, snapshot) in engineSpaces {
            let tabs = lifecycleBySpace[spaceId]?.tabs ?? []
            protectedTabIds.formUnion(inspectedEngineIds(in: snapshot.engines))
            protectedTabIds.formUnion(displayedTabIds)
            protectedTabIds.formUnion(glancedTabIds)
            for tab in tabs where !tab.isClosed && snapshot.engines[tab.id] != nil && tab.idleDiscardProtected {
                protectedTabIds.insert(tab.id)
            }
            guard visibleSpaceIds.contains(spaceId) else {
                for tabId in snapshot.engines.keys { spaceByTab[tabId] = spaceId }
                continue
            }
            visibleEngines.merge(snapshot.engines) { current, _ in current }
            for tab in tabs where !tab.isClosed && snapshot.engines[tab.id] != nil && tab.freezeProtected {
                freezeProtectedTabIds.insert(tab.id)
            }
            freezeProtectedTabIds.formUnion(inspectedEngineIds(in: snapshot.engines))
        }
        let protectedPids = Set(protectedTabIds.compactMap { cpuByTab[$0]?.pid })
        let freezeProtectedPids = Set(freezeProtectedTabIds.compactMap { cpuByTab[$0]?.pid })
        let busy = Set(cpuByTab.compactMap { tabId, cpu in
            if let engine = visibleEngines[tabId] {
                return !engine.isFrozen && !engine.isLoading && !freezeProtectedTabIds.contains(tabId) && !freezeProtectedPids.contains(cpu.pid)
                    && cpu.percent >= maxCPUPercent ? tabId : nil
            }
            return spaceByTab[tabId] != nil && !protectedTabIds.contains(tabId) && !protectedPids.contains(cpu.pid)
                && (cpu.percent >= maxCPUPercent || cpu.footprint >= maxFootprintBytes) ? tabId : nil
        })
        let toDiscard = busy.intersection(previouslyBusyTabIds)
        previouslyBusyTabIds = busy.subtracting(toDiscard)
        for tabId in toDiscard {
            if let engine = visibleEngines[tabId] {
                Self.logger.info("""
                    freezing busy background engine host=\(engine.currentURL?.host ?? "nil", privacy: .private) \
                    cpu=\(Int(cpuByTab[tabId]?.percent ?? 0), privacy: .public)%
                    """)
                engine.freeze(now: now)
                continue
            }
            guard let spaceId = spaceByTab[tabId], var snapshot = spaces[spaceId], let engine = snapshot.engines[tabId] else { continue }
            Self.logger.info("""
                discarding busy background engine host=\(engine.currentURL?.host ?? "nil", privacy: .private) \
                cpu=\(Int(cpuByTab[tabId]?.percent ?? 0), privacy: .public)% \
                footprint=\((cpuByTab[tabId]?.footprint ?? 0) >> 20, privacy: .public)MB
                """)
            applyEngineDiscard(tabId: tabId, engine: engine, in: &snapshot, discardEngine: discardEngine)
            spaces[spaceId] = snapshot
        }
    }

    /// Live engines across all spaces; the idle sweep's footprint hysteresis keys off it.
    var liveEngineCount: Int { spaces.values.reduce(0) { $0 + $1.engines.count } }

    /// Stashes an engine's interaction state, then drops it and its bookkeeping from `snapshot`; every discard path goes through it.
    /// The tab's adapter stays, emptied, so extensions keep its id across the discard.
    private func applyEngineDiscard(
        tabId: UUID,
        engine: WKWebViewTab,
        in snapshot: inout SpaceSnapshot,
        discardEngine: (WKWebViewTab) -> Any?
    ) {
        if let state = discardEngine(engine) {
            snapshot.interactionStates[tabId] = state
            snapshot.interactionStateStashedAt[tabId] = Date()
            let stashedAt = snapshot.interactionStateStashedAt
            // Blobs handed over by other paths carry no stamp and count as the oldest.
            while snapshot.interactionStates.count > Self.maxInteractionStatesPerSpace,
                  let oldest = snapshot.interactionStates.keys.min(by: { (stashedAt[$0] ?? .distantPast) < (stashedAt[$1] ?? .distantPast) }) {
                snapshot.interactionStates.removeValue(forKey: oldest)
                snapshot.interactionStateStashedAt.removeValue(forKey: oldest)
            }
        }
        snapshot.engines.removeValue(forKey: tabId)
        snapshot.restoringTabIds.removeValue(forKey: tabId)
        runtimeOverlay.discardRuntimeState(for: tabId)
        // The tab stays open to extensions under the same id; reactivation hands it a new engine.
        snapshot.tabAdapters[tabId]?.engineTab = nil
    }

    func lifecycleDiagnostics() -> TabLifecycleDiagnostics {
        BrowserLifecycleDiagnosticsBuilder.build(
            spaces: spaces,
            visibleSpaceIds: visibleSpaceIds,
            lifecycleTabs: lifecycleTabs
        )
    }

    private func inspectedEngineIds(in engines: [UUID: WKWebViewTab]) -> Set<UUID> {
        Set(engines.compactMap { id, engine in
            engine.shouldRetainForWebInspector || engine.isExtensionDebugged ? id : nil
        })
    }

    /// A space's tabs and the tab shown there, for the lifecycle classification: only a shown space has one.
    private func lifecycleTabs(_ spaceId: UUID) -> (tabs: [Tab], activeTabId: UUID?) {
        (tabs(inSpace: spaceId), visibleSpaceIds.contains(spaceId) ? lastActiveTabId(inSpace: spaceId) : nil)
    }
}

extension BrowserStateStore {
    /// The engine of a tab created in a space no window shows; a window showing the space takes it over.
    func storeHiddenEngine(_ engine: WKWebViewTab, tabId: UUID, spaceId: UUID) {
        spaces[spaceId]?.engines[tabId] = engine
    }

    /// The extension adapter of a tab created in a space no window shows; a window showing the space takes it over.
    func storeHiddenTabAdapter(_ adapter: TabExtensionAdapter, tabId: UUID, spaceId: UUID) {
        spaces[spaceId]?.tabAdapters[tabId] = adapter
    }

    func engine(tabId: UUID, spaceId: UUID) -> WKWebViewTab? {
        spaces[spaceId]?.engines[tabId]
    }

    /// A tab's engine wherever it lives: the host of a space some window shows, or parked in a hidden space.
    func liveEngine(forTab id: UUID) -> WKWebViewTab? {
        guard let spaceId = owningSpaceId(forTab: id) else { return nil }
        return liveHost(for: spaceId)?.engine(for: id) ?? engine(tabId: id, spaceId: spaceId)
    }

    /// A tab's extension adapter wherever it lives, as `liveEngine(forTab:)` finds its engine.
    func tabAdapter(forTab id: UUID) -> TabExtensionAdapter? {
        guard let spaceId = owningSpaceId(forTab: id) else { return nil }
        return liveHost(for: spaceId)?.tabAdapter(for: id) ?? spaces[spaceId]?.tabAdapters[id]
    }

    /// Tabs whose engine is parked live in a hidden space.
    var parkedEngineTabIds: Set<UUID> { Set(spaces.values.flatMap(\.engines.keys)) }

    func hasLiveEngine(inSpace spaceId: UUID) -> Bool {
        spaces[spaceId]?.engines.isEmpty == false || liveHost(for: spaceId) != nil
    }

    /// Every space's live engines, keyed by tab.
    var enginesAcrossSpaces: [UUID: WKWebViewTab] {
        var engines: [UUID: WKWebViewTab] = [:]
        for snapshot in spaces.values { engines.merge(snapshot.engines) { _, new in new } }
        return engines
    }

    /// The content process a tab's page runs in, and how many loaded tabs share it.
    func webContentProcess(forTab tabId: UUID) -> (pid: Int, sharing: Int)? {
        let webProcessPid = { (engine: WKWebViewTab) in WebViewPrivateAccessors(engine.wkWebView).pid("_webProcessIdentifier") }
        guard let engine = spaces.values.lazy.compactMap({ $0.engines[tabId] }).first,
              let pid = webProcessPid(engine), pid > 0 else { return nil }
        let sharing = spaces.values.reduce(0) { count, space in count + space.engines.values.filter { webProcessPid($0) == pid }.count }
        return (pid, max(sharing, 1))
    }

    func processSnapshot(
        metricsProvider: (Set<Int>) -> [Int: ProcessResourceMetrics] = { _ in [:] },
        diagnosticsProvider: (WKWebViewTab) -> WebViewProcessDiagnostics = { $0.processDiagnostics }
    ) -> [BrowserProcessInfo] {
        BrowserProcessSnapshotBuilder.build(
            spaces: spaces,
            visibleSpaceIds: visibleSpaceIds,
            lifecycleTabs: lifecycleTabs,
            metricsProvider: metricsProvider,
            diagnosticsProvider: diagnosticsProvider
        )
    }
}

private enum BrowserMutationError: Error, Equatable {
    case missingSpace(UUID)
    case missingTab(UUID)
}
