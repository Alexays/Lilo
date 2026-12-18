// The recent tabs switcher: Control-Tab walks the window's tabs by last use, across its Spaces.

import AppKit

extension MainWindowController {
    /// Rows the switcher lists; the panel shows about ten and scrolls through the rest.
    static let recentTabsLimit = 20
    private static let recentTabsKept = 100

    /// Moves `id` to the front of the window's recent tabs, dating the tab it replaces.
    func noteRecentTab(_ id: UUID) {
        guard recentTabs.first?.id != id else { return }
        let now = Date()
        if !recentTabs.isEmpty { recentTabs[0].leftAt = now }
        recentTabs.removeAll { $0.id == id }
        recentTabs.insert((id, now), at: 0)
        if recentTabs.count > Self.recentTabsKept { recentTabs.removeLast() }
    }

    /// Puts a tab opened in the background right after the current one, so Control-Tab goes to it first.
    func noteBackgroundTab(_ id: UUID) {
        recentTabs.removeAll { $0.id == id }
        recentTabs.insert((id, nil), at: recentTabs.first?.id == tabManager.activeOpenTabId ? 1 : 0)
        if recentTabs.count > Self.recentTabsKept { recentTabs.removeLast() }
    }

    /// The switcher's rows, current tab first: the window's recent tabs, then the current Space's others by last use and in
    /// sidebar order. Closed tabs and tabs in a locked folder are left out, and so are other Spaces' tabs from a private
    /// Space, and private and Agents Space tabs from elsewhere. A current tab in a locked folder shows only the folder's name.
    func recentTabRows() -> [[String: Any]] {
        guard let currentSpaceId = tabManager.currentSpaceId, let spaceManager = context.spaceManager,
              let currentCore = context.browserState.core(currentSpaceId) else { return [] }
        let spaces = Dictionary(spaceManager.spaces.map { ($0.id, $0) }) { first, _ in first }
        let agentsSpaceIds = context.settingsStore?.agentsSpaceIds ?? []
        let inPrivateSpace = spaces[currentSpaceId]?.isPrivate == true
        let allowedSpaceIds = spaceManager.spaces.compactMap { space -> UUID? in
            (space.id == currentSpaceId || (!inPrivateSpace && !space.isPrivate && !agentsSpaceIds.contains(space.id))) ? space.id : nil
        }
        let activeId = tabManager.activeOpenTabId

        // Candidate order: active tab first (leftAt = 0), then the window's recent tabs (first leftAt kept).
        var orderedIds: [UUID] = []
        var seenCandidates = Set<UUID>()
        var leftAtById: [UUID: Date] = [:]
        if let activeId, seenCandidates.insert(activeId).inserted {
            orderedIds.append(activeId)
        }
        for entry in recentTabs where seenCandidates.insert(entry.id).inserted {
            orderedIds.append(entry.id)
            if let leftAt = entry.leftAt { leftAtById[entry.id] = leftAt }
        }

        // Batch per owning core: 1 FFI call for single-profile windows, 1 per referenced profile otherwise.
        var idsByCore: [ObjectIdentifier: (core: LiloCore, ids: [UUID])] = [ObjectIdentifier(currentCore): (currentCore, [])]
        for id in orderedIds {
            guard let core = context.browserState.tabCore(id) else { continue }
            idsByCore[ObjectIdentifier(core), default: (core, [])].ids.append(id)
        }

        let currentRows = currentCore.switcherTabs(
            ids: idsByCore[ObjectIdentifier(currentCore)]?.ids ?? [],
            space: currentSpaceId, active: activeId, allowedSpaces: allowedSpaceIds, limit: Self.recentTabsLimit
        )
        let orderedResolved: [LiloCore.SwitcherTab]
        if idsByCore.count == 1 {
            orderedResolved = currentRows
        } else {
            var byId = Dictionary(currentRows.map { ($0.id, $0) }) { first, _ in first }
            for (key, entry) in idsByCore where key != ObjectIdentifier(currentCore) {
                for row in entry.core.switcherTabs(
                    ids: entry.ids, space: nil, active: activeId, allowedSpaces: allowedSpaceIds, limit: Self.recentTabsLimit
                ) {
                    byId[row.id] = row
                }
            }
            var merged: [LiloCore.SwitcherTab] = []
            var emitted = Set<UUID>()
            for id in orderedIds where merged.count < Self.recentTabsLimit {
                if let row = byId[id], emitted.insert(id).inserted { merged.append(row) }
            }
            for row in currentRows where merged.count < Self.recentTabsLimit {
                if emitted.insert(row.id).inserted { merged.append(row) }
            }
            orderedResolved = merged
        }

        let overlay = context.browserState.runtimeOverlay
        return orderedResolved.compactMap { row -> [String: Any]? in
            guard let space = spaces[row.spaceId] else { return nil }
            let runtime = row.locked == true ? Tab(id: row.id) : overlay.applied(to: Tab(id: row.id))
            return [
                "id": row.id.uuidString, "title": row.title, "url": row.url,
                "faviconDataURL": row.faviconDataURL, "kind": row.kind,
                "cwd": row.cwd, "terminalState": runtime.terminalState, "terminalCommand": runtime.terminalCommand,
                "spaceName": space.name, "leftAt": (leftAtById[row.id]?.timeIntervalSince1970 ?? 0) * 1000
            ]
        }
    }

