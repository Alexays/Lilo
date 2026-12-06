import AppKit
import WebKit

/// Where agent tabs live: the Agents spaces, one per profile agents work in, kept apart from the user's
/// own, with one folder per task each conversation names in the space of the profile it works in.
extension AgentControl {
    static let agentsSpaceKey = "agentsSpaceId"

    /// The Agents space of the session's profile, and the window showing it if one does.
    func agentSpace(for session: AgentSession) throws -> (space: Space, host: MainWindowController?) {
        followConversation(session)
        if let spaceId = session.conversationSpaceId {
            guard let space = context?.spaceManager?.space(with: spaceId) else { throw AgentToolError("The conversation's Space is gone") }
            return (space, context?.windows.windows(showing: spaceId).first)
        }
        return try agentSpace(in: session.profileId ?? agentsProfileId())
    }

    /// A conversation moved to another Space or folder takes its agent's next tabs along.
    func followConversation(_ session: AgentSession) {
        guard let tabId = session.conversationTabId, let (spaceId, tab) = context?.browserState.durableTab(for: tabId),
              let space = context?.spaceManager?.space(with: spaceId) else { return }
        session.conversationSpaceId = spaceId
        session.folders[nil] = tab.groupId
        session.profileId = space.profileId
    }

    /// The Agents space of `profileId`, created the first time an agent works in that profile.
    func agentSpace(in profileId: UUID) throws -> (space: Space, host: MainWindowController?) {
        guard let context, let spaces = context.spaceManager, let settings = context.settingsStore else {
            throw AgentToolError("Lilo is not ready yet")
        }
        // Commands go through a window, whichever space it shows.
        guard let commander = context.windows.activeWindow else { throw AgentToolError("Open a Lilo window so agents can work in it", code: "needs_user") }
        var space = agentsSpace(in: profileId)
        if space == nil {
            let created = try spaces.createSpace(name: "Agents".localized, icon: "🤖", color: "#6a56ee", profileId: profileId)
            let ids = settings.agentsSpaceIds.filter { spaces.space(with: $0) != nil } + [created.id]
            settings.set(Self.agentsSpaceKey, value: ids.map(\.uuidString).joined(separator: ","))
            space = created
        }
        guard let space else { throw AgentToolError("Lilo has no space agents can use") }
        // A space no window has shown since launch has no state loaded yet.
        if context.browserState.space(id: space.id) == nil {
            context.browserState.storeSpace(id: space.id, snapshot: commander.restoredSpaceSnapshot(for: space))
        }
        // Past agents' task folders go before the first agent of this run: each starts in a clean space.
        // So do blank tabs outside them, which no agent opens, unless a window shows one. A folder the
        // user made or locked stays.
        if cleanedAgentsSpaceIds.insert(space.id).inserted {
            for folder in context.browserState.folders(of: space.id)
            where folder.isAgentOwned && folder.lock == nil {
                _ = try? commander.applyBrowserCommand(.deleteFolderWithTabs(spaceId: space.id, folderId: folder.id))
            }
            if context.windows.windows(showing: space.id).isEmpty {
                let blank = tabs(inFolder: nil, spaceId: space.id).filter { $0.kind == .web && $0.url == nil && !$0.isPinned }
                context.browserState.discardParkedEngines(Set(blank.map(\.id)), spaceId: space.id) { context.discardEngine($0) }
                for tab in blank { _ = try? commander.applyBrowserCommand(.closeTab(spaceId: space.id, tabId: tab.id)) }
            }
        }
        return (space, context.windows.windows(showing: space.id).first)
    }

    /// The Agents space of `profileId` if there is one: unlike `agentSpace(in:)`, never created.
    func agentsSpace(in profileId: UUID) -> Space? {
        guard let context, let spaces = context.spaceManager else { return nil }
        return context.settingsStore?.agentsSpaceIds.lazy.compactMap(spaces.space(with:)).first { $0.profileId == profileId }
    }

    /// The id of the session's Agents space if there is one, never created: a refresh must not create
    /// a space, nor drop every tab while no window is open.
    func agentsSpaceId(of session: AgentSession) -> UUID? {
        followConversation(session)
        if let spaceId = session.conversationSpaceId { return spaceId }
        guard let profileId = session.profileId ?? context?.settingsStore?.get(Self.agentsProfileKey).flatMap(UUID.init(uuidString:)) else { return nil }
        return agentsSpace(in: profileId)?.id
    }

