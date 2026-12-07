// Tab, folder, sidebar, download and history context menus.

import AppKit

enum TabContextMenuAction: Equatable {
    case createFolderFromTab
    case removeBookmark
    case removePinned
}

enum TabContextMenuActions {
    static func forTab(_ tab: Tab) -> [TabContextMenuAction] {
        var actions: [TabContextMenuAction] = []
        if !tab.isBookmarked {
            actions.append(.createFolderFromTab)
        }
        if tab.isClosed && tab.isBookmarked {
            actions.append(.removeBookmark)
        } else if tab.isClosed && tab.isPinned {
            actions.append(.removePinned)
        }
        return actions
    }

    /// The space's folders in sidebar order with their nesting depth. A locked folder hides its
    /// whole subtree and a split only takes its own panes, so neither can receive a tab.
    static func folderTargets(treeItems: [TabTreeItem], folders: [TabFolder]) -> [(folder: TabFolder, depth: Int)] {
        let foldersById = Dictionary(uniqueKeysWithValues: folders.map { ($0.id, $0) })
        let children = Dictionary(grouping: treeItems.filter { $0.kind == .folder }, by: \.parentFolderId)
        var targets: [(folder: TabFolder, depth: Int)] = []
        func visit(_ items: [TabTreeItem], depth: Int) {
            for item in items.sorted(by: { $0.sortOrder < $1.sortOrder }) {
                guard let folder = foldersById[item.itemId], !folder.isSplit, !folder.isLocked else { continue }
                targets.append((folder, depth))
                visit(children[folder.id] ?? [], depth: depth + 1)
            }
        }
        let roots = children[nil] ?? []
        visit(roots.filter { $0.section == .pinned }, depth: 0)
        visit(roots.filter { $0.section == .unpinned }, depth: 0)
        return targets
    }
}

/// A menu item that runs a closure, so a menu built on the fly needs no selector and payload per entry.
final class ClosureMenuItem: NSMenuItem {
    private let handler: () -> Void

    init(title: String, handler: @escaping () -> Void) {
        self.handler = handler
        super.init(title: title, action: #selector(run), keyEquivalent: "")
        target = self
    }

    @available(*, unavailable)
    required init(coder: NSCoder) { fatalError("init(coder:) is not supported") }

    @objc private func run() { handler() }
}

@MainActor
extension NSMenu {
    @discardableResult
    func addItem(_ title: String, icon: MenuIcon? = nil, handler: @escaping () -> Void) -> NSMenuItem {
        let item = ClosureMenuItem(title: title, handler: handler)
        item.image = icon?.image
        addItem(item)
        return item
    }
}

extension MainWindowController {
    /// Pops `menu` up in the window's content view, anchored to the bridge-provided rect
    /// (or the fallback top-left anchor when nil).
    func presentContextMenu(_ menu: NSMenu, anchorRect: NSRect?) {
        guard let window, let hostView = window.contentView else { return }
        let r = appKitRect(forBridgeRect: anchorRect, in: hostView)
        menu.showItemImages()
        menu.popUp(positioning: nil, at: NSPoint(x: r.minX, y: max(12, r.minY - 6)), in: hostView)
    }

    /// The tabs' URLs on the pasteboard, one per line, in the order given.
    private func copyTabLinks(_ tabIds: [UUID]) {
        let urls = tabIds.compactMap { tabManager.tab(for: $0)?.url?.absoluteString }.filter { !$0.isEmpty }
        guard !urls.isEmpty else { return }
        NSPasteboard.general.clearContents()
        let didCopy = NSPasteboard.general.setString(urls.joined(separator: "\n"), forType: .string)
        bridgeRouter.send(event: didCopy ? "urlCopied" : "urlCopyFailed")
    }

    /// A copy-links entry, greyed while none of the tabs has a URL.
    private func addCopyLinksItem(to menu: NSMenu, title: String, tabIds: [UUID]) {
        let item = menu.addItem(title.localized, icon: .copyLink) { self.copyTabLinks(tabIds) }
        if !tabIds.contains(where: { tabManager.tab(for: $0)?.url != nil }) { item.action = nil }
    }

    /// The folder's tabs in sidebar order, minus the subtree of a locked subfolder, which a copy must not reveal.
    private func folderTabIds(for folder: TabFolder) -> [UUID] {
        let rows = context.browserState.core(folder.spaceId)?.tabs(inFolder: folder.id, inSpace: folder.spaceId, fields: ["isHidden"]) ?? []
        return rows.compactMap { $0["isHidden"] as? Bool == true ? nil : ($0["id"] as? String).flatMap(UUID.init(uuidString:)) }
    }

    // MARK: - Tab Context Menu

