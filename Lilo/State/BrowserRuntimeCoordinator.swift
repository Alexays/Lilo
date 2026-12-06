import Foundation

/// Runs a `BrowserCommand` in lilo-core, then applies what it changed: lilo-core already sent each window its sidebar patch.
@MainActor
final class BrowserRuntimeCoordinator {
    private let tabManager: TabManager
    private let browserStateStore: BrowserStateStore
    private let syncActiveBrowserState: () -> Void
    private let window: () -> Int
    private let applyChanges: (TabChanges) -> Void

    init(
        tabManager: TabManager,
        browserStateStore: BrowserStateStore,
        syncActiveBrowserState: @escaping () -> Void,
        window: @escaping () -> Int,
        applyChanges: @escaping (TabChanges) -> Void
    ) {
        self.tabManager = tabManager
        self.browserStateStore = browserStateStore
        self.syncActiveBrowserState = syncActiveBrowserState
        self.window = window
        self.applyChanges = applyChanges
    }

    @discardableResult
    func apply(_ command: BrowserCommand) throws -> BrowserChangeSet {
        if shouldSyncActiveBrowserState(before: command) {
            syncActiveBrowserState()
        }
        let changes = try browserStateStore.mutate(command, window: window())
        applyChanges(changes.changes)
        // The window that activates a tab selects it; any other command leaves its selection alone.
        switch command {
        case let .activateTab(spaceId, tabId) where tabManager.currentSpaceId == spaceId:
            tabManager.activeTabId = tabId
        case let .createTab(spaceId, tab, true) where tabManager.currentSpaceId == spaceId:
            tabManager.activeTabId = tab.id
        default:
            break
        }
        if canReorderTabs(command), let spaceId = tabManager.currentSpaceId, changes.changes.spaces.contains(spaceId) {
            tabManager.emitTabMovedEventsIfNeeded()
        }
        return changes
    }

    /// Whether the command can change the current space's tab set or order, which is what
    /// `tabs.onMoved` detection keys off.
    private func canReorderTabs(_ command: BrowserCommand) -> Bool {
        switch command {
        case .activateTab,
             .setTabHomeURL,
             .setNeverSleep,
             .renameTab,
             .createFolder,
             .updateFolder,
             .setFolderCollapsed,
             .setFolderLock,
             .setFolderAllowsBiometrics,
             .setFolderUnlocked,
             .setSplitLayout:
            return false
        case .createTab,
             .closeTab,
             .setPinned,
             .setBookmarked,
             .deleteFolder,
             .deleteFolderWithTabs,
             .moveTabToSpace,
             .moveFolderToSpace,
             .moveTabToBookmarked,
             .groupTabs,
             .splitTabs,
             .replaceSplitPane,
             .unsplitTab,
             .importSidebarNodes,
             .reopenClosed,
             .archiveTabs,
             .restoreArchivedTabs,
             .moveSidebarItem:
            return true
        }
    }

    private func shouldSyncActiveBrowserState(before command: BrowserCommand) -> Bool {
        switch command {
        case .activateTab,
             .setNeverSleep,
             .renameTab,
             .updateFolder,
             .setFolderCollapsed,
             .setFolderLock,
             .setFolderAllowsBiometrics,
             .setFolderUnlocked,
             .setSplitLayout:
            return false
        case .createTab,
             .closeTab,
             .setPinned,
             .setBookmarked,
             .setTabHomeURL,
             .createFolder,
             .deleteFolder,
             .deleteFolderWithTabs,
             .moveTabToSpace,
             .moveFolderToSpace,
             .moveTabToBookmarked,
             .groupTabs,
             .splitTabs,
             .replaceSplitPane,
             .unsplitTab,
             .importSidebarNodes,
             .reopenClosed,
             .archiveTabs,
             .restoreArchivedTabs,
             .moveSidebarItem:
            return true
        }
    }
}
