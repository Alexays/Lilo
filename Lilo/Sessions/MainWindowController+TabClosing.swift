// State-first tab lifecycle: create, close, reopen and activate.

import AppKit
import os
import WebKit

// MARK: - State-First Tab Lifecycle

extension MainWindowController {
    /// The sidebar row of `tabId` when a tab opened from it goes right below it: only an unpinned row outside a
    /// split, as a pinned or bookmarked spot would pin or bookmark the new tab and a split's folder would add a pane.
    func sidebarItemBeside(_ tabId: UUID) -> TabTreeItem? {
        guard let spaceId = tabManager.context(for: tabId)?.spaceId,
              let item = context.browserState.core(spaceId)?.treeItem(ofTab: tabId),
              item.section == .unpinned,
              item.parentFolderId.flatMap({ tabManager.folder(id: $0) })?.isSplit != true else { return nil }
        return item
    }

    /// Opens `tab`'s page again, with its history, in a new active tab, right below it when the sidebar allows.
    func duplicateTab(_ tab: Tab) {
        guard let url = tab.url else { return }
        let beside = sidebarItemBeside(tab.id)
        createTabStateFirst(
            url: url,
            interactionState: tabManager.engineHost.interactionState(for: tab.id),
            sidebarParentFolderId: beside?.parentFolderId,
            sidebarSection: beside?.section,
            sidebarIndex: beside.map { $0.sortOrder + 1 }
        )
    }

    /// `opener` is the tab extensions see as the new tab's `openerTabId`; `interactionState` gives it `url` with its history.
    /// A `spaceId` no window shows gets the tab unloaded and inactive, for the window that shows it later to load.
    @discardableResult
    func createTabStateFirst(
        url: URL?,
        activate: Bool = true,
        opener: UUID? = nil,
        inSpace spaceId: UUID? = nil,
        nativeConfiguration: WKWebViewConfiguration? = nil,
        adopting adoptedView: StitchTabView? = nil,
        interactionState: Any? = nil,
        sidebarParentFolderId: UUID? = nil,
        sidebarSection: TabTreeItem.Section? = nil,
        sidebarIndex: Int? = nil
    ) -> Tab? {
        guard let spaceId = spaceId ?? tabManager.currentSpaceId else { return nil }
        // A web address without a path names its root, as the engine reports it once the page commits.
        let url = url.flatMap { url -> URL? in
            guard url.path.isEmpty, ["http", "https"].contains(url.scheme?.lowercased()),
                  var components = URLComponents(url: url, resolvingAgainstBaseURL: false) else { return url }
            components.path = "/"
            return components.url ?? url
        }
        let isShown = spaceId == tabManager.currentSpaceId
        let tab = !isShown ? Tab(url: url, title: Tab.fallbackTitle(for: url), spaceId: spaceId)
            : adoptedView.map(tabManager.prepareTabRuntime(adopting:))
            ?? tabManager.prepareTabRuntime(url: url, nativeConfiguration: nativeConfiguration)

        do {
            try applyBrowserCommand(.createTab(spaceId: spaceId, tab: tab, activate: activate && isShown))
            if let sidebarSection, let sidebarIndex {
                try applyBrowserCommand(.moveSidebarItem(
                    spaceId: spaceId,
                    kind: .tab,
                    itemId: tab.id,
                    parentFolderId: sidebarParentFolderId,
                    section: sidebarSection,
                    insert: .index(sidebarIndex)
                ))
            }
            guard isShown else { return tab }
            tabManager.attachPreparedTabRuntime(for: tab, opener: opener)
            if let engine = tabManager.engineTab(for: tab.id) {
                engine.delegate = self
                configureEngineIfNeeded(engine)
            }
            // An adopted page offered its icons before the tab existed, and the engine offers them once per load.
            if let adoptedView { faviconCoordinator.applyCached(tabId: tab.id, url: adoptedView.url, partition: stitchFaviconPartition(of: adoptedView)) }
            // Loads ahead of activation so the request is in flight while activation does its UI work.
            tabManager.loadPreparedTab(tab, nativeConfiguration: nativeConfiguration, interactionState: interactionState)
            if let adoptedView { adoptedView.onChange?(adoptedView) }
            if activate {
                tabManager.activateTabRuntime(id: tab.id)
            }
            return tab
        } catch {
            if isShown { tabManager.discardPreparedTabRuntime(for: tab.id) }
            Self.logger.error("create tab state command failed: \(error.localizedDescription, privacy: .public)")
            return nil
        }
    }