    func showTabContextMenu(tabId: String, selectedIds: [String] = [], anchorRect: NSRect?) {
        guard let uuid = UUID(uuidString: tabId),
              let context = tabManager.context(for: uuid) else { return }
        let tab = context.tab
        let spaceId = context.spaceId
        // Right-click inside a multi-selection: the menu applies to the whole set, as in Chrome.
        let selection = selectedIds.compactMap(UUID.init(uuidString:))
        if selection.count > 1, selection.contains(uuid) {
            showMultiTabContextMenu(tabIds: selection, spaceId: spaceId, anchorRect: anchorRect)
            return
        }
        let togglePin = { self.applyContextMenuStateCommands([.setPinned(spaceId: spaceId, tabId: uuid, isPinned: !tab.isPinned)]) }
        let toggleBookmark = {
            self.applyContextMenuStateCommands([.setBookmarked(spaceId: spaceId, tabId: uuid, isBookmarked: !tab.isBookmarked)])
        }

        let menu = NSMenu()
        if tab.isPinned || tab.isBookmarked {
            let homeURL = (tab.homeURL ?? tab.url)?.absoluteString ?? ""
            menu.addItem("Edit...".localized, icon: .edit) { self.bridgeRouter.send(event: "beginTabEdit", data: ["id": tabId, "homeURL": homeURL]) }
            if let home = tab.homeURL, tab.url != nil, !tab.matchesHomeURL(tab.url) {
                menu.addItem("Back to Home Page".localized, icon: .home) { self.tabManager.load(home, inTab: uuid) }
            }
        }
        let actions = TabContextMenuActions.forTab(tab)
        if actions.contains(.createFolderFromTab) {
            menu.addItem("Create Folder from Tab".localized, icon: .newFolder) { self.createFolder(from: tab, spaceId: spaceId) }
        }
        if !tab.isBookmarked {
            let folderMenu = NSMenu(title: "Move to Folder".localized)
            addMoveToFolderItems(to: folderMenu, tabId: uuid, spaceId: spaceId)
            if !folderMenu.items.isEmpty {
                let item = menu.addItem(withTitle: folderMenu.title, action: nil, keyEquivalent: "")
                item.image = MenuIcon.moveToFolder.image
                item.submenu = folderMenu
            }
        }
        if !tab.isClosed, spaceId == tabManager.currentSpaceId {
            let spaceMenu = NSMenu(title: "Move to Space".localized)
            addMoveToSpaceItems(to: spaceMenu, tabIds: [uuid])
            if !spaceMenu.items.isEmpty {
                let item = menu.addItem(withTitle: spaceMenu.title, action: nil, keyEquivalent: "")
                item.image = MenuIcon.moveToSpace.image
                item.submenu = spaceMenu
            }
        }
        if !menu.items.isEmpty { menu.addItem(.separator()) }
        if tab.kind == .terminal, tabManager.terminalHost.isBusy(uuid), self.context.settingsStore?.get("terminalPreventSleep") != "false" {
            menu.addItem("Keep Awake Until Done".localized, icon: .keepAwake) { self.context.powerKeeper.keepAwakeUntilDone(uuid) }
            menu.addItem(.separator())
        }
        if tab.isBookmarked && !tab.isPinned {
            menu.addItem("Unbookmark Tab".localized, icon: .unbookmark, handler: toggleBookmark)
            menu.addItem("Pin Tab".localized, icon: .pin, handler: togglePin)
        } else {
            menu.addItem("Bookmark Tab".localized, icon: .bookmark, handler: toggleBookmark)
            menu.addItem((tab.isPinned ? "Unpin Tab" : "Pin Tab").localized, icon: tab.isPinned ? .unpin : .pin, handler: togglePin)
        }
        if let groupId = tab.groupId, let folder = tabManager.folder(id: groupId), folder.isSplit {
            menu.addItem("Separate Split View".localized, icon: .separateSplit) {
                self.applyContextMenuStateCommands([.deleteFolder(spaceId: folder.spaceId, folderId: groupId)])
            }
        } else if !tab.isClosed, !tab.isBookmarked, let active = tabManager.activeTab, active.id != uuid {
            // A full split refuses a new pane: show the action greyed with the reason as its tooltip.
            let splitIsFull = (tabManager.activeSplit?.layout.paneIds.count ?? 0) >= SplitLayout.maxPanes
            let item = menu.addItem("Open in Split View".localized, icon: .openInSplit) { self.splitTab(uuid, at: nil, vertical: false, before: false) }
            if splitIsFull {
                item.action = nil
                item.toolTip = unsafe String(format: "Split view is full (%lld panes)".localized, SplitLayout.maxPanes)
            }
        }
        if tab.kind == .web {
            menu.addItem((tab.isMuted ? "Unmute Tab" : "Mute Tab").localized, icon: tab.isMuted ? .unmute : .mute) { self.tabManager.setTabMuted(id: uuid, muted: !tab.isMuted) }
        }
        if tab.kind == .web {
            let neverSleep = menu.addItem("Never Sleep".localized, icon: .neverSleep) {
                self.applyContextMenuStateCommands([.setNeverSleep(spaceId: spaceId, tabId: uuid, neverSleep: !tab.neverSleep)])
            }
            neverSleep.state = tab.neverSleep ? .on : .off
        }
        addCopyLinksItem(to: menu, title: "Copy URL", tabIds: [uuid])
        // An item without an action is greyed out.
        let duplicate = menu.addItem("Duplicate Tab".localized, icon: .duplicate) { self.duplicateTab(tab) }
        if tab.url == nil { duplicate.action = nil }
        if !tab.isClosed, self.context.settingsStore?.singleWindow != true {
            menu.addItem("Move to New Window".localized, icon: .newWindow) { self.moveTabToNewWindow(uuid) }
        }
        if tab.kind == .web, let url = tab.url, case let host = LiloCore.siteHost(of: url.absoluteString), !host.isEmpty {
            unsafe menu.addItem(String(format: "Show History for %@".localized, host), icon: .history) {
                self.focusChrome()
                self.bridgeRouter.send(event: "openHistory", data: ["host": host])
            }
        }
        menu.addItem(.separator())
        if actions.contains(.removeBookmark) {
            menu.addItem("Remove Bookmark".localized, icon: .unbookmark, handler: toggleBookmark)
        } else if actions.contains(.removePinned) {
            menu.addItem("Remove Pinned Tab".localized, icon: .unpin, handler: togglePin)
        } else {
            menu.addItem("Close Tab".localized, icon: .close) { self.closeTabStateFirst(id: uuid) }
        }
        let closeOthers = menu.addItem("Close Other Tabs".localized, icon: .closeOthers) { self.closeOtherTabs(keeping: tab) }
        // Two fields per tab: decoding the space's whole tabs is the menu's biggest cost.
        let others = tabManager.currentSpaceId.flatMap { space in
            self.context.browserState.core(space)?.tabFields(inSpace: space, ["isPinned", "isBookmarked"])
        } ?? [:]
        if !others.contains(where: { $0.key != uuid && $0.value["isPinned"] as? Bool != true && $0.value["isBookmarked"] as? Bool != true }) {
            closeOthers.action = nil
        }

        presentContextMenu(menu, anchorRect: anchorRect)
    }