    /// The folder of the task the session last named in the Agents space of its profile, created with its first tab.
    func agentFolder(for session: AgentSession, create: Bool) throws -> (folderId: UUID?, space: Space, host: MainWindowController?) {
        let (space, host) = try agentSpace(for: session)
        if let id = session.folders[session.title], tabFolder(id, in: space.id) != nil { return (id, space, host) }
        guard create, let commander = host ?? context?.windows.activeWindow else { return (nil, space, host) }
        let folder = TabFolder(spaceId: space.id, name: folderName(for: session), color: "#6a56ee", isAgentOwned: true)
        _ = try commander.applyBrowserCommand(.createFolder(spaceId: space.id, folder: folder, section: .unpinned))
        session.folders[session.title] = folder.id
        return (folder.id, space, host)
    }

    /// The conversation's private space, for tabs that share no cookie or storage with any other tab and
    /// leave nothing behind: its data lives in memory and goes with the space when the agent leaves.
    func isolatedSpace(for session: AgentSession, create: Bool) throws -> (space: Space, host: MainWindowController?)? {
        guard let context, let spaces = context.spaceManager else { throw AgentToolError("Lilo is not ready yet") }
        if let space = spaces.space(with: session.isolatedSpaceId) { return (space, context.windows.windows(showing: space.id).first) }
        guard create else { return nil }
        guard let commander = context.windows.activeWindow else { throw AgentToolError("Open a Lilo window so agents can work in it", code: "needs_user") }
        let space = try spaces.createSpace(
            name: folderName(for: session), icon: "🕶️", color: "#6a56ee", profileId: try agentsProfileId(), isPrivate: true
        )
        context.browserState.storeSpace(id: space.id, snapshot: commander.restoredSpaceSnapshot(for: space))
        session.isolatedSpaceId = space.id
        return (space, nil)
    }

    /// Isolated tabs of the conversation, in sidebar order.
    func isolatedTabs(of session: AgentSession) -> [Tab] {
        session.isolatedSpaceId.map { tabs(inFolder: nil, spaceId: $0) } ?? []
    }

    /// The space manager's delete: it discards the space's engines and releases its in-memory store.
    func dropIsolatedSpace(of session: AgentSession) {
        guard let id = session.isolatedSpaceId else { return }
        session.isolatedSpaceId = nil
        try? context?.spaceManager?.deleteSpace(id: id)
    }

    /// The task the agent gave, else its project with the client's name, else that name and the time it came.
    private func folderName(for session: AgentSession) -> String {
        if let title = session.title { return title }
        let client = Self.displayName(session.clientName)
        if let project = session.projectName { return "\(client) - \(project)" }
        return "\(client) - \(session.connectedAt.formatted(date: .omitted, time: .shortened))"
    }

    /// Follows a new title or project name.
    func renameFolder(of session: AgentSession) {
        guard session.conversationSpaceId == nil else { return }
        guard let context, let folderId = session.folders[session.title], let (space, host) = try? agentSpace(for: session),
              let folder = tabFolder(folderId, in: space.id), let commander = host ?? context.windows.activeWindow else { return }
        _ = try? commander.applyBrowserCommand(.updateFolder(
            spaceId: space.id, folderId: folderId, name: folderName(for: session), color: folder.color, isCollapsed: folder.isCollapsed
        ))
    }

    /// A conversation that ended takes its folders and tabs along: nobody drives them any more. While a
    /// window shows its Agents space they stay under the user's eyes, until the next run's cleanup.
    func dropFolders(of session: AgentSession) {
        // A conversation's folder is the conversation's: it outlives the agent's connection.
        guard session.conversationSpaceId == nil, let context, let spaceId = agentsSpaceId(of: session) else { return }
        for folderId in session.folders.values where tabFolder(folderId, in: spaceId) != nil {
            let tabs = tabs(inFolder: folderId, spaceId: spaceId)
            if let host = context.windows.windows(showing: spaceId).first {
                if tabs.isEmpty { _ = try? host.applyBrowserCommand(.deleteFolder(spaceId: spaceId, folderId: folderId)) }
                continue
            }
            guard let commander = context.windows.activeWindow else { return }
            endedTabNumbers.formUnion(tabs.compactMap { tabNumbers[$0.id] })
            _ = try? commander.applyBrowserCommand(.deleteFolderWithTabs(spaceId: spaceId, folderId: folderId))
        }
    }

