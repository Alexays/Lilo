import Foundation
@testable import Lilo

struct BrowserStateFixture: Sendable {
    enum ValidationError: Error, Equatable {
        case invalidActiveTab(UUID)
        case tabIsPinnedAndBookmarked(UUID)
    }

    var spaceId: UUID
    var activeTabId: UUID?
    var tabsById: [UUID: Tab]
    var foldersById: [UUID: TabFolder]
    var sidebar: SidebarState
    var activationHistory: [UUID]

    init(
        spaceId: UUID,
        activeTabId: UUID?,
        tabs: [Tab],
        folders: [TabFolder],
        treeItems: [TabTreeItem],
        activationHistory: [UUID] = []
    ) throws {
        let stateTabs = try Self.stateTabs(spaceId: spaceId, tabs: tabs)
        if let activeTabId,
           stateTabs[activeTabId]?.isClosed != false {
            throw ValidationError.invalidActiveTab(activeTabId)
        }

        self.spaceId = spaceId
        self.activeTabId = activeTabId
        self.tabsById = stateTabs
        self.foldersById = Dictionary(uniqueKeysWithValues: folders.filter { $0.spaceId == spaceId }.map { ($0.id, $0) })
        self.activationHistory = Self.normalizedActivationHistory(
            activationHistory,
            activeTabId: activeTabId,
            tabsById: stateTabs
        )
        self.sidebar = SidebarState(
            spaceId: spaceId,
            tabsById: stateTabs,
            folders: folders,
            treeItems: treeItems
        )
    }

    func invariantsHold() -> Bool {
        if let activeTabId, tabsById[activeTabId]?.isClosed != false {
            return false
        }

        if tabsById.values.contains(where: { $0.isPinned && $0.isBookmarked }) {
            return false
        }

        return sidebar.invariantsHold(tabsById: tabsById)
    }

    func sidebarOrderedTabs() -> [Tab] {
        let orderedIds = sidebar.treeItems(spaceId: spaceId)
            .filter { $0.kind == .tab }
            .map(\.itemId)
        var seenIds = Set<UUID>()
        var orderedTabs: [Tab] = []
        for tabId in orderedIds where !seenIds.contains(tabId) {
            guard let tab = tabsById[tabId] else { continue }
            orderedTabs.append(tab)
            seenIds.insert(tabId)
        }
        orderedTabs.append(contentsOf: tabsById.values
            .filter { !seenIds.contains($0.id) }
            .sorted { $0.id.uuidString < $1.id.uuidString })
        return orderedTabs
    }

    func sidebarOrderedFolders() -> [TabFolder] {
        let orderedIds = sidebar.treeItems(spaceId: spaceId)
            .filter { $0.kind == .folder && $0.parentFolderId == nil }
            .map(\.itemId)
        var seenIds = Set<UUID>()
        var orderedFolders: [TabFolder] = []
        for folderId in orderedIds where !seenIds.contains(folderId) {
            guard let folder = foldersById[folderId] else { continue }
            orderedFolders.append(folder)
            seenIds.insert(folderId)
        }
        orderedFolders.append(contentsOf: foldersById.values
            .filter { !seenIds.contains($0.id) }
            .sorted { $0.id.uuidString < $1.id.uuidString })
        return orderedFolders
    }

    private static func stateTabs(spaceId: UUID, tabs: [Tab]) throws -> [UUID: Tab] {
        var result: [UUID: Tab] = [:]
        for tab in tabs where tab.spaceId == spaceId {
            if tab.isPinned && tab.isBookmarked {
                throw ValidationError.tabIsPinnedAndBookmarked(tab.id)
            }
            if tab.isClosed && !tab.isPinned && !tab.isBookmarked {
                continue
            }
            result[tab.id] = tab
        }
        return result
    }

    private static func normalizedActivationHistory(
        _ activationHistory: [UUID],
        activeTabId: UUID?,
        tabsById: [UUID: Tab]
    ) -> [UUID] {
        var seenIds = Set<UUID>()
        var result: [UUID] = []
        for tabId in activationHistory {
            guard tabId != activeTabId,
                  seenIds.insert(tabId).inserted,
                  tabsById[tabId]?.isClosed == false else {
                continue
            }
            result.append(tabId)
        }
        return result
    }
}