    /// The menu of a multi-tab selection: the same actions as a single tab's, applied to the whole set.
    private func showMultiTabContextMenu(tabIds: [UUID], spaceId: UUID, anchorRect: NSRect?) {
        // `context(for:)` resolves only tabs of the current Space: a selection never reaches into another.
        let tabs = tabIds.compactMap { tabManager.context(for: $0)?.tab }.filter { !$0.isClosed }
        guard tabs.count > 1 else { return }
        let menu = NSMenu()
        let unpinned = tabs.filter { !$0.isPinned }
        if !unpinned.isEmpty {
            unsafe menu.addItem(String(format: "Pin %d Tabs".localized(count: unpinned.count), unpinned.count), icon: .pin) {
                self.applyContextMenuStateCommands(unpinned.map { .setPinned(spaceId: spaceId, tabId: $0.id, isPinned: true) })
            }
        }
        let unbookmarked = tabs.filter { !$0.isBookmarked }
        if !unbookmarked.isEmpty {
            unsafe menu.addItem(String(format: "Bookmark %d Tabs".localized(count: unbookmarked.count), unbookmarked.count), icon: .bookmark) {
                self.applyContextMenuStateCommands(unbookmarked.map { .setBookmarked(spaceId: spaceId, tabId: $0.id, isBookmarked: true) })
            }
        }
        addCopyLinksItem(to: menu, title: "Copy All URLs", tabIds: tabs.map(\.id))
        let spaceMenu = NSMenu(title: "Move Tabs to Space".localized)
        addMoveToSpaceItems(to: spaceMenu, tabIds: tabs.map(\.id))
        if !spaceMenu.items.isEmpty {
            let item = menu.addItem(withTitle: spaceMenu.title, action: nil, keyEquivalent: "")
            item.image = MenuIcon.moveToSpace.image
            item.submenu = spaceMenu
        }
        if !menu.items.isEmpty { menu.addItem(.separator()) }
        unsafe menu.addItem(String(format: "Close %d Tabs".localized(count: tabs.count), tabs.count), icon: .close) {
            self.closeTabsAsOne(tabs, spaceId: spaceId)
        }
        presentContextMenu(menu, anchorRect: anchorRect)
    }

    /// The folder takes the tab's place, inside the tab's folder when there is room for one more level.
    private func createFolder(from tab: Tab, spaceId: UUID) {
        let section: TabTreeItem.Section = tab.isPinned ? .pinned : .unpinned
        let folder = TabFolder(spaceId: spaceId, name: "New Folder".localized, color: "#5865f2")
        var parentFolderId: UUID?
        if let groupId = tab.groupId, let folders = context.browserState.core(spaceId)?.folderItems(of: spaceId),
           folders.first(where: { $0.item.itemId == groupId })?.folder.isSplit == false, LiloCore.canNestFolder(in: groupId, among: folders) {
            parentFolderId = groupId
        }
        let item = context.browserState.core(spaceId)?.treeItem(ofTab: tab.id)
        let folderIndex = item.flatMap { $0.parentFolderId == parentFolderId && $0.section == section ? $0.sortOrder : nil } ?? 0
        applyContextMenuStateCommands([
            .createFolder(spaceId: spaceId, folder: folder, section: section, parentFolderId: parentFolderId),
            .moveSidebarItem(spaceId: spaceId, kind: .folder, itemId: folder.id, parentFolderId: parentFolderId, section: section, insert: .index(folderIndex)),
            .moveSidebarItem(spaceId: spaceId, kind: .tab, itemId: tab.id, parentFolderId: folder.id, section: section, insert: .index(0))
        ])
    }