    /// A new tab of the folder: through the window showing the space, else straight into the space's
    /// state with its own engine, which a window showing the space later takes over.
    /// `nativeConfiguration` is a popup's, from WebKit, which loads it.
    func createTab(
        inFolder folderId: UUID?, space: Space, host: MainWindowController?, url: URL? = nil, nativeConfiguration: WKWebViewConfiguration? = nil
    ) throws -> Tab {
        let existing = tabs(inFolder: folderId, spaceId: space.id)
        let index = existing.count
        // A folder unfolds for its first page, which then shows under the agent that opened it; folded
        // again by the user, it stays folded.
        if let folderId, !existing.contains(where: { $0.kind != .agent }), tabFolder(folderId, in: space.id)?.isCollapsed == true {
            _ = try? (host ?? context?.windows.activeWindow)?.applyBrowserCommand(
                .setFolderCollapsed(spaceId: space.id, folderId: folderId, isCollapsed: false)
            )
        }
        if let host {
            guard let tab = host.createTabStateFirst(
                url: url, activate: false, nativeConfiguration: nativeConfiguration, sidebarParentFolderId: folderId, sidebarSection: .unpinned,
                sidebarIndex: index
            ) else { throw AgentToolError("Could not create a tab") }
            if let engine = host.tabManager.engineTab(for: tab.id) { attach(engine, to: host) }
            return tab
        }
        guard let commander = context?.windows.activeWindow else { throw AgentToolError("Open a Lilo window so agents can work in it", code: "needs_user") }
        // A blank tab that runs on Stitch gets its page on first use, as the user's do.
        let engine = url == nil && nativeConfiguration == nil && commander.context.stitchTabs.isEnabled
            ? nil : try makeHiddenEngine(tabId: nil, space: space, nativeConfiguration: nativeConfiguration, commander: commander)
        let tab = Tab(id: engine?.id ?? UUID(), url: url, spaceId: space.id)
        _ = try commander.applyBrowserCommand(.createTab(spaceId: space.id, tab: tab, activate: false))
        if let folderId {
            _ = try commander.applyBrowserCommand(.moveSidebarItem(
                spaceId: space.id, kind: .tab, itemId: tab.id, parentFolderId: folderId, section: .unpinned, insert: .index(index)
            ))
        }
        if let url, nativeConfiguration == nil { engine?.loadURL(url) }
        return tab
    }

    /// A link or popup an agent's page opened: a new tab beside the opener, in its folder or its isolated
    /// space, unshown. A popup's tab gives back its web view, so the page keeps its `window.opener` and handle.
    @discardableResult
    func openTab(from opener: WKWebViewTab, url: URL?, configuration: WKWebViewConfiguration? = nil) -> WKWebView? {
        guard let context, let (spaceId, tab) = context.browserState.durableTab(for: opener.id),
              tab.groupId != nil || sessions.contains(where: { $0.isolatedSpaceId == spaceId }),
              let space = context.spaceManager?.space(with: spaceId),
              let created = try? createTab(
                  inFolder: tab.groupId, space: space, host: context.windows.windows(showing: spaceId).first, url: url,
                  nativeConfiguration: configuration
              ) else { return nil }
        refreshControlledTabs()
        let engine = context.browserState.liveEngine(forTab: created.id)
        engine?.isOpenedByPage = true
        return engine?.wkWebView
    }

    /// Closes an agent tab through the window showing its space, else straight in its state.
    func closeTab(_ tab: Tab) throws {
        guard let context, let spaceId = context.browserState.owningSpaceId(forTab: tab.id) else { return }
        if let host = context.windows.windows(showing: spaceId).first { return host.closeTabStateFirst(id: tab.id, undoable: false, askingPage: false) }
        guard let commander = context.windows.activeWindow else { throw AgentToolError("Open a Lilo window so agents can work in it", code: "needs_user") }
        context.browserState.discardParkedEngines([tab.id], spaceId: spaceId) { context.discardEngine($0) }
        _ = try commander.applyBrowserCommand(.closeTab(spaceId: spaceId, tabId: tab.id))
        context.stitchTabs.forget(tab.id)
    }

