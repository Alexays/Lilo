import Foundation

/// A tab as a sidebar subtree built outside lilo-core (an import) or Reopen Closed Tab holds it.
struct StoredTab: Codable, Sendable, Equatable, Identifiable {
    var id: UUID
    var url: String?
    var title: String
    var faviconDominantColor: String?
    var isPinned: Bool
    var isBookmarked: Bool
    var isClosed: Bool
    var homeURL: String?
    var homeTitle: String?
    var homeFaviconDominantColor: String?
    var kind = Tab.Kind.web
    var cwd: String?
    var resumeCommand: String?
    /// The name the user gave a pinned or bookmarked tab, shown in the sidebar instead of the page title.
    var customTitle: String?
    /// The page's color for the bars over it, so a tab shown before it loads has it at once.
    var pageColor: String?
    var agentId: String?
    var agentSessionId: String?
    /// Never Sleep, set by the user: never frozen or discarded.
    var neverSleep = false
}

extension StoredTab {
    private enum CodingKeys: String, CodingKey {
        case id, url, title, faviconDominantColor
        case isPinned, isBookmarked, isClosed
        case homeURL, homeTitle, homeFaviconDominantColor
        case kind, cwd, resumeCommand, customTitle, pageColor, agentId, agentSessionId, neverSleep
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        id = try container.decode(UUID.self, forKey: .id)
        url = try container.decodeIfPresent(String.self, forKey: .url)
        title = try container.decode(String.self, forKey: .title)
        faviconDominantColor = try container.decodeIfPresent(String.self, forKey: .faviconDominantColor)
        isPinned = try container.decode(Bool.self, forKey: .isPinned)
        isBookmarked = try container.decode(Bool.self, forKey: .isBookmarked)
        isClosed = try container.decode(Bool.self, forKey: .isClosed)
        homeURL = try container.decodeIfPresent(String.self, forKey: .homeURL)
        homeTitle = try container.decodeIfPresent(String.self, forKey: .homeTitle)
        homeFaviconDominantColor = try container.decodeIfPresent(String.self, forKey: .homeFaviconDominantColor)
        // Absent in web tabs.
        kind = try container.decodeIfPresent(String.self, forKey: .kind).flatMap(Tab.Kind.init(rawValue:)) ?? .web
        cwd = try container.decodeIfPresent(String.self, forKey: .cwd)
        resumeCommand = try container.decodeIfPresent(String.self, forKey: .resumeCommand)
        customTitle = try container.decodeIfPresent(String.self, forKey: .customTitle)
        pageColor = try container.decodeIfPresent(String.self, forKey: .pageColor)
        agentId = try container.decodeIfPresent(String.self, forKey: .agentId)
        agentSessionId = try container.decodeIfPresent(String.self, forKey: .agentSessionId)
        neverSleep = try container.decodeIfPresent(Bool.self, forKey: .neverSleep) ?? false
    }

    /// Favicon data URLs (~800 B of base64 each) are deliberately not encoded: they persist in
    /// the per-profile favicons table keyed by host, and restore fills them back in from there.
    /// Only the tiny dominant colors stay in the blob so the sidebar tint never flickers.
    func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(id, forKey: .id)
        try container.encodeIfPresent(url, forKey: .url)
        try container.encode(title, forKey: .title)
        try container.encodeIfPresent(faviconDominantColor, forKey: .faviconDominantColor)
        try container.encode(isPinned, forKey: .isPinned)
        try container.encode(isBookmarked, forKey: .isBookmarked)
        try container.encode(isClosed, forKey: .isClosed)
        try container.encodeIfPresent(homeURL, forKey: .homeURL)
        try container.encodeIfPresent(homeTitle, forKey: .homeTitle)
        try container.encodeIfPresent(homeFaviconDominantColor, forKey: .homeFaviconDominantColor)
        if kind != .web { try container.encode(kind.rawValue, forKey: .kind) }
        try container.encodeIfPresent(cwd, forKey: .cwd)
        try container.encodeIfPresent(resumeCommand, forKey: .resumeCommand)
        try container.encodeIfPresent(customTitle, forKey: .customTitle)
        try container.encodeIfPresent(pageColor, forKey: .pageColor)
        try container.encodeIfPresent(agentId, forKey: .agentId)
        try container.encodeIfPresent(agentSessionId, forKey: .agentSessionId)
        if neverSleep { try container.encode(neverSleep, forKey: .neverSleep) }
    }
}