    /// Reopens the newest entry of this window's profile it may reopen here.
    @discardableResult
    func restoreClosedTabStateFirst() -> Tab? {
        reopenableClosedEntries(limit: 1).first.flatMap(reopenClosed)
    }

    /// chrome.sessions.restore: the `index`-th newest closed page outside private spaces, the list
    /// extensions are shown.
    @discardableResult
    func restoreClosedTabForExtension(at index: Int) -> Tab? {
        let pages = (profileContext?.history.closedEntries() ?? []).filter(isVisibleToExtensions)
        return pages.indices.contains(index) ? reopenClosed(pages[index]) : nil
    }

    /// The `index`-th newest closed terminal, as the command bar lists them.
    @discardableResult
    func restoreClosedTerminal(at index: Int) -> Tab? {
        let terminals = closedTerminals()
        return terminals.indices.contains(index) ? reopenClosed(terminals[index].entry) : nil
    }

    /// Whether this window's extensions may see a closed entry: a page outside a private space.
    func isVisibleToExtensions(_ entry: ClosedEntry) -> Bool {
        entry.page?.spaceId.flatMap { context.spaceManager?.space(with: $0) }.map { !$0.isPrivate } == true
    }

    /// The closed entries this window reopens, newest first: none into another window's private Space.
    func reopenableClosedEntries(limit: Int = .max) -> [ClosedEntry] {
        profileContext?.history.closedEntries(["reopenableIn": tabManager.currentSpaceId?.uuidString ?? NSNull(), "limit": limit]) ?? []
    }

    /// Puts a closed entry back: a window opens again on its space, tabs return where they were, in the space they were
    /// closed in (its profile is what the page expects) or the current one when it is gone. The regular tab it held shows.
    func reopenClosed(_ entry: ClosedEntry) -> Tab? {
        if let window = entry.window {
            // No tab changes: the window's tabs stayed in its space.
            guard (try? profileContext?.history.handle("closed.reopen", ["entry": entry.id])) != nil else { return nil }
            context.recentlyClosedChanged(inSpace: window.spaceId)
            let tab = window.tabId.flatMap { id in context.browserState.durableTab(for: id).flatMap { $0.tab.isClosed ? nil : id } }
            context.openWindow(on: window.spaceId, opening: tab.map { .tab($0) } ?? .nothing)
            return nil
        }
        if let spaceId = entry.spaceId, spaceId != tabManager.currentSpaceId, context.spaceManager?.space(with: spaceId) != nil {
            requestSpaceSwitch(id: spaceId)
        }
        guard let spaceId = tabManager.currentSpaceId,
              (try? applyBrowserCommand(.reopenClosed(spaceId: spaceId, entry: entry.id))) != nil else { return nil }
        var shown: Tab?
        for tab in entry.tabs {
            guard let reopened = tabManager.tab(for: tab.id) else { continue }
            if reopened.kind == .agent { return reopenConversation(reopened, folderId: tab.groupId) }
            if let state = context.browserState.closedInteractionStates.removeValue(forKey: tab.id) {
                tabManager.engineHost.saveInteractionState(state, for: tab.id)
            }
            tabManager.attachPreparedTabRuntime(for: reopened)
            if !reopened.isPinned, !reopened.isBookmarked { shown = reopened }
        }
        if let shown { tabManager.activateTabRuntime(id: shown.id) }
        return shown ?? entry.tabs.first.flatMap { tabManager.tab(for: $0.id) }
    }