    /// The folders the tab can move into, then "Remove from Folder" when it sits in one. Nothing for
    /// a pane of a split, which only holds its own panes.
    func addMoveToFolderItems(to folderMenu: NSMenu, tabId uuid: UUID, spaceId: UUID) {
        let folders = context.browserState.core(spaceId)?.folderItems(of: spaceId) ?? []
        let parentFolderId = (context.browserState.core(spaceId)?.tab(uuid, fields: ["parentFolderId"])?["parentFolderId"] as? String)
            .flatMap(UUID.init(uuidString:))
        guard folders.first(where: { $0.item.itemId == parentFolderId })?.folder.isSplit != true else { return }
        let treeItems = folders.map(\.item)
        let targets = TabContextMenuActions.folderTargets(treeItems: treeItems, folders: folders.map(\.folder))
        for (folder, depth) in targets {
            // Moving into a pinned folder pins the tab, as a drop there does.
            let section = treeItems.first { $0.kind == .folder && $0.itemId == folder.id }?.section ?? .unpinned
            let item = folderMenu.addItem(folder.name) { [weak self] in
                self?.applyContextMenuStateCommands([
                    .moveSidebarItem(spaceId: spaceId, kind: .tab, itemId: uuid, parentFolderId: folder.id, section: section, insert: .index(.max))
                ])
            }
            item.indentationLevel = depth
            if folder.id == parentFolderId {
                item.action = nil
                item.state = .on
            }
        }
        guard let parentFolderId, let folderItem = treeItems.first(where: { $0.kind == .folder && $0.itemId == parentFolderId }) else { return }
        if !targets.isEmpty { folderMenu.addItem(.separator()) }
        folderMenu.addItem("Remove from Folder".localized, icon: .removeFromFolder) { [weak self] in
            self?.applyContextMenuStateCommands([
                .moveSidebarItem(
                    spaceId: spaceId, kind: .tab, itemId: uuid, parentFolderId: folderItem.parentFolderId, section: folderItem.section,
                    insert: .anchored(fallbackIndex: .max, insertBeforeId: nil, insertAfterId: parentFolderId)
                )
            ])
        }
    }

    // MARK: - Download Context Menu

    func showDownloadContextMenu(downloadId: Int, anchorRect: NSRect?, state: String, fileMissing: Bool) {
        let menu = NSMenu()
        func add(_ title: String, _ icon: MenuIcon, _ action: String) {
            menu.addItem(title.localized, icon: icon) { self.bridgeRouter.send(event: "downloadMenuAction", data: ["id": downloadId, "action": action]) }
        }
        // Copied here: the chrome may only write the pasteboard during a user gesture, and a bridge push is none.
        func addCopyURL() {
            menu.addItem("Copy URL".localized, icon: .copyLink) {
                guard let item = try? self.downloadStore?.fetch(id: Int64(downloadId)) else { return }
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(item.url, forType: .string)
            }
        }

        switch state {
        case "inProgress", "paused":
            addCopyURL()
            add("Cancel", .cancel, "cancel")
        case "interrupted":
            if (try? profileContext?.downloads.fetch(id: Int64(downloadId)))?.source != "blob" { add("Retry", .retry, "retry") }
            addCopyURL()
            menu.addItem(.separator())
            add("Remove from List", .removeFromList, "removeFromList")
        default: // complete
            if fileMissing {
                addCopyURL()
                menu.addItem(.separator())
                add("Remove from List", .removeFromList, "removeFromList")
            } else {
                add("Open", .open, "open")
                add("Quick Look", .quickLook, "quickLook")
                add("Show in Finder", .showInFinder, "showInFinder")
                if context.settingsStore?.terminalEnabled != false {
                    menu.addItem("Open in Terminal".localized, icon: .openInTerminal) {
                        guard let item = try? self.downloadStore?.fetch(id: Int64(downloadId)) else { return }
                        self.createTerminalTab(cwd: (item.destinationPath as NSString).deletingLastPathComponent)
                    }
                }
                menu.addItem(.separator())
                addCopyURL()
                add("Delete File", .delete, "deleteFile")
                add("Remove from List", .removeFromList, "removeFromList")
            }
        }

        presentContextMenu(menu, anchorRect: anchorRect)
    }

    /// A History page row's menu; the page acts on the picked item, for the row or the selection it belongs to.
    func showHistoryRowMenu(key: String, url: String, host: String, anchorRect: NSRect?) {
        let menu = NSMenu()
        func add(_ title: String, _ icon: MenuIcon, _ action: String) {
            menu.addItem(title, icon: icon) { self.bridgeRouter.send(event: "historyRowMenuAction", data: ["key": key, "action": action]) }
        }
        add("Open".localized, .open, "open")
        add("Open in New Tab".localized, .openInNewTab, "openInNewTab")
        // Copied here: the chrome may only write the pasteboard during a user gesture, and a bridge push is none.
        menu.addItem("Copy URL".localized, icon: .copyLink) {
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(url, forType: .string)
        }
        menu.addItem(.separator())
        add("Delete".localized, .delete, "delete")
        if !host.isEmpty { unsafe add(String(format: "Delete All from %@…".localized, host), .clearBrowsingData, "deleteSite") }
        presentContextMenu(menu, anchorRect: anchorRect)
    }

    func applyContextMenuStateCommands(_ commands: [BrowserCommand]) {
        do {
            for command in commands {
                try applyBrowserCommand(command)
            }
        } catch {
            Self.logger.error("context menu state command failed: \(error.localizedDescription, privacy: .public)")
        }
    }

    // MARK: - Folder Context Menu