    /// An engine for a tab of a space no window shows, kept with the space's others for the window that
    /// shows the space later. Only navigation state goes to `commander`: the rest of a window's wiring
    /// belongs to that window.
    private func makeHiddenEngine(
        tabId: UUID?, space: Space, nativeConfiguration: WKWebViewConfiguration? = nil, commander: MainWindowController
    ) throws -> WKWebViewTab {
        let context = commander.context
        guard let profileManager = context.profileManager else { throw AgentToolError("Lilo is not ready yet") }
        let dataStore = space.isPrivate
            ? profileManager.ephemeralDataStore(for: space.id)
            : profileManager.dataStore(for: space.profileId)
        let engine = context.engineFactory.createTab(configuration: .init(
            dataStore: dataStore, tabId: tabId, nativeConfiguration: nativeConfiguration, profileId: space.profileId
        ))
        context.browserState.storeHiddenEngine(engine, tabId: engine.id, spaceId: space.id)
        engine.delegate = commander
        attach(engine, to: nil)
        return engine
    }

    /// Open tabs of a folder, or of the space's top level for nil, in sidebar order.
    func tabs(inFolder folderId: UUID?, spaceId: UUID) -> [Tab] {
        guard let browserState = context?.browserState else { return [] }
        return browserState.core(spaceId)?.children(of: folderId, inSpace: spaceId).compactMap { item in
            guard item.kind == .tab, let tab = browserState.durableTab(for: item.itemId)?.tab, !tab.isClosed else { return nil }
            return tab
        } ?? []
    }

    func number(for tabId: UUID) -> Int {
        if let number = tabNumbers[tabId] { return number }
        tabNumbers[tabId] = nextTabNumber
        nextTabNumber += 1
        return nextTabNumber - 1
    }

    /// A tab of the session's folders or isolated space by its number, with its space and the window showing it.
    func sessionTab(_ number: Any?, session: AgentSession) throws -> (tab: Tab, number: Int, space: Space, host: MainWindowController?) {
        // Stop and disconnect end what is still running too, a batch's next step included.
        guard !session.connection.isClosed else { throw AgentToolError("The agent was stopped") }
        guard let number = (number as? NSNumber)?.intValue ?? (number as? String).flatMap(Int.init) else {
            throw AgentToolError("tabId is required")
        }
        var (space, host) = try agentSpace(for: session)
        var found = session.folders.values.flatMap { tabs(inFolder: $0, spaceId: space.id) }.first { $0.kind != .agent && tabNumbers[$0.id] == number }
        if found == nil, let isolated = try isolatedSpace(for: session, create: false),
           let tab = isolatedTabs(of: session).first(where: { tabNumbers[$0.id] == number }) {
            (found, space, host) = (tab, isolated.space, isolated.host)
        }
        guard let tab = found else {
            if endedTabNumbers.contains(number) {
                throw AgentToolError("""
                    Tab \(number) closed with the conversation that opened it, whose connection to Lilo ended (lilo-mcp quit \
                    or stayed away over 35 s): use tabs_create_mcp for a new one
                    """)
            }
            throw AgentToolError("Tab \(number) not found: use tabs_context_mcp to list your tabs")
        }
        return (tab, number, space, host)
    }