struct StoredFolder: Sendable, Equatable, Identifiable {
    var id: UUID
    var name: String
    var color: String
    var isCollapsed: Bool
    var children: [StoredSidebarNode]
    var splitLayout: SplitLayout?
}

indirect enum StoredSidebarNode: Sendable, Equatable, Identifiable {
    case tab(StoredTab)
    case folder(StoredFolder)

    var id: UUID {
        switch self {
        case let .tab(tab):
            tab.id
        case let .folder(folder):
            folder.id
        }
    }

    /// The node as `tabs.import` takes it: a folder has `children`.
    var coreFields: [String: Any] {
        switch self {
        case let .tab(tab):
            return Tab(tab, spaceId: UUID(), groupId: nil).coreFields
        case let .folder(folder):
            var fields: [String: Any] = ["id": folder.id.uuidString, "name": folder.name, "color": folder.color,
                                         "isCollapsed": folder.isCollapsed, "children": folder.children.map(\.coreFields)]
            fields["splitLayout"] = folder.splitLayout?.coreFields
            return fields
        }
    }
}

/// A split view: its folder and how its panes are laid out.
struct SplitGroup: Equatable {
    let folderId: UUID
    let layout: SplitLayout
}

/// A sidebar as lilo-core reports it: its tabs, folders and tree, in order.
struct SpaceTabProjection: Sendable {
    var tabs: [Tab]
    var folders: [TabFolder]
    var treeItems: [TabTreeItem]
}

extension StoredTab {
    init(_ tab: Tab) {
        self.init(
            id: tab.id,
            url: tab.url?.absoluteString,
            title: tab.title,
            faviconDominantColor: tab.faviconDominantColor,
            isPinned: tab.isPinned,
            isBookmarked: tab.isBookmarked,
            isClosed: tab.isClosed,
            homeURL: tab.homeURL?.absoluteString,
            homeTitle: tab.homeTitle,
            homeFaviconDominantColor: tab.homeFaviconDominantColor,
            kind: tab.kind,
            cwd: tab.cwd,
            resumeCommand: tab.resumeCommand,
            customTitle: tab.customTitle,
            pageColor: tab.pageColor,
            agentId: tab.agentId,
            agentSessionId: tab.agentSessionId,
            neverSleep: tab.neverSleep
        )
    }
}

extension Tab {
    init(_ storedTab: StoredTab, spaceId: UUID, groupId: UUID?) {
        self.init(
            id: storedTab.id,
            url: storedTab.url.flatMap(URL.init(string:)),
            title: storedTab.title,
            faviconDominantColor: storedTab.faviconDominantColor,
            isPinned: storedTab.isPinned,
            isBookmarked: storedTab.isBookmarked,
            isClosed: storedTab.isClosed,
            homeURL: storedTab.homeURL.flatMap(URL.init(string:)),
            homeTitle: storedTab.homeTitle,
            homeFaviconDominantColor: storedTab.homeFaviconDominantColor,
            groupId: groupId,
            spaceId: spaceId,
            kind: storedTab.kind,
            cwd: storedTab.cwd,
            resumeCommand: storedTab.resumeCommand,
            customTitle: storedTab.customTitle,
            agentId: storedTab.agentId,
            agentSessionId: storedTab.agentSessionId
        )
        pageColor = storedTab.pageColor
        neverSleep = storedTab.neverSleep
    }
}