    func showFolderContextMenu(folderId: String, anchorRect: NSRect?) {
        guard let uuid = UUID(uuidString: folderId),
              let folder = tabManager.folder(id: uuid) else { return }
        let spaceId = folder.spaceId

        let menu = NSMenu()
        if folder.isSplit {
            var stacked = false
            if case let .split(vertical, _, _, _)? = folder.splitLayout { stacked = vertical }
            menu.addItem((stacked ? "Arrange Side by Side" : "Arrange Top and Bottom").localized, icon: stacked ? .arrangeSideBySide : .arrangeTopAndBottom) {
                // Turns the outermost cut, which splits the whole area.
                guard let layout = folder.splitLayout?.updatingCut(at: [], { vertical, _ in vertical.toggle() }) else { return }
                self.applyContextMenuStateCommands([.setSplitLayout(spaceId: spaceId, folderId: uuid, layout: layout)])
                self.layoutSplitContent()
            }
            menu.addItem("Separate Split View".localized, icon: .separateSplit) { self.applyContextMenuStateCommands([.deleteFolder(spaceId: spaceId, folderId: uuid)]) }
            addCopyLinksItem(to: menu, title: "Copy All URLs", tabIds: folderTabIds(for: folder))
            presentContextMenu(menu, anchorRect: anchorRect)
            return
        }
        if let conversation = conversationTab(inFolder: folder) {
            showConversationContextMenu(conversation, folder: folder, anchorRect: anchorRect)
            return
        }
        // Every other entry would reveal or release the tabs, deleting included (they stay in the sidebar).
        if folder.isLocked {
            menu.addItem("Unlock Folder…".localized, icon: .unlock) { self.bridgeRouter.send(event: "beginFolderUnlock", data: ["id": folderId]) }
            presentContextMenu(menu, anchorRect: anchorRect)
            return
        }
        menu.addItem((folder.isCollapsed ? "Open Folder" : "Close Folder").localized, icon: folder.isCollapsed ? .openFolder : .closeFolder) {
            self.applyContextMenuStateCommands([.setFolderCollapsed(spaceId: spaceId, folderId: uuid, isCollapsed: !folder.isCollapsed)])
        }
        menu.addItem("Edit Folder".localized, icon: .edit) { self.bridgeRouter.send(event: "editTabFolder", data: ["id": folderId]) }
        if LiloCore.canNestFolder(in: uuid, among: context.browserState.core(spaceId)?.folderItems(of: spaceId) ?? []) {
            menu.addItem("New Folder".localized, icon: .newFolder) { self.createSubfolder(in: folder) }
        }
        addCopyLinksItem(to: menu, title: "Copy All URLs", tabIds: folderTabIds(for: folder))
        menu.addItem(.separator())
        if folder.lock == nil {
            menu.addItem("Lock Folder…".localized, icon: .lock) { self.beginFolderLockSetup(uuid) }
        } else {
            menu.addItem("Change Password…".localized, icon: .changePassword) { Task { await self.changeFolderPassword(folder) } }
            menu.addItem("Remove Lock".localized, icon: .removeLock) { Task { await self.removeFolderLock(folder) } }
        }
        menu.addItem(.separator())
        menu.addItem("Delete Folder".localized, icon: .delete) {
            self.deleteFolderAndContent(folder) { command in
                do {
                    try self.applyBrowserCommand(command)
                    return true
                } catch {
                    Self.logger.error("delete folder failed: \(error.localizedDescription, privacy: .public)")
                    return false
                }
            }
        }
        presentContextMenu(menu, anchorRect: anchorRect)
    }

    /// Opens the parent so the new folder shows, then starts its rename.
    private func createSubfolder(in parent: TabFolder) {
        let folder = TabFolder(spaceId: parent.spaceId, name: "New Folder".localized, color: parent.color)
        var commands: [BrowserCommand] = [.createFolder(spaceId: parent.spaceId, folder: folder, section: .unpinned, parentFolderId: parent.id)]
        if parent.isCollapsed { commands.append(.setFolderCollapsed(spaceId: parent.spaceId, folderId: parent.id, isCollapsed: false)) }
        applyContextMenuStateCommands(commands)
        guard tabManager.folder(id: folder.id) != nil else { return }
        bridgeRouter.send(event: "editTabFolder", data: ["id": folder.id.uuidString])
    }

    /// A folder goes with its tabs and subfolders, their locks' passwords too. A split view only lets its panes go.
    /// `apply` runs the state command, so the bridge and the context menu share one path.
    @discardableResult
    func deleteFolderAndContent(_ folder: TabFolder, apply: (BrowserCommand) -> Bool) -> Bool {
        let tabCount = context.browserState.tabIds(inFolder: folder.id, spaceId: folder.spaceId).count
        let inner = context.browserState.core(folder.spaceId)?.folderItems(of: folder.spaceId, in: folder.id) ?? []
        let lockedIds = [folder.id] + inner.filter { $0.folder.lock != nil }.map(\.item.itemId)
        guard confirmDeleteFolder(folder, tabs: folder.isSplit ? 0 : tabCount) else { return false }
        let command: BrowserCommand = folder.isSplit
            ? .deleteFolder(spaceId: folder.spaceId, folderId: folder.id)
            : .deleteFolderWithTabs(spaceId: folder.spaceId, folderId: folder.id)
        guard apply(command) else { return false }
        lockedIds.forEach { FolderLockKeychain.remove(folderId: $0) }
        return true
    }

