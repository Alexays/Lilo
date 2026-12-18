import AppKit

extension MainWindowController {
    /// Opens `url` in a Peek over `sourceTabId`, in that tab's session. A window shows one peek at a time: any other one
    /// closes, its page with it. Nil when Stitch cannot run.
    @discardableResult
    func openLinkPeek(_ url: URL, from sourceTabId: UUID) -> PagePopupController? {
        pagePopups.values.forEach { $0.close() }
        guard let page = tabManager.stitchTabs.makeView(
            dataStore: tabManager.dataStore ?? context.engineFactory.defaultDataStore(), extensions: tabManager.extensionRegistry, url: url
        ) else { return nil }
        bindStitchView(page)
        let peek = PagePopupController(page: page, openerTabId: sourceTabId)
        page.onChange = { [weak self, weak peek] page in
            peek?.refresh()
            guard let self, let peek, !page.isLoading, let url = page.url else { return }
            // A visit counts as its opener's; a page a terminal's link opened remembers which terminal: folder and branch.
            let opener = tabManager.tab(for: peek.openerTabId)
            let openedFrom = opener.flatMap { opener -> String? in
                guard opener.kind == .terminal else { return nil }
                let folder = opener.cwd.map { URL(fileURLWithPath: $0).lastPathComponent }
                return [folder, opener.gitBranch].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ")
            }
            recordStitchVisit(
                of: page, url: url, spaceId: opener?.spaceId, isProtected: opener.flatMap { tabManager.protectingFolder(of: $0) } != nil,
                urlChanged: true, openedFrom: openedFrom
            )
        }
        page.onMayClose = { [weak peek] _ in peek?.close() }
        peek.canOpenInSplit = canSplit(beside: sourceTabId)
        peek.onOpenAsTab = { [weak self] peek, inSplit in self?.openPopupAsTab(peek, inSplit: inSplit) }
        peek.onClose = { [weak self] peek in
            guard let self else { return }
            pagePopups[peek.page.id] = nil
            updateRuntimeAndEmit(peek.openerTabId) { $0.hasPopup = self.pagePopups.values.contains { $0.openerTabId == peek.openerTabId } }
            // A dismissed peek hands the keyboard back to the page or terminal it covered.
            if peek.openerTabId == tabManager.activeOpenTabId, let view = tabManager.loadedContentView(forTabId: peek.openerTabId) {
                focusContent(view)
            }
        }
        pagePopups[page.id] = peek
        updateRuntimeAndEmit(sourceTabId) { $0.hasPopup = true }
        page.load(url)
        refreshPagePeeks()
        return peek
    }

    /// The opener is a tab of this space that is not already a pane: a split never grows a third one.
    /// Splits cannot nest, so a tab in a folder (a split, a conversation) would leave it for good.
    func canSplit(beside tabId: UUID) -> Bool {
        guard let opener = tabManager.context(for: tabId) else { return false }
        return opener.tab.groupId == nil
    }

    /// The peek's live page becomes a tab right after its opener, in the opener's folder, or a pane beside it.
    private func openPopupAsTab(_ popup: PagePopupController, inSplit: Bool) {
        let opener = tabManager.context(for: popup.openerTabId)
        let besideOpener = sidebarItemBeside(popup.openerTabId)
        let split = inSplit && canSplit(beside: popup.openerTabId)
        guard let tab = createTabStateFirst(
            url: nil,
            activate: !split,
            opener: popup.openerTabId,
            adopting: popup.page,
            sidebarParentFolderId: besideOpener?.parentFolderId,
            sidebarSection: besideOpener?.section,
            sidebarIndex: besideOpener.map { $0.sortOrder + 1 }
        ), split, let spaceId = opener?.spaceId else { return }
        _ = try? applyBrowserCommand(.splitTabs(spaceId: spaceId, tabId: tab.id, targetTabId: popup.openerTabId, vertical: false, before: false))
        tabManager.activateTabRuntime(id: tab.id)
    }

    /// Shows the peeks opened by the active tab over the content, and hides every other one.
    func refreshPagePeeks() {
        guard !pagePopups.isEmpty else { return }
        let activeId = tabManager.activeOpenTabId
        for popup in pagePopups.values {
            let peek = popup.peekView
            guard popup.openerTabId == activeId else {
                peek.removeFromSuperview()
                continue
            }
            popup.canOpenInSplit = canSplit(beside: popup.openerTabId)
            let isNew = unsafe peek.superview == nil
            peek.frame = contentContainerView.bounds
            peek.autoresizingMask = [.width, .height]
            contentContainerView.addSubview(peek, positioned: .above, relativeTo: nil)
            if isNew { peek.present() }
            window?.makeFirstResponder(popup.page)
        }
    }

    /// The peek shown over the content, if any.
    var shownPeek: PagePopupController? { pagePopups.values.first { unsafe $0.peekView.superview != nil } }

    /// The page the window's keys and page actions go to: the shown peek's, else the active tab's.
    var focusedEngineTab: WKWebViewTab? { shownPeek == nil ? tabManager.activeEngineTab : nil }
    var focusedStitchView: StitchTabView? { shownPeek?.page ?? tabManager.activeStitchView }

    /// The URL copy, share and view source expose: the shown peek's page, else the active tab's unless locked away.
    var focusedPageURL: URL? {
        if let peek = shownPeek { return peek.page.url }
        return tabManager.visibleActiveTab?.url
    }

    /// File > Open as Tab in the browser window: the shown peek's page, when there is one.
    @objc func openPageAsTab(_ sender: Any?) { shownPeek?.openAsTab() }
}
