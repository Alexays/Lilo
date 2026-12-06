import Foundation

/// What a command changed, as the space's lilo-core reported it.
struct BrowserChangeSet {
    let spaceId: UUID
    let changes: TabChanges
}

enum BrowserChangePresenter {
    struct Event {
        let name: String
        let data: [String: Any]
    }

    /// Carries no selection: activation reaches the chrome through sidebarChanged and full state only.
    static func tabUpdatedEvent(tabPayload: [String: Any], spaceId: UUID) -> Event {
        patchEvent(
            spaceId: spaceId,
            operation: [
                "kind": "tabUpdated",
                "spaceId": spaceId.uuidString,
                "tab": tabPayload
            ]
        )
    }

    /// `changedSpaceId` names the space whose full state a hidden window sends once shown.
    private static func patchEvent(spaceId: UUID, operation: [String: Any]) -> Event {
        Event(name: "browserStatePatch", data: ["changedSpaceId": spaceId.uuidString, "operations": [operation]])
    }
}

enum SidebarInsertPosition: Sendable, Equatable {
    case index(Int)
    case anchored(fallbackIndex: Int, insertBeforeId: UUID?, insertAfterId: UUID?)
}

enum BrowserCommand: Sendable {
    case createTab(spaceId: UUID, tab: Tab, activate: Bool)
    case activateTab(spaceId: UUID, tabId: UUID)
    /// A regular tab leaves the tree, for the recently closed when `records`.
    case closeTab(spaceId: UUID, tabId: UUID, records: Bool = true)
    case setPinned(spaceId: UUID, tabId: UUID, isPinned: Bool)
    case setNeverSleep(spaceId: UUID, tabId: UUID, neverSleep: Bool)
    case setBookmarked(spaceId: UUID, tabId: UUID, isBookmarked: Bool)
    case setTabHomeURL(spaceId: UUID, tabId: UUID, url: URL?)
    /// A pinned or bookmarked tab's own name; nil or blank goes back to the page title.
    case renameTab(spaceId: UUID, tabId: UUID, title: String?)
    /// With a parent, the folder lands first in it, in the parent's section.
    case createFolder(spaceId: UUID, folder: TabFolder, section: TabTreeItem.Section, parentFolderId: UUID? = nil)
    case updateFolder(spaceId: UUID, folderId: UUID, name: String, color: String, isCollapsed: Bool)
    case setFolderCollapsed(spaceId: UUID, folderId: UUID, isCollapsed: Bool)
    case setFolderLock(spaceId: UUID, folderId: UUID, lock: FolderLock?)
    /// Changes only the Touch ID setting: an unlocked folder stays unlocked.
    case setFolderAllowsBiometrics(spaceId: UUID, folderId: UUID, allowsBiometrics: Bool)
    case setFolderUnlocked(spaceId: UUID, folderId: UUID, isUnlocked: Bool)
    case deleteFolder(spaceId: UUID, folderId: UUID)
    /// Removes the folder with everything inside it, where `deleteFolder` keeps its tabs.
    case deleteFolderWithTabs(spaceId: UUID, folderId: UUID)
    case moveTabToSpace(tabId: UUID, sourceSpaceId: UUID, targetSpaceId: UUID, allowsPinnedTabs: Bool)
    case moveFolderToSpace(folderId: UUID, sourceSpaceId: UUID, targetSpaceId: UUID, allowsPinnedTabs: Bool)
    case moveTabToBookmarked(spaceId: UUID, tabId: UUID, insert: SidebarInsertPosition)
    case groupTabs(spaceId: UUID, sourceTabId: UUID, targetTabId: UUID)
    /// Cuts `targetTabId`'s pane in two, `tabId` on the left or top half when `before`.
    case splitTabs(spaceId: UUID, tabId: UUID, targetTabId: UUID, vertical: Bool, before: Bool)
    case replaceSplitPane(spaceId: UUID, targetTabId: UUID, tabId: UUID)
    /// Takes a split pane's tab out of the split, back into the list; the tab stays open.
    case unsplitTab(spaceId: UUID, tabId: UUID)
    case setSplitLayout(spaceId: UUID, folderId: UUID, layout: SplitLayout)
    /// Appends whole imported subtrees (tabs and folders) to a section in one mutation.
    case importSidebarNodes(spaceId: UUID, nodes: [StoredSidebarNode], section: TabTreeItem.Section)
    case moveSidebarItem(
        spaceId: UUID,
        kind: TabTreeItem.Kind,
        itemId: UUID,
        parentFolderId: UUID?,
        section: TabTreeItem.Section,
        insert: SidebarInsertPosition
    )
    /// Puts a recently closed entry back, shown in the window when a regular tab; `spaceId` is where tabs of a space gone go.
    case reopenClosed(spaceId: UUID, entry: Int)
    /// Takes top-level unpinned web tabs to the archive; `keepsIndex` remembers where, for an undo.
    case archiveTabs(spaceId: UUID, tabIds: [UUID], keepsIndex: Bool)
    case restoreArchivedTabs(spaceId: UUID, ids: [UUID])
}

extension BrowserCommand {
    /// The space the command runs in: a move's source.
    var spaceId: UUID {
        switch self {
        case let .createTab(spaceId, _, _), let .activateTab(spaceId, _), let .closeTab(spaceId, _, _), let .setPinned(spaceId, _, _),
             let .setNeverSleep(spaceId, _, _), let .setBookmarked(spaceId, _, _), let .setTabHomeURL(spaceId, _, _),
             let .renameTab(spaceId, _, _), let .createFolder(spaceId, _, _, _), let .updateFolder(spaceId, _, _, _, _),
             let .setFolderCollapsed(spaceId, _, _), let .setFolderLock(spaceId, _, _), let .setFolderAllowsBiometrics(spaceId, _, _),
             let .setFolderUnlocked(spaceId, _, _), let .deleteFolder(spaceId, _), let .deleteFolderWithTabs(spaceId, _),
             let .moveTabToBookmarked(spaceId, _, _), let .groupTabs(spaceId, _, _), let .splitTabs(spaceId, _, _, _, _),
             let .replaceSplitPane(spaceId, _, _), let .unsplitTab(spaceId, _), let .setSplitLayout(spaceId, _, _),
             let .importSidebarNodes(spaceId, _, _), let .moveSidebarItem(spaceId, _, _, _, _, _), let .reopenClosed(spaceId, _),
             let .archiveTabs(spaceId, _, _), let .restoreArchivedTabs(spaceId, _):
            spaceId
        case let .moveTabToSpace(_, sourceSpaceId, _, _), let .moveFolderToSpace(_, sourceSpaceId, _, _):
            sourceSpaceId
        }
    }

    /// Whether the command can add, change or remove a folder.
    var changesFolders: Bool {
        switch self {
        case .createTab, .activateTab, .closeTab, .setPinned, .setNeverSleep, .setBookmarked, .setTabHomeURL, .renameTab, .archiveTabs,
             .restoreArchivedTabs:
            false
        default:
            true
        }
    }
}
