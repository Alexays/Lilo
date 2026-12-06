import AppKit

extension MainWindowController {
    /// Archives the top-level unpinned web tabs of this window's Space, the ones on screen (docked or
    /// floating included) and busy ones aside; the undo toast puts them back where they were.
    @objc func clearUnpinnedTabs(_ sender: Any?) {
        guard let spaceId = tabManager.currentSpaceId, let sidebar = context.browserState.sidebar(of: spaceId) else { return }
        let unpinned = sidebar.projection.treeItems.filter { $0.section == .unpinned && $0.parentFolderId == nil }
        let shown = context.browserState.displayedTabIds.union([tabManager.activeTabId, tabDock.engineId, floatingTabPanel.hostedEngineId, documentPiP.openerId].compactMap { $0 })
        let clearing = unpinned.compactMap { item -> Tab? in
            guard let tab = sidebar.tab(id: item.itemId), !tab.isClosed, tab.kind == .web, tab.url != nil, !shown.contains(tab.id),
                  let runtimeTab = tabManager.tab(for: tab.id),
                  !context.isBusy(runtimeTab, engine: tabManager.engineTab(for: tab.id)) else { return nil }
            return tab
        }
        guard let last = clearing.last,
              (try? applyBrowserCommand(.archiveTabs(spaceId: spaceId, tabIds: clearing.map(\.id), keepsIndex: true))) != nil else { return }
        releaseRuntime(ofTabs: clearing.map(\.id))
        bridgeRouter.send(event: "tabClosedUndoable", data: ["title": last.title, "count": clearing.count, "archivedIds": clearing.map(\.id.uuidString)])
    }

    /// What a tab archived from this window's Space held at runtime: its page, popups and side panel.
    func releaseRuntime(ofTabs ids: [UUID]) {
        let released = Set(ids)
        pagePopups.values.filter { released.contains($0.openerTabId) }.forEach { $0.close() }
        for id in ids {
            sidePanel.tabWillClose(id)
            tabManager.discardPreparedTabRuntime(for: id)
        }
    }

    @objc func showArchivedTabs(_ sender: Any?) {
        focusChrome()
        bridgeRouter.send(event: "openCommandBar", data: ["prefill": "<"])
    }

    /// Sends this window's Space's archived tabs, newest first, with the favicons, keyed by site, that its chrome does
    /// not hold yet: lilo-core writes the event.
    func sendArchivedTabs() {
        guard let spaceId = tabManager.currentSpaceId, let core = context.browserState.core(spaceId) else {
            return bridgeRouter.send(event: "archivedTabs", data: ["tabs": [Any](), "favicons": [String: Any]()])
        }
        var payload: [String: Any] = ["space": spaceId.uuidString, "window": faviconWindow]
        payload["partition"] = context.spaceManager?.space(with: spaceId)?.isPrivate == true ? spaceId.uuidString : nil
        guard let event = try? core.handle("archive.state", payload) else { return }
        bridgeRouter.send(json: event)
    }

    /// Reopens archived tabs unloaded in their Space's unpinned list, at the end or where a Clear took
    /// them from; a single one is shown.
    func restoreArchivedTabs(_ ids: [UUID]) {
        guard let spaceId = tabManager.currentSpaceId,
              let changes = try? applyBrowserCommand(.restoreArchivedTabs(spaceId: spaceId, ids: ids)) else { return }
        let reply = (try? JSONSerialization.jsonObject(with: changes.changes.reply)) as? [String: Any]
        let restored = (reply?["result"] as? [[String: Any]] ?? []).compactMap { ($0["id"] as? String).flatMap(UUID.init(uuidString:)) }
        for id in restored { if let tab = tabManager.tab(for: id) { tabManager.attachPreparedTabRuntime(for: tab) } }
        if restored.count == 1 { activateTabStateFirst(id: restored[0]) }
    }

    func clearArchivedTabs() {
        guard let spaceId = tabManager.currentSpaceId,
              let changes = try? context.browserState.core(spaceId)?.tabs("archive.clear", ["space": spaceId.uuidString]) else { return }
        context.archiveChanged(changes.archive)
    }
}