    private func confirmDeleteFolder(_ folder: TabFolder, tabs: Int) -> Bool {
        guard window?.isVisible == true else { return true }
        let alert = NSAlert()
        alert.messageText = unsafe tabs == 0
            ? String(format: "Delete %@?".localized, folder.name)
            : String(format: "Delete %@ and its %d tabs?".localized(count: tabs), folder.name, tabs)
        alert.informativeText = folder.isSplit
            ? "Its tabs stay in the sidebar.".localized
            : "This cannot be undone.".localized
        alert.alertStyle = .warning
        alert.addButton(withTitle: "Delete".localized)
        alert.addButton(withTitle: "Cancel".localized)
        return alert.runModal() == .alertFirstButtonReturn
    }

    func beginFolderLockSetup(_ folderId: UUID) {
        bridgeRouter.send(event: "beginFolderLockSetup", data: ["id": folderId.uuidString])
    }

    func changeFolderPassword(_ folder: TabFolder) async {
        let reason = unsafe String(format: "Change the password of %@".localized, folder.name)
        guard await FolderLockAuth.authenticate(.deviceOwnerAuthentication, reason: reason) else { return }
        beginFolderLockSetup(folder.id)
    }

    func removeFolderLock(_ folder: TabFolder) async {
        let reason = unsafe String(format: "Remove the lock of %@".localized, folder.name)
        guard await FolderLockAuth.authenticate(.deviceOwnerAuthentication, reason: reason) else { return }
        FolderLockKeychain.remove(folderId: folder.id)
        applyContextMenuStateCommands([.setFolderLock(spaceId: folder.spaceId, folderId: folder.id, lock: nil)])
    }

    // MARK: - Tab Stack Context Menu

    /// A site stack's menu: its tabs leave together, into a folder or another Space, or close behind one undo.
    func showTabStackContextMenu(tabIds: [UUID], host: String, name: String, anchorRect: NSRect?) {
        guard let spaceId = tabManager.currentSpaceId else { return }
        let tabs = tabIds.compactMap { tabManager.tab(for: $0) }
        guard !tabs.isEmpty else { return }
        let menu = NSMenu()
        menu.addItem("Move Stack to New Folder".localized, icon: .newFolder) { self.createFolder(named: name, holding: tabs, spaceId: spaceId) }
        let spaceMenu = NSMenu(title: "Move Stack to Space".localized)
        addMoveToSpaceItems(to: spaceMenu, tabIds: tabs.map(\.id))
        if !spaceMenu.items.isEmpty {
            let item = menu.addItem(withTitle: spaceMenu.title, action: nil, keyEquivalent: "")
            item.image = MenuIcon.moveToSpace.image
            item.submenu = spaceMenu
        }
        addCopyLinksItem(to: menu, title: "Copy All URLs", tabIds: tabIds)
        menu.addItem(.separator())
        unsafe menu.addItem(String(format: "Don't Stack %@".localized, host), icon: .unstack) {
            self.bridgeRouter.send(event: "tabListMenuAction", data: ["action": "neverStack", "host": host])
        }
        menu.addItem(.separator())
        menu.addItem("Close Stack".localized, icon: .close) { self.closeTabsAsOne(tabs, spaceId: spaceId) }
        presentContextMenu(menu, anchorRect: anchorRect)
    }

    /// The folder takes the place of the first of `tabs`, which follow one another inside it.
    private func createFolder(named name: String, holding tabs: [Tab], spaceId: UUID) {
        let folder = TabFolder(spaceId: spaceId, name: name, color: "#5865f2")
        let folderIndex = context.browserState.core(spaceId)?.children(of: nil, inSpace: spaceId)
            .filter { $0.section == .unpinned }
            .firstIndex { $0.kind == .tab && $0.itemId == tabs[0].id } ?? 0
        applyContextMenuStateCommands([
            .createFolder(spaceId: spaceId, folder: folder, section: .unpinned),
            .moveSidebarItem(spaceId: spaceId, kind: .folder, itemId: folder.id, parentFolderId: nil, section: .unpinned, insert: .index(folderIndex))
        ] + tabs.enumerated().map { index, tab in
            .moveSidebarItem(spaceId: spaceId, kind: .tab, itemId: tab.id, parentFolderId: folder.id, section: .unpinned, insert: .index(index))
        })
    }

    func showTabListMenu(spaceId: String?, anchorRect: NSRect?) {
        guard let targetSpaceId = spaceId.flatMap(UUID.init(uuidString:)) ?? tabManager.currentSpaceId else { return }
        let menu = NSMenu()
        addTabListItems(to: menu, spaceId: targetSpaceId)
        presentContextMenu(menu, anchorRect: anchorRect)
    }

    /// Orders the loose open tabs once, by site then title or by title; folders keep their places.
    private func sortOpenTabs(spaceId: UUID, bySite: Bool) {
        let roots = (context.browserState.core(spaceId)?.children(of: nil, inSpace: spaceId) ?? []).filter { $0.section == .unpinned }
        let tabs = roots.filter { $0.kind == .tab }.compactMap { item in tabManager.tab(for: item.itemId) }
        let key = { (tab: Tab) -> (String, String) in
            let title = tab.customTitle ?? tab.title
            let host = tab.url?.host().map { $0.hasPrefix("www.") ? String($0.dropFirst(4)) : $0 } ?? ""
            return bySite ? (host, title) : (title, "")
        }
        var sorted = tabs.sorted {
            let (a, b) = (key($0), key($1))
            let first = a.0.localizedStandardCompare(b.0)
            return first == .orderedSame ? a.1.localizedStandardCompare(b.1) == .orderedAscending : first == .orderedAscending
        }.makeIterator()
        let order = roots.compactMap { item in item.kind == .tab ? sorted.next()?.id : item.itemId }
        var current = roots.map(\.itemId)
        var commands: [BrowserCommand] = []
        for (index, id) in order.enumerated() where current[index] != id {
            guard let from = current.firstIndex(of: id) else { continue }
            current.insert(current.remove(at: from), at: index)
            let kind = roots.first { $0.itemId == id }?.kind ?? .tab
            commands.append(.moveSidebarItem(spaceId: spaceId, kind: kind, itemId: id, parentFolderId: nil, section: .unpinned, insert: .index(index)))
        }
        applyContextMenuStateCommands(commands)
    }

