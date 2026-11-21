import AppKit

/// Web tabs on Stitch in the window: their page shown like any tab's content, their state in the sidebar and the
/// address bar, the pages they open as tabs beside them.
extension MainWindowController {
    func bindStitchView(_ view: StitchTabView) {
        view.onChange = { [weak self] view in self?.stitchViewDidChange(view) }
        view.onOpen = { [weak self] view, url, opening, inBackground in
            self?.openStitchNavigation(from: view, url: url, opening: opening, inBackground: inBackground)
        }
    }

    func showStitchTabView(_ view: StitchTabView, for tab: Tab) {
        showNativeContentView(view, forTabId: tab.id)
        // A blank tab opens with the command bar: keyboard focus stays in the chrome.
        if tab.url == nil { focusChrome() } else { focusContent(view) }
    }

    private func stitchViewDidChange(_ view: StitchTabView) {
        let loaded = !view.isLoading
        var urlChanged = false
        let updated = updateRuntimeTab(id: view.id) { tab in
            urlChanged = view.url != nil && view.url != tab.url
            if urlChanged, tab.url?.host?.lowercased() != view.url?.host?.lowercased() {
                (tab.faviconDataURL, tab.faviconDominantColor, tab.faviconURL) = (nil, nil, nil)
            }
            tab.url = view.url ?? tab.url
            tab.title = resolvedTabTitle(currentTitle: view.title, url: tab.url, existingTitle: tab.title, pageLoaded: loaded)
            tab.isLoading = view.isLoading
            // No progress from the engine yet: a load shows its start, then its end.
            tab.estimatedProgress = view.isLoading ? 0.1 : 1
            tab.canGoBack = view.canGoBack
            tab.canGoForward = view.canGoForward
        }
        guard let updated else { return }
        enqueueVisibleTabUpdate(updated, includeFavicon: urlChanged)
        if view.id == tabManager.activeOpenTabId {
            syncPageBar()
            publishActiveTab()
        }
        if loaded, let url = view.url { recordStitchVisit(url: url, title: view.title, state: updated) }
        profileContext?.sessionPersistence?.scheduleSave()
    }

    /// The page's visit in the profile's history, as a WebKit tab records one: never for a Private Space or a locked folder.
    private func recordStitchVisit(url: URL, title: String, state: Tab) {
        let isPublicSpace = state.spaceId.flatMap { context.spaceManager?.space(with: $0) }.map { !$0.isPrivate } ?? false
        guard isPublicSpace, tabManager.protectingFolder(of: state) == nil, let history = profileContext?.history,
              url.scheme == "https" || url.scheme == "http" else { return }
        history.scheduleRecordVisit(url: url.absoluteString, title: title, openedFrom: nil)
    }

    /// A link or window of the page for another browsing context: a tab right after the page, in its folder, its page the
    /// one the engine opens with the asking document's request.
    private func openStitchNavigation(from view: StitchTabView, url: URL, opening: Int, inBackground: Bool) {
        guard ["http", "https"].contains(url.scheme?.lowercased()), let opener = view.page else { return }
        let beside = sidebarItemBeside(view.id)
        guard let created = createTabStateFirst(
            url: nil, activate: !inBackground, opener: view.id, sidebarParentFolderId: beside?.parentFolderId,
            sidebarSection: beside?.section, sidebarIndex: beside.map { $0.sortOrder + 1 }
        ), let target = tabManager.ensureStitchView(forTabId: created.id) else { return }
        target.open(opening, of: opener, url: url)
        if inBackground { noteBackgroundTab(created.id) }
    }
}
