import AppKit
import Stitch

extension MainWindowController {
    /// Opens a Little window on the Space links from other apps open in, with its profile: `url`, or a blank page with
    /// the address field focused. A page's new window gets its `opener`'s Space, and with `request` the engine opens it
    /// as the asking document's. Nil when Stitch cannot run.
    @discardableResult
    func openLittleWindow(url: URL?, opener: LittleWindowController? = nil, request: StitchReplyRef? = nil) -> LittleWindowController? {
        guard let spaceId = opener?.spaceId ?? externalLinkSpaceId, let space = context.spaceManager?.space(with: spaceId) else { return nil }
        let dataStore = opener?.dataStore
            ?? (spaceId == tabManager.currentSpaceId ? tabManager.dataStore : context.profileManager?.dataStore(for: space.profileId))
            ?? context.engineFactory.defaultDataStore()
        let extensions = (try? context.profileContexts.context(for: space.profileId))?.extensions
        guard let page = tabManager.stitchTabs.makeView(dataStore: dataStore, extensions: extensions, url: url) else { return nil }
        let little = LittleWindowController(page: page, spaceId: spaceId, owner: self)
        little.dataStore = dataStore
        bindLittleWindow(little)
        littleWindows[page.id] = little
        if let request, let url { page.open(request, url: url) } else if let url { page.load(url) }
        little.show(inPage: url != nil)
        return little
    }

    /// This window serves the Little window's page: its dialogs, prompts and downloads. A new tab it opens is another
    /// Little window, never a tab of the window behind.
    func bindLittleWindow(_ little: LittleWindowController) {
        let page = little.page
        bindStitchView(page)
        page.onChange = { [weak self, weak little] page in
            little?.pageDidChange()
            guard let self, let little, !page.isLoading, let url = page.url else { return }
            recordStitchVisit(of: page, url: url, spaceId: little.spaceId, isProtected: false, urlChanged: true)
        }
        page.onMayClose = { [weak little] _ in little?.pageMayClose() }
        // Without the user's activation the page opens nothing: a Little window has no blocked pop-up indicator.
        page.onOpen = { [weak self, weak little] _, url, request, _, isUser in
            guard isUser, let little, ["http", "https"].contains(url.scheme?.lowercased()) else { return }
            self?.openLittleWindow(url: url, opener: little, request: request)
        }
    }

    /// The Little window's page becomes the active tab of `spaceId`, in a window showing that Space, else the active
    /// window switched to it. The live page moves when the Space runs in the same session; otherwise its URL reloads there.
    func moveLittleWindow(_ little: LittleWindowController, toSpace spaceId: UUID) {
        let target = windowForLittleWindowTab(in: spaceId)
        littleWindows[little.page.id] = nil
        let page = little.detachPage()
        // A Space the target cannot show (deleted meanwhile) takes no live page: it is closed instead.
        if target.tabManager.currentSpaceId == spaceId,
           page.session.identifier == (target.tabManager.dataStore ?? context.engineFactory.defaultDataStore()).identifier {
            if target.createTabStateFirst(url: nil, adopting: page) == nil { page.close() }
        } else {
            target.createTabStateFirst(url: page.url)
            page.close()
        }
        little.window.close()
        target.showWindow(nil)
        target.window?.makeKeyAndOrderFront(nil)
    }

    /// A page the Little window never loaded opens as a new tab of its Space, and the window closes.
    func openLittleWindowURLAsTab(_ url: URL, from little: LittleWindowController) {
        let target = windowForLittleWindowTab(in: little.spaceId)
        target.createTabStateFirst(url: url)
        little.window.close()
        target.showWindow(nil)
        target.window?.makeKeyAndOrderFront(nil)
    }

    private func windowForLittleWindowTab(in spaceId: UUID) -> MainWindowController {
        let target = context.windows.windows(showing: spaceId).first ?? context.windows.activeWindow ?? self
        if target.tabManager.currentSpaceId != spaceId { target.switchToSpace(spaceId) }
        return target
    }
}