    /// How the open tabs are laid out: stacked by site, grouped by project or type, the sites never stacked,
    /// and a one-off sort.
    private func addTabListItems(to menu: NSMenu, spaceId: UUID) {
        let settings = context.settingsStore
        let send = { (action: String, host: String) in
            self.bridgeRouter.send(event: "tabListMenuAction", data: ["action": action, "host": host])
        }
        menu.addItem("Stack Tabs by Site".localized, icon: .stackTabs) { send("toggleStackTabs", "") }
            .state = settings?.get("sidebarStackTabs") == "false" ? .off : .on
        menu.addItem("Group by Type".localized, icon: .groupByType) { send("toggleGroupByType", "") }
            .state = settings?.get("sidebarGroupByType") == "true" ? .on : .off
        menu.addItem("Group by Project".localized, icon: .groupByProject) { send("toggleGroupByProject", "") }
            .state = settings?.get("sidebarGroupByProject") == "true" ? .on : .off
        let never = (settings?.get("sidebarNeverStack") ?? "").split(separator: ",").map(String.init)
        if !never.isEmpty {
            let neverMenu = NSMenu(title: "Never Stack".localized)
            for host in never {
                neverMenu.addItem(host) { send("stackAgain", host) }.state = .on
            }
            neverMenu.addItem(.separator())
            neverMenu.addItem("Stack Every Site Again".localized) { send("stackEverySite", "") }
            let item = menu.addItem(withTitle: neverMenu.title, action: nil, keyEquivalent: "")
            item.image = MenuIcon.unstack.image
            item.submenu = neverMenu
        }
        menu.addItem(.separator())
        menu.addItem("Sort by Site".localized, icon: .sortBySite) { self.sortOpenTabs(spaceId: spaceId, bySite: true) }
        menu.addItem("Sort by Title".localized, icon: .sortByTitle) { self.sortOpenTabs(spaceId: spaceId, bySite: false) }
    }

    // MARK: - Sidebar Context Menu

    func showSidebarContextMenu(spaceId: String?, anchorRect: NSRect?) {
        guard let targetSpaceId = spaceId.flatMap(UUID.init(uuidString:)) ?? tabManager.currentSpaceId else { return }

        let menu = NSMenu()
        menu.addItem("New Tab".localized, icon: .newTab) {
            self.switchToSpace(targetSpaceId)
            self.newTab(nil)
        }
        if context.settingsStore?.terminalEnabled != false {
            menu.addItem("New Terminal Tab".localized, icon: .newTerminalTab) {
                self.switchToSpace(targetSpaceId)
                self.createTerminalTab()
            }
        }
        menu.addItem("Create Folder".localized, icon: .newFolder) {
            let folder = TabFolder(spaceId: targetSpaceId, name: "New Folder".localized, color: "#5865f2")
            self.applyContextMenuStateCommands([.createFolder(spaceId: targetSpaceId, folder: folder, section: .unpinned)])
        }
        let positions = NSMenu()
        for (position, title) in [(TabPosition.left, "Left"), (.right, "Right"), (.top, "Top"), (.bottom, "Bottom")] {
            positions.addItem(title.localized) { self.setTabPosition(position) }.state = tabLayout.position == position ? .on : .off
        }
        let positionItem = menu.addItem(withTitle: "Tab Position".localized, action: nil, keyEquivalent: "")
        positionItem.image = MenuIcon.sidebar.image
        positionItem.submenu = positions
        addTabListItems(to: menu, spaceId: targetSpaceId)
        menu.addItem(.separator())
        menu.addItem("Edit Space".localized, icon: .edit) { self.bridgeRouter.send(event: "openSpaceEditor", data: ["id": targetSpaceId.uuidString]) }
        menu.addItem("New Space".localized, icon: .newSpace) { self.bridgeRouter.send(event: "openAddSpaceEditor") }
        if let spaceManager = context.spaceManager, spaceManager.spaces.count > 1 {
            menu.addItem("Delete Space…".localized, icon: .delete) {
                guard let space = spaceManager.space(with: targetSpaceId) else { return }
                let alert = NSAlert()
                alert.messageText = unsafe String(format: "Delete %@?".localized, space.name)
                alert.informativeText = "The space and all its tabs are deleted permanently.".localized
                alert.alertStyle = .warning
                alert.addButton(withTitle: "Delete".localized)
                alert.addButton(withTitle: "Cancel".localized)
                guard alert.runModal() == .alertFirstButtonReturn else { return }
                do { try self.deleteSpace(id: targetSpaceId) } catch {
                    Self.logger.error("delete space failed: \(error.localizedDescription, privacy: .public)")
                }
            }
        }
        menu.addItem(.separator())
        let clear = menu.addItem("Clear Unpinned Tabs".localized, icon: .clearUnpinned) {
            self.switchToSpace(targetSpaceId)
            self.clearUnpinnedTabs(nil)
        }
        if context.browserState.core(targetSpaceId)?.children(of: nil, inSpace: targetSpaceId).contains(where: { $0.section == .unpinned }) != true {
            clear.action = nil
        }
        let restore = menu.addItem("Restore Closed Tab".localized, icon: .restoreClosedTab) { _ = self.restoreClosedTabStateFirst() }
        if reopenableClosedEntries(limit: 1).isEmpty { restore.action = nil }
        if context.settingsStore?.agentsSpaceIds.contains(targetSpaceId) == true, !context.agentControl.sessions.isEmpty {
            menu.addItem(.separator())
            menu.addItem("Stop Agents".localized, icon: .stopAgents) { self.context.agentControl.stopAll() }
        }
        presentContextMenu(menu, anchorRect: anchorRect)
    }