    /// The tab's Stitch view when the tab runs on Stitch, as the user's tabs of its site do, made for it on first use;
    /// nil for a tab on WebKit. A space no window shows has its views bound to the active window, as its hidden engines.
    func stitchTab(_ number: Any?, session: AgentSession) throws -> (tab: Tab, view: StitchTabView, manager: TabManager?)? {
        let (tab, _, space, host) = try sessionTab(number, session: session)
        guard let context, tab.kind == .web, !space.isPrivate || space.id == session.isolatedSpaceId,
              host?.tabManager.engineTab(for: tab.id) == nil, context.browserState.engine(tabId: tab.id, spaceId: space.id) == nil else { return nil }
        let stitchTabs = context.stitchTabs
        var view = stitchTabs.view(for: tab.id)
        if view == nil {
            guard stitchTabs.runsOnStitch(tab.id), !stitchTabs.prefersWebKit(tab.url), tab.url?.scheme?.lowercased() != "chrome-extension" else { return nil }
            if let host {
                view = host.tabManager.ensureStitchView(forTabId: tab.id)
            } else if let profileManager = context.profileManager, let commander = context.windows.activeWindow {
                let dataStore = space.isPrivate ? profileManager.ephemeralDataStore(for: space.id) : profileManager.dataStore(for: space.profileId)
                view = stitchTabs.ensureView(for: tab.id, dataStore: dataStore)
                if let view {
                    commander.bindStitchView(view)
                    if let url = tab.url { view.load(url) }
                }
            }
        }
        guard let view else { return nil }
        // Unshown, it lays out at the agent's default viewport.
        if unsafe view.window == nil, view.frame.size != AgentStitch.viewport { view.setFrameSize(AgentStitch.viewport) }
        session.actedOn[tab.id] = Date()
        return (tab, view, host?.tabManager)
    }

    /// A tab of the session's folder by its number, with a live engine attached to a window.
    /// A tab whose page stopped responding fails at once with `needs_user` (the user waits, reloads or closes
    /// it), unless `evenUnresponsive`.
    func agentTab(_ number: Any?, session: AgentSession, evenUnresponsive: Bool = false) throws -> (tab: Tab, engine: WKWebViewTab) {
        let (tab, number, space, host) = try sessionTab(number, session: session)
        // A tab whose engine was let go (its folder moved to another profile) gets a new one, unshown.
        guard let engine = try host?.tabManager.ensureLiveEngine(forTabId: tab.id)
            ?? context?.windows.window(forTab: tab.id)?.tabManager.engineTab(for: tab.id)
            ?? context?.browserState.engine(tabId: tab.id, spaceId: space.id)
            ?? context?.windows.activeWindow.map({ commander in
                let engine = try makeHiddenEngine(tabId: tab.id, space: space, commander: commander)
                if let url = tab.url { engine.loadURL(url) }
                return engine
            }) else {
            throw AgentToolError("Tab \(number) is unloaded")
        }
        // Every tool reaches a tab through here: none touches the user's private browsing, only the agent's own isolated space.
        guard !engine.isPrivateBrowsing || space.id == session.isolatedSpaceId else {
            throw AgentToolError("Tab \(number) is a private tab: agents never read or act on private browsing")
        }
        // A replacement engine (its page was lost, its folder moved to another profile) has none of the
        // agent's hooks, though it inherits the tab's flag: the refresh only acts on changes.
        if !engine.isAgentControlled || captures[tab.id]?.webView !== engine.wkWebView { controlledTabIds.remove(tab.id) }
        refreshControlledTabs()
        attach(engine, to: host)
        session.actedOn[tab.id] = Date()
        guard engine.wake() else { throw AgentToolError("Tab \(number) crashed: close it and open a new one") }
        guard evenUnresponsive || !engine.isUnresponsive else {
            throw AgentToolError("""
                Tab \(number) is not responding: its page is stuck. Ask the user to wait, reload or close it in Lilo, \
                or close it with tabs_close_mcp
                """, code: "needs_user")
        }
        return (tab, engine)
    }

    /// Under the shown tab when a window shows the space; otherwise in the parking window. A view another
    /// window shows stays there. With occlusion detection off, and no hidden-page throttling while the agent
    /// drives the tab, the page renders and runs timers at full rate though nobody sees it, until it sleeps: what
    /// the agent measures in it is not the throttling of a hidden page.
    func attach(_ engine: WKWebViewTab, to host: MainWindowController?) {
        let parked = unsafe engine.view.window === parkingWindow
        engine.setWindowOcclusionDetection(false)
        if let host {
            guard unsafe engine.view.window == nil || parked else { return }
            engine.fitView(in: host.contentContainerView.bounds)
            engine.view.isHidden = false
            host.contentContainerView.addSubview(engine.view, positioned: .below, relativeTo: nil)
        } else if unsafe engine.view.window == nil {
            engine.fitView(in: parkingWindow.contentView?.bounds ?? .zero)
            engine.view.isHidden = false
            parkingWindow.contentView?.addSubview(engine.view)
        }
    }