func unpinnedTabItem(_ tabId: UUID, spaceId: UUID, sortOrder: Int) -> TabTreeItem {
    TabTreeItem(spaceId: spaceId, kind: .tab, itemId: tabId, parentFolderId: nil, section: .unpinned, sortOrder: sortOrder)
}

@MainActor
extension TabManager {
    /// Makes the fixture the space's whole sidebar in lilo-core; a tab manager with no store gets one, on a core of its own.
    func installSidebarForTests(_ fixture: BrowserStateFixture) {
        let spaceId = fixture.spaceId.uuidString
        let store = browserStateStore ?? BrowserStateStore()
        browserStateStore = store
        if store.core(fixture.spaceId) == nil {
            let directory = FileManager.default.temporaryDirectory.appending(path: "lilo-core-tests-\(UUID().uuidString)")
            try! FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
            let core = try! LiloCore(directory: directory)
            store.core = { _ in core }
            store.cores = { [core] }
            store.tabCore = { _ in core }
            store.allTabIds = { Set(core.tabs(inSpace: nil).map(\.id)) }
        }
        let core = store.core(fixture.spaceId)!
        _ = try? core.tabs("spaces.remove", ["id": spaceId])
        _ = try! core.tabs("spaces.put", ["id": spaceId, "name": "Space"])
        let items = fixture.sidebar.treeItems(spaceId: fixture.spaceId)
        func node(_ item: TabTreeItem) -> [String: Any]? {
            if item.kind == .tab { return fixture.tabsById[item.itemId]?.coreFields }
            guard var fields = fixture.foldersById[item.itemId]?.coreFields else { return nil }
            fields["children"] = items.filter { $0.parentFolderId == item.itemId }.compactMap(node)
            return fields
        }
        for section in [TabTreeItem.Section.pinned, .unpinned, .bookmarked] {
            let roots = items.filter { $0.parentFolderId == nil && $0.section == section }.compactMap(node)
            guard !roots.isEmpty else { continue }
            _ = try! core.tabs("tabs.import", ["space": spaceId, "section": section.rawValue, "nodes": roots])
        }
        for id in fixture.activationHistory.reversed() + [fixture.activeTabId].compactMap({ $0 }) {
            _ = try! core.tabs("tabs.activate", ["window": 0, "space": spaceId, "tab": id.uuidString])
        }
        store.structureVersions[fixture.spaceId, default: 0] &+= 1
        if currentSpaceId == fixture.spaceId { activeTabId = fixture.activeTabId }
    }

    /// Runs a sidebar action as the window of `currentSpaceId` numbered 0 posts it, in lilo-core only.
    func postSidebarActionForTests(_ message: BridgeMessage) {
        _ = try? browserStateStore?.core(currentSpaceId!)?.tabs("windows.show", ["window": 0, "space": currentSpaceId!.uuidString])
        _ = try? browserStateStore?.forward(message.json, window: 0, spaceId: currentSpaceId!)
    }

    @discardableResult
    func installFolderForTests(
        spaceId: UUID,
        name: String = "Work",
        color: String = "#ff0000",
        section: TabTreeItem.Section = .unpinned
    ) throws -> TabFolder {
        let folder = TabFolder(spaceId: spaceId, name: name, color: color)
        let state = try BrowserStateFixture(
            spaceId: spaceId,
            activeTabId: activeOpenTabId,
            tabs: tabs(forSpace: spaceId),
            folders: folders(forSpace: spaceId) + [folder],
            treeItems: sidebarTreeItems(forSpace: spaceId) + [
                TabTreeItem(
                    spaceId: spaceId,
                    kind: .folder,
                    itemId: folder.id,
                    parentFolderId: nil,
                    section: section,
                    sortOrder: 0
                )
            ]
        )
        installSidebarForTests(state)
        return folder
    }
}

extension BridgeMessage {
    /// The message as the chrome posts it, its action first.
    var json: Data {
        Data(#"{"action":"\#(action)","payload":"#.utf8) + (try! JSONSerialization.data(withJSONObject: payload)) + Data("}".utf8)
    }
}
