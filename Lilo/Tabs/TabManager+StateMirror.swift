import Foundation

extension TabManager {
    var currentTabs: [Tab] {
        guard let currentSpaceId else { return allTabs }
        return tabs(forSpace: currentSpaceId)
    }

    /// Every tab of every loaded profile, runtime applied.
    var allTabs: [Tab] {
        guard let store = browserStateStore else { return [] }
        return store.cores().flatMap { $0.tabs(inSpace: nil) }.map(runtimeOverlay.applied(to:))
    }

    /// The space's tabs in sidebar order, runtime applied.
    func tabs(forSpace spaceId: UUID) -> [Tab] {
        browserStateStore?.tabs(inSpace: spaceId) ?? []
    }

    func folders(forSpace spaceId: UUID) -> [TabFolder] {
        browserStateStore?.folders(of: spaceId) ?? []
    }

    /// A folder of the current space.
    func folder(id folderId: UUID) -> TabFolder? {
        currentSpaceId.flatMap { folders(forSpace: $0).first { $0.id == folderId } }
    }

    /// The space's sidebar nodes in sidebar order, parents first.
    func sidebarTreeItems(forSpace spaceId: UUID) -> [TabTreeItem] {
        guard let core = browserStateStore?.core(spaceId) else { return [] }
        func nodes(under folder: UUID?) -> [TabTreeItem] {
            core.children(of: folder, inSpace: spaceId).flatMap { [$0] + ($0.kind == .folder ? nodes(under: $0.itemId) : []) }
        }
        return nodes(under: nil)
    }

    var runtimeValidTabIds: Set<UUID> {
        browserStateStore?.allTabIds() ?? []
    }

    /// Takes the selection lilo-core gave this window: the tab it activated, or the one that replaces a tab gone.
    func select(_ active: TabChanges.Active) {
        guard active.space == currentSpaceId, activeTabId != active.tab else { return }
        activeTabId = active.tab
    }

    /// Fires `tabs.onMoved` for the current-space tabs a reorder moved: as Chrome reports a drag, the tabs outside
    /// the longest run that kept its order, so the tabs merely shifted by a move hear nothing. Tabs that came or went
    /// (space switch, open/close) are left to onCreated/onRemoved/onActivated: the others keep their order then.
    func emitTabMovedEventsIfNeeded() {
        guard let registry = extensionRegistry, registry.hasLoadedExtensions,
              let windowAdapter, let spaceId = currentSpaceId else {
            lastExtensionTabMoveOrder = []
            lastExtensionTabGroups = [:]
            return
        }
        let spaceTabs = tabs(forSpace: spaceId)
        let newOrder = spaceTabs.map(\.id)
        let oldOrder = lastExtensionTabMoveOrder
        lastExtensionTabMoveOrder = newOrder
        var groups: [UUID: UUID] = [:]
        for tab in spaceTabs { if let groupId = tab.groupId { groups[tab.id] = groupId } }
        let oldGroups = lastExtensionTabGroups
        lastExtensionTabGroups = groups
        if groups != oldGroups {
            // A tab that came with this change is announced by onCreated, with its group.
            let stayedIds = Set(oldOrder)
            for tab in spaceTabs where tab.groupId != oldGroups[tab.id] && stayedIds.contains(tab.id) {
                if let adapter = tabAdapter(for: tab.id) { reportExtensionTabChange(of: adapter, ["groupId"]) }
            }
        }
        guard newOrder != oldOrder else { return }
        stitchTabs.extensionTabsChanged()

        // Indices count the tabs WebKit sees, those with an adapter, which a new tab gets after the command that placed it.
        var oldIndexById: [UUID: Int] = [:]
        for id in oldOrder where tabAdapter(for: id) != nil { oldIndexById[id] = oldIndexById.count }
        let stayed = newOrder.compactMap { id in oldIndexById[id].map { (id: id, oldIndex: $0) } }

        // Longest increasing run of old indices (patience sort): `tails[k]` ends the best run of length k + 1.
        var tails: [Int] = []
        var previous = [Int](repeating: -1, count: stayed.count)
        for (position, tab) in stayed.enumerated() {
            var low = 0, high = tails.count
            while low < high {
                let mid = (low + high) / 2
                if stayed[tails[mid]].oldIndex < tab.oldIndex { low = mid + 1 } else { high = mid }
            }
            if low > 0 { previous[position] = tails[low - 1] }
            if low == tails.count { tails.append(position) } else { tails[low] = position }
        }
        var kept = [Bool](repeating: false, count: stayed.count)
        var position = tails.last ?? -1
        while position >= 0 {
            kept[position] = true
            position = previous[position]
        }
        for (position, tab) in stayed.enumerated() where !kept[position] {
            guard let adapter = tabAdapter(for: tab.id) else { continue }
            registry.controller.didMoveTab(adapter, from: tab.oldIndex, in: windowAdapter)
        }
    }

    func tabContext(for id: UUID) -> (spaceId: UUID, tab: Tab, index: Int)? {
        guard let spaceId = browserStateStore?.owningSpaceId(forTab: id) else { return nil }
        let spaceTabs = tabs(forSpace: spaceId)
        guard let index = spaceTabs.firstIndex(where: { $0.id == id }) else { return nil }
        return (spaceId, spaceTabs[index], index)
    }
}