    /// A tab the agent left alone `sleepDelay`, parked or covered by the shown tab, stops drawing: WebKit sees it hidden, so
    /// its animation frames stop, while its scripts, timers and network keep running, throttled. Nobody sees it, and the agent mostly thinks.
    func sleepWhenIdle(tabNumber: Int) {
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.sleepDelay) { [weak self] in
            guard let self, let id = tabNumbers.first(where: { $0.value == tabNumber })?.key, !profilingTabIds.contains(id),
                  !sessions.contains(where: { $0.tabCalls.values.contains { $0.tab == tabNumber } }),
                  let lastActed = sessions.compactMap({ $0.actedOn[id] }).max(), Date().timeIntervalSince(lastActed) >= Self.sleepDelay - 0.1,
                  let engine = context?.browserState.liveEngine(forTab: id), engine.isAgentControlled else { return }
            let parked = unsafe engine.view.window === parkingWindow
            // A share's frame ferry, a PiP window's page and an open inspector all need the covered view drawn.
            let covered = !parked && !engine.isTabShareSource && !engine.isWebInspectorVisible && context?.windows.windows.contains {
                unsafe $0.contentContainerView === engine.view.superview && !$0.displayedTabIds.contains(id)
                    && $0.documentPiP.openerId != id && $0.awaitingDocumentPiP !== engine
            } == true
            guard parked || covered else { return }
            engine.setWindowOcclusionDetection(true)
            // WebKit reads the setting at its next visibility check only: hiding the view runs one. A covered view stays
            // hidden, as the tab switch leaves an outgoing tab, until the agent wakes it.
            engine.view.isHidden = true
            if parked { engine.view.isHidden = false }
            engine.isAgentSleeping = true
            sleepingTabIds.insert(id)
        }
    }

    /// Back at full rate before a tool acts: WebKit hears the page is visible again before the tool reads or clicks it.
    func wake(tabNumber: Int) async {
        guard let id = tabNumbers.first(where: { $0.value == tabNumber })?.key, sleepingTabIds.remove(id) != nil,
              let engine = context?.browserState.liveEngine(forTab: id) else { return }
        engine.isAgentSleeping = false
        engine.setWindowOcclusionDetection(false)
        engine.view.isHidden = true
        engine.view.isHidden = false
        let webView = engine.wkWebView
        let selector = NSSelectorFromString("_doAfterActivityStateUpdate:")
        guard webView.responds(to: selector) else { return }
        typealias After = @convention(c) (AnyObject, Selector, @escaping @convention(block) () -> Void) -> Void
        await withCheckedContinuation { continuation in
            unsafe unsafeBitCast(webView.method(for: selector), to: After.self)(webView, selector) { continuation.resume() }
        }
    }

    /// The name of the agent driving `tabId`, as people know it.
    private func agentName(forTab tabId: UUID) -> String {
        let owner = sessions.first { session in
            guard session.isAuthorized else { return false }
            if isolatedTabs(of: session).contains(where: { $0.id == tabId }) { return true }
            guard let spaceId = agentsSpaceId(of: session) else { return false }
            return session.folders.values.contains { tabs(inFolder: $0, spaceId: spaceId).contains { $0.id == tabId } }
        }
        return owner.map { Self.displayName($0.clientName) } ?? "Agent".localized
    }

    /// Flags every tab in the folder of a connected client, and releases tabs that left one, even when
    /// no window shows the agent space any more.
    func refreshControlledTabs() {
        guard let context else { return }
        var controlled: Set<UUID> = []
        for session in sessions where session.isAuthorized {
            controlled.formUnion(isolatedTabs(of: session).map(\.id))
            guard let spaceId = agentsSpaceId(of: session) else { continue }
            for folderId in session.folders.values { controlled.formUnion(tabs(inFolder: folderId, spaceId: spaceId).map(\.id)) }
        }
        for id in controlled.symmetricDifference(controlledTabIds) {
            let isControlled = controlled.contains(id)
            let owner = context.windows.window(forTab: id)
            let engine = owner?.tabManager.engineTab(for: id)
                ?? context.browserState.owningSpaceId(forTab: id).flatMap { context.browserState.engine(tabId: id, spaceId: $0) }
            engine?.isAgentControlled = isControlled
            _ = context.browserState.updateTab(id: id) { $0.isAgentControlled = isControlled }
            captures.removeValue(forKey: id)?.stop()
            if let inspector = inspectors.removeValue(forKey: id) {
                inspectorReleases[id] = Task { [weak self] in
                    await inspector.release()
                    self?.inspectorReleases[id] = nil
                }
            }
            recordings[id] = nil
            recordingTabs.remove(id)
            engine?.agentDialogHandler = nil
            guard let engine else { continue }
            guard isControlled else {
                // Undo resize_window, and stop rendering a page nobody looks at any more.
                engine.setWindowOcclusionDetection(true)
                sleepingTabIds.remove(id)
                engine.isAgentSleeping = false
                profilingTabIds.remove(id)
                AgentFrameView.remove(from: engine.wkWebView)
                if unsafe engine.view.window === parkingWindow { engine.view.removeFromSuperview() }
                engine.agentViewport = nil
                engine.view.autoresizingMask = [.width, .height]
                if let container = unsafe engine.view.superview { engine.view.frame = container.bounds }
                if let host = context.windows.windows.first(where: { unsafe $0.contentContainerView === engine.view.superview }),
                   !host.displayedTabIds.contains(id) {
                    engine.view.removeFromSuperview()
                }
                continue
            }
            // One size wherever the view goes (the user's window or the parking one): a screenshot's
            // coordinates still hold at the next click.
            if engine.agentViewport == nil {
                engine.agentViewport = parkingWindow.contentView?.bounds.size
                if engine.pageZoom != 1 { engine.setPageZoom(1) }
                if let container = unsafe engine.view.superview { engine.fitView(in: container.bounds) }
            }
            AgentFrameView.show(on: engine.wkWebView, agentName: agentName(forTab: id))
            let capture = AgentCapture(webView: engine.wkWebView)
            captures[id] = capture
            // Checked at each dialog: a tab dragged out of its folder must not keep answering for the user.
            engine.agentDialogHandler = { [weak self, weak engine, weak capture] text in
                self?.refreshControlledTabs()
                guard engine?.isAgentControlled == true else { return false }
                capture?.note(text)
                return true
            }
        }
        controlledTabIds = controlled
    }

    /// The session's folders in its Agents space: an agent only connected, idle or not, has none, and one
    /// the user deleted no longer counts.
    func agentsSpaceFolders(of session: AgentSession) -> [TabFolder] {
        guard session.isAuthorized, let spaceId = agentsSpaceId(of: session) else { return [] }
        return session.folders.values.compactMap { tabFolder($0, in: spaceId) }
    }

    /// Moves the session's folders in `source` to `target`, another profile's Agents space: their tabs leave
    /// their engines behind and load again there, with that profile's sign-ins.
    func moveFolders(of session: AgentSession, from source: Space, to target: Space) throws {
        guard let context else { return }
        for folderId in session.folders.values where tabFolder(folderId, in: source.id) != nil {
            let ids = Set(tabs(inFolder: folderId, spaceId: source.id).map(\.id))
            // The tabs get new engines: an inspector kept on a web view that outlives the move answers nothing.
            for id in ids { inspectors.removeValue(forKey: id)?.disconnect() }
            if let host = context.windows.windows(showing: source.id).first {
                try host.moveToSpace(.folder, id: folderId, targetSpaceId: target.id)
                continue
            }
            guard let commander = context.windows.activeWindow else { throw AgentToolError("Open a Lilo window so agents can work in it", code: "needs_user") }
            context.browserState.discardParkedEngines(ids, spaceId: source.id) { context.discardEngine($0) }
            _ = try commander.applyBrowserCommand(.moveFolderToSpace(
                folderId: folderId, sourceSpaceId: source.id, targetSpaceId: target.id, allowsPinnedTabs: true
            ))
        }
    }

    private func tabFolder(_ id: UUID, in spaceId: UUID) -> TabFolder? {
        context?.browserState.folders(of: spaceId).first { $0.id == id }
    }
}