    /// `undoable: false` neither records the tab for Cmd+Shift+T nor shows the undo toast, unless `records`: batch closes
    /// record each tab behind a single toast that undoes them all.
    /// `askingPage: false` skips the page's beforeunload handler, for a close no one is there to confirm.
    func closeTabStateFirst(id: UUID, undoable: Bool = true, records: Bool? = nil, askingPage: Bool = true) {
        guard confirmTerminalClose(id: id, undoable: undoable) else { return }
        // A page with a beforeunload handler gets to object first: WebKit runs the confirm panel
        // and comes back through tabDidRequestClose when the user leaves.
        if askingPage, let engine = tabManager.engineTab(for: id), !engine.pageRequestedClose, !engine.tryClose() { return }
        // A Stitch page closes the tab through the view's onMayClose once it may.
        if askingPage, tabManager.stitchTabs.view(for: id)?.askToLeave() == true { return }
        if context.mediaTabIds.remove(id) != nil || context.callTabIds.remove(id) != nil { context.mediaActivityChanged() }
        pagePopups.values.filter { $0.openerTabId == id }.forEach { $0.close() }
        sidePanel.tabWillClose(id)
        // Detach the out-of-space surfaces first: they can host a tab from another space (the pip
        // dock and the floating panel survive space switches), and the context lookup below is
        // current-space only, so cleanup placed after it would never run for those.
        floatingTabPanel.dismiss(hosting: id)
        if tabDock.engineId == id { tabDock.undock() }
        if tabGlance.engineId == id { endTabGlance(notify: true) }
        // Stop the ferry while the engine is still alive, whether the tab is its source or its
        // requester: the page gets its 'ended' event and the capture ends now, not on a watchdog tick.
        let closingView = tabManager.engineTab(for: id)?.view
        if let closingView { cancelTabSharePickers(requestedBy: closingView) }
        tabShareSessions.stop(sharing: id, requestedBy: closingView)

        guard let tabContext = tabManager.context(for: id) else { return }
        denyPermissionRequests(forTab: id)
        let spaceId = tabContext.spaceId
        let previousActiveTabId = tabManager.activeOpenTabId
        let isBlankNewTab = tabContext.tab.kind == .web && tabContext.tab.url == nil && !tabContext.tab.isPinned && !tabContext.tab.isBookmarked
        let isLastOpenTabInSpace = tabManager.openTabs.count == 1
        let shouldOpenReplacementNewTab = isLastOpenTabInSpace && !isBlankNewTab

        if isLastOpenTabInSpace, context.spaceManager?.space(with: spaceId)?.isPrivate == true {
            do {
                try deleteSpace(id: spaceId)
            } catch {
                Self.logger.error("delete private space on last tab close failed: \(error.localizedDescription, privacy: .public)")
            }
            return
        }

        // Agents open their tabs in their own folders, so a blank tab there would only sit unused: the
        // window moves to its neighbour, and with no agent connected the bar leaves the space out.
        if isLastOpenTabInSpace, case let agentsSpaceIds = context.settingsStore?.agentsSpaceIds ?? [], agentsSpaceIds.contains(spaceId),
           let neighbour = context.spaceManager?.spaces.last(where: { !agentsSpaceIds.contains($0.id) && !$0.isPrivate }) {
            _ = try? applyBrowserCommand(.closeTab(spaceId: spaceId, tabId: id))
            tabManager.discardPreparedTabRuntime(for: id)
            switchToSpace(neighbour.id)
            context.agentControl.publishActivity()
            return
        }

        // The last blank tab of a space stays put: other spaces may still hold tabs, and closing
        // the window here would quit the app.
        if isLastOpenTabInSpace && isBlankNewTab { return }

        // The window moves on during the command: the closing page leaves first, never handed to the dock or PiP.
        closingView?.removeFromSuperview()
        do {
            // A blank tab, a changes view and a tab of a password-protected folder are not restorable.
            let tab = tabContext.tab
            let recorded = (records ?? undoable) && tab.kind != .changes && (tab.kind != .web || tab.url != nil)
                && tabManager.protectingFolder(of: tab) == nil
            let interactionState = recorded && tab.kind == .web ? tabManager.engineHost.interactionState(for: id) : nil
            let changes = try applyBrowserCommand(.closeTab(spaceId: spaceId, tabId: id, records: recorded))
            if let interactionState, changes.changes.closed { context.browserState.closedInteractionStates[id] = interactionState }
            tabManager.discardPreparedTabRuntime(for: id)
            readerModeTabs.remove(id)
            if recorded, undoable { announceUndoableClose(of: tab) }

            // The window moved on to another tab, unless every other one is on screen in another window.
            if shouldOpenReplacementNewTab || id == previousActiveTabId
                && tabManager.activeTabId.flatMap(context.windows.displayingWindow(ofTab:)).map({ $0 !== self }) == true {
                openBlankTabWithCommandBar()
            }
        } catch {
            Self.logger.error("close tab state command failed: \(error.localizedDescription, privacy: .public)")
        }
    }

    func announceUndoableClose(of tab: Tab) {
        let title = tab.customTitle ?? (tab.title.isEmpty ? (tab.url?.host ?? "") : tab.title)
        bridgeRouter.send(event: "tabClosedUndoable", data: ["title": title])
    }

    func activateTabStateFirst(id: UUID) {
        guard let tabContext = tabManager.context(for: id) else { return }
        let spaceId = tabContext.spaceId
        do {
            try applyBrowserCommand(.activateTab(spaceId: spaceId, tabId: id))
            tabManager.activateTabRuntime(id: id)
        } catch {
            Self.logger.error("activate tab state command failed: \(error.localizedDescription, privacy: .public)")
        }
    }
}