    /// Active-tab bookmark toggle for File menu / Cmd+D / page context menu.
    @objc func bookmarkCurrentTab(_ sender: Any?) {
        guard let tab = tabManager.activeTab,
              let spaceId = tab.spaceId ?? tabManager.currentSpaceId else { return }
        applyContextMenuStateCommands([
            .setBookmarked(spaceId: spaceId, tabId: tab.id, isBookmarked: !tab.isBookmarked)
        ])
    }

    /// Closes every tab of the Space but `target`, its pinned and bookmarked ones aside.
    func closeOtherTabs(keeping target: Tab) {
        let uuid = target.id
        guard let spaceId = tabManager.currentSpaceId else { return }
        // Closing the active tab first would activate, and start loading, a tab the loop closes next.
        if !target.isClosed, let active = tabManager.activeTab, active.id != uuid, !active.isPinned, !active.isBookmarked {
            activateTabStateFirst(id: uuid)
        }
        closeTabsAsOne(tabManager.currentTabs.filter { $0.id != uuid && !$0.isPinned && !$0.isBookmarked }, spaceId: spaceId)
    }

    /// Closes `closing` behind one undo toast, asking once for all of its running terminals.
    func closeTabsAsOne(_ closing: [Tab], spaceId: UUID) {
        let closeAll = { [weak self] in
            guard let self else { return }
            let newestBefore = profileContext?.history.closedEntries().first?.id ?? 0
            for tab in closing {
                closeTabStateFirst(id: tab.id, undoable: false, records: true)
            }
            // A conversation's pages close with it, each its own entry: Undo restores every one.
            let recordedCount = profileContext?.history.closedEntries().prefix { $0.id > newestBefore }.count ?? 0
            if recordedCount > 0 {
                bridgeRouter.send(event: "tabClosedUndoable", data: ["title": "", "count": recordedCount])
            }
        }
        // One question for the whole batch instead of a sheet per running terminal.
        let busy = closing.filter { $0.kind == .terminal && tabManager.terminalHost.isBusy($0.id) }.map(\.id)
        guard !busy.isEmpty, let window else { return closeAll() }
        let alert = NSAlert()
        alert.messageText = unsafe String(format: "Close %d terminals?".localized(count: busy.count), busy.count)
        let commands = busy.compactMap(tabManager.terminalHost.runningCommand)
        alert.informativeText = unsafe commands.count == busy.count
            ? String(format: "These commands will be stopped: %@.".localized, commands.joined(separator: ", "))
            : "Commands are still running in them and will be stopped.".localized
        alert.addButton(withTitle: "Close".localized)
        alert.addButton(withTitle: "Cancel".localized)
        alert.beginSheetModal(for: window) { [weak self] response in
            guard response == .alertFirstButtonReturn, let self else { return }
            busy.forEach(tabManager.terminalHost.terminate)
            closeAll()
        }
    }

    // MARK: - Navigation History Menus

    func showNavigationHistoryMenu(direction: WKWebViewTab.WebNavigationHistoryDirection, anchorRect: NSRect?) {
        guard let window, window.attachedSheet == nil, window.contentView != nil,
              let engine = tabManager.activeEngineTab else { return NSSound.beep() }
        let historyItems = engine.navigationHistoryItems(for: direction)
        guard !historyItems.isEmpty else { return NSSound.beep() }

        let menu = NSMenu()
        for (index, item) in historyItems.enumerated() {
            menu.addItem(item.title) { self.tabManager.activeEngineTab?.goToHistoryItem(at: index, direction: direction) }
                .toolTip = item.url.absoluteString
        }
        menu.addItem(.separator())
        menu.addItem("Show All History…".localized, icon: .history) { self.openHistory(nil) }
        presentContextMenu(menu, anchorRect: anchorRect)
    }

    func appKitRect(forBridgeRect bridgeRect: NSRect?, in hostView: NSView) -> NSRect {
        let margin: CGFloat = 12
        let hostBounds = hostView.bounds

        guard let bridgeRect else {
            return NSRect(
                x: margin,
                y: max(margin, hostBounds.height - 44),
                width: 28,
                height: 28
            )
        }

        return NSRect(
            x: min(
                max(margin, bridgeRect.origin.x),
                max(margin, hostBounds.width - bridgeRect.width - margin)
            ),
            y: hostBounds.height - bridgeRect.origin.y - bridgeRect.height,
            width: bridgeRect.width,
            height: bridgeRect.height
        )
    }
}
