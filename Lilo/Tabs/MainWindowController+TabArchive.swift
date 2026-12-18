import AppKit

extension MainWindowController {
    /// Archives the top-level unpinned web tabs of this window's Space, the ones on screen and busy ones aside; the undo
    /// toast puts them back where they were.
    @objc func clearUnpinnedTabs(_ sender: Any?) {
        guard let spaceId = tabManager.currentSpaceId, let core = context.browserState.core(spaceId) else { return }
        let shown = context.browserState.displayedTabIds.union(tabManager.activeTabId.map { [$0] } ?? [])
        let clearing = core.archiveCandidates(inSpace: spaceId, excluding: shown)
            .map(context.browserState.runtimeOverlay.applied(to:))
            .filter { !context.isBusy($0) }
        guard !clearing.isEmpty,
              let changes = try? applyBrowserCommand(.archiveTabs(spaceId: spaceId, tabIds: clearing.map(\.id), keepsIndex: true)) else { return }
        let archivedIds = changes.changes.resultIds
        guard !archivedIds.isEmpty else { return }
        releaseRuntime(ofTabs: archivedIds)
        let lastTitle = clearing.last { archivedIds.contains($0.id) }?.title ?? ""
        bridgeRouter.send(event: "tabClosedUndoable", data: ["title": lastTitle, "count": archivedIds.count, "archivedIds": archivedIds.map(\.uuidString)])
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