    /// Opens the switcher on the previous tab, or on the oldest one going backwards. It stays open while `modifiers` are held.
    func openTabSwitcher(holding modifiers: NSEvent.ModifierFlags, backwards: Bool) {
        let rows = recentTabRows()
        guard rows.count > 1 else { return }
        tabSwitcherModifiers = modifiers.intersection([.control, .option, .command])
        bridgeRouter.send(event: "tabSwitcherOpened", data: ["tabs": rows, "selected": backwards ? rows.count - 1 : 1])
    }

    /// The chrome activates the selected tab when `commit`, else only hides the panel.
    func closeTabSwitcher(commit: Bool) {
        tabSwitcherModifiers = nil
        bridgeRouter.send(event: "tabSwitcherClosed", data: ["commit": commit])
    }

    /// Keys while the switcher is open: its shortcuts and the arrows move the selection, Return opens it, Escape cancels, and
    /// letting go of the held modifiers opens it. Every key press stays out of the page meanwhile.
    func handleTabSwitcherEvent(_ event: NSEvent) -> Bool {
        guard let held = tabSwitcherModifiers else { return false }
        if !event.modifierFlags.contains(held) {
            // A keyDown without them means their release never came: settle it first, the key then goes on as usual.
            closeTabSwitcher(commit: true)
            return false
        }
        guard event.type == .keyDown else { return event.type == .keyUp }
        switch KeyboardShortcuts.action(for: event) {
        case "tab.recentNext": bridgeRouter.send(event: "tabSwitcherMoved", data: ["by": 1])
        case "tab.recentPrevious": bridgeRouter.send(event: "tabSwitcherMoved", data: ["by": -1])
        default:
            switch event.keyCode {
            case 125: bridgeRouter.send(event: "tabSwitcherMoved", data: ["by": 1])
            case 126: bridgeRouter.send(event: "tabSwitcherMoved", data: ["by": -1])
            case 36, 76: closeTabSwitcher(commit: true)
            case 53: closeTabSwitcher(commit: false)
            default: break
            }
        }
        return true
    }

    /// Shows a tab the switcher picked, switching Space when it lives in another one.
    func switchToRecentTab(_ id: UUID) {
        guard let spaceId = context.browserState.owningSpaceId(forTab: id) else { return }
        if spaceId != tabManager.currentSpaceId {
            // The Space switch first shows that Space's own tab, which the user never meant to visit.
            let recent = recentTabs
            requestSpaceSwitch(id: spaceId)
            recentTabs = recent
        }
        activateTabStateFirst(id: id)
        if tabManager.activeOpenTabId == id { noteRecentTab(id) }
    }
}
