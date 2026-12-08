import XCTest
@testable import Lilo

/// A profile saved before lilo-core, in the shapes the app then wrote, opens through the app's own path with nothing lost,
/// and opening it again, its old databases back as after a failed removal or not, adds nothing.
@MainActor
final class LegacyProfileMigrationTests: XCTestCase {
    private var root: URL!
    private var appSupport: URL!
    private let factory = WKEngineFactory()

    override func setUpWithError() throws {
        root = FileManager.default.temporaryDirectory.appendingPathComponent("legacy-profile-\(UUID().uuidString)")
        appSupport = root.appendingPathComponent("Lilo")
        try FileManager.default.createDirectory(at: appSupport, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        try? FileManager.default.removeItem(at: root)
    }

    func testAPreCoreProfileMovesInWholeOnceAndOpensAgainUnchanged() throws {
        let fixture = try writeFixture()
        let profileDirectory = appSupport.appendingPathComponent("Profiles/\(fixture.profileId.uuidString)")
        let pristine = root.appendingPathComponent("pristine")
        try FileManager.default.copyItem(at: profileDirectory, to: pristine)
        let archiveFile = appSupport.appendingPathComponent("ArchivedTabs.json")
        let archiveBlob = try Data(contentsOf: archiveFile)

        let first = try open(fixture)
        // The history page's rows group visits by day, as lilo-core chooses: they are only compared between opens.
        XCTAssertEqual(first.dump.filter { !$0.hasPrefix("history rows") }, fixture.expected)
        XCTAssertTrue(first.dump.contains { $0.hasPrefix("history rows [\"") })
        XCTAssertEqual(first.settings, fixture.settings)
        XCTAssertEqual(first.windows, fixture.windows)
        XCTAssertEqual(first.spaces, fixture.spaces.map(\.name))
        XCTAssertFalse(first.globalLeft, "the app database is removed")
        XCTAssertFalse(first.legacyLeft, "the profile database is removed")
        XCTAssertEqual(first.archiveFileLeft, false)
        XCTAssertEqual(first.crashCopy, first.dump, "what was moved was on disk when its database went")

        // As after a failed removal: the old databases and archive file come back beside the moved stores.
        for name in try FileManager.default.contentsOfDirectory(atPath: pristine.path) where name.hasPrefix("lilo.db") {
            let target = profileDirectory.appendingPathComponent(name)
            try? FileManager.default.removeItem(at: target)
            try FileManager.default.copyItem(at: pristine.appendingPathComponent(name), to: target)
        }
        try archiveBlob.write(to: archiveFile)
        try writeLegacyGlobal(spaces: fixture.spaces, windows: fixture.windows, actives: [:])
        let second = try open(fixture)
        XCTAssertEqual(second.dump, first.dump, "moving again adds nothing")
        XCTAssertEqual(second.windows, first.windows)
        XCTAssertEqual(second.spaces, first.spaces)
        XCTAssertFalse(second.globalLeft)
        XCTAssertFalse(second.legacyLeft)
        XCTAssertEqual(second.archiveFileLeft, false)

        let third = try open(fixture)
        XCTAssertEqual(third.dump, first.dump)
        XCTAssertEqual(third.settings, fixture.settings)
    }

    // MARK: - Opening

    private struct Opened {
        var dump: [String]
        var settings: [String: String]
        var windows: [StoredWindow]
        var spaces: [String]
        var globalLeft: Bool
        var legacyLeft: Bool
        var archiveFileLeft: Bool
        var crashCopy: [String]
    }

    /// Opens the directory as a launch does: the app store, which moves the app database in, the settings, then the
    /// profile, which moves its own in.
    private func open(_ fixture: Fixture) throws -> Opened {
        let dbManager = try DatabaseManager(appSupportDirectory: appSupport.path)
        let appStore = dbManager.appStore
        let settingsStore = SettingsStore(directory: appSupport)
        XCTAssertNil(settingsStore.initialLoadError)
        var context: ProfileContext? = try ProfileContext(profileId: fixture.profileId, dbManager: dbManager, gapRouter: factory.gapRouter, spaces: appStore.spaces())
        let profileDirectory = appSupport.appendingPathComponent("Profiles/\(fixture.profileId.uuidString)")

        // A copy taken while the store is still open holds what a crash would leave.
        let crash = root.appendingPathComponent("crash-\(UUID().uuidString)")
        try FileManager.default.copyItem(at: profileDirectory, to: crash)
        let crashCopy = try dump(LiloCore(directory: crash), fixture)

        let opened = try Opened(
            dump: dump(XCTUnwrap(context?.history), fixture),
            settings: settingsStore.allSettings().filter { fixture.settings[$0.key] != nil },
            windows: appStore.windows(),
            spaces: appStore.spaces().map(\.name),
            globalLeft: FileManager.default.fileExists(atPath: appSupport.appendingPathComponent("global.db").path),
            legacyLeft: FileManager.default.fileExists(atPath: profileDirectory.appendingPathComponent("lilo.db").path),
            archiveFileLeft: FileManager.default.fileExists(atPath: appSupport.appendingPathComponent("ArchivedTabs.json").path),
            crashCopy: crashCopy
        )

        weak let released = context?.history
        context = nil
        XCTAssertNil(released, "the store closes with its profile, before the next open")
        settingsStore.close()
        return opened
    }

    /// The spaces and windows rows as the global database held them before the app store, their tables made again if gone.
    private func writeLegacyGlobal(spaces: [Space], windows: [StoredWindow], actives: [UUID: UUID]) throws {
        let global = try SQLiteFixture(appSupport.appendingPathComponent("global.db"))
        try global.execute("""
            CREATE TABLE IF NOT EXISTS spaces (id TEXT PRIMARY KEY NOT NULL, name TEXT NOT NULL, icon TEXT NOT NULL,
                color TEXT NOT NULL, profileId TEXT NOT NULL, isPrivate BOOLEAN NOT NULL DEFAULT 0, activeTabId TEXT,
                sortOrder INTEGER NOT NULL DEFAULT 0, createdAt DATETIME NOT NULL, modifiedAt DATETIME NOT NULL,
                archiveAfterHours INTEGER NOT NULL DEFAULT 12, colorMode TEXT NOT NULL DEFAULT 'fixed',
                material TEXT NOT NULL DEFAULT 'solid');
            CREATE TABLE IF NOT EXISTS windows (sortOrder INTEGER PRIMARY KEY, frame TEXT NOT NULL, spaceId TEXT)
            """)
        try global.insert("""
            INSERT INTO spaces (id, name, icon, color, profileId, activeTabId, sortOrder, createdAt, modifiedAt)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
            """, spaces.map { space -> [Any?] in
                [space.id.uuidString, space.name, space.icon, space.color, space.profileId.uuidString, actives[space.id]?.uuidString,
                 space.sortOrder, SQLiteFixture.date(space.createdAt), SQLiteFixture.date(space.modifiedAt)]
            })
        try global.insert("INSERT INTO windows (sortOrder, frame, spaceId) VALUES (?, ?, ?)", windows.enumerated().map { slot, window -> [Any?] in
            [slot, NSStringFromRect(window.frame), window.spaceId?.uuidString]
        })
    }

    /// Everything the profile's store holds that the fixture wrote, one line each, in order.
    private func dump(_ core: LiloCore, _ fixture: Fixture) throws -> [String] {
        var lines: [String] = []
        for space in fixture.spaces {
            let activity = core.activity(of: space.id)
            // A space's active tab is its window's now: the history the import gives it heads with the one the space had.
            lines.append("space \(space.name) history \(activity?.history.map { name($0, fixture) } ?? [])")
            let folders = Dictionary(core.folderItems(of: space.id).map { ($0.item.itemId, $0.folder) }) { first, _ in first }
            func walk(_ parent: UUID?, depth: Int) {
                for item in core.children(of: parent, inSpace: space.id) {
                    let prefix = String(repeating: "  ", count: depth) + (parent == nil ? "\(item.section.rawValue) " : "")
                    switch item.kind {
                    case .tab:
                        let fields = core.tab(item.itemId, fields: Self.tabFields) ?? [:]
                        lines.append(prefix + "tab " + Self.tabFields.map { "\($0)=\(fields[$0].flatMap { $0 is NSNull ? nil : "\($0)" } ?? "-")" }.joined(separator: " ")
                            + " id=\(name(item.itemId, fixture))")
                    case .folder:
                        let folder = folders[item.itemId]
                        lines.append(prefix + "folder \(folder?.name ?? "?") color=\(folder?.color ?? "?") collapsed=\(folder?.isCollapsed ?? false)"
                            + " lock=\(folder?.lock.map { "\($0.allowsBiometrics)" } ?? "-") split=\(layout(folder?.splitLayout, fixture))")
                        walk(item.itemId, depth: depth + 1)
                    }
                }
            }
            walk(nil, depth: 1)
            let archive = try XCTUnwrap(JSONSerialization.jsonObject(with: core.handle("archive.list", ["space": space.id.uuidString])) as? [[String: Any]])
            for entry in archive {
                let at = (entry["archivedAt"] as? Double).map { Int64($0) } ?? -1
                let tab = entry["tab"] as? [String: Any] ?? [:]
                lines.append("  archived \(tab["url"] ?? "-") \(tab["title"] ?? "-") index=\(entry["index"] ?? "-") at=\(at) id=\(name((entry["id"] as? String).flatMap(UUID.init(uuidString:)), fixture))")
            }
        }
        for page in fixture.pages {
            let entry = try core.entry(forURL: page.url)
            lines.append("page \(page.url) \(entry?.title ?? "-") visits=\(entry?.visitCount ?? -1) last=\(entry.map { Int64($0.lastVisitTime) } ?? -1)"
                + " from=\(entry?.openedFrom ?? "-")")
        }
        let historyPage = try XCTUnwrap(JSONSerialization.jsonObject(with: core.handle("loadHistoryPage", ["period": "older"])) as? [String: Any])
        let rows = historyPage["rows"] as? [[String: Any]] ?? []
        lines.append("history rows \(rows.map { "\($0["url"] ?? "-"):\($0["visits"] ?? "-")" })")
        func bookmarks(_ parent: String, depth: Int) throws {
            let reply = try core.handle("bookmarks.getChildren", ["id": parent])
            for node in try XCTUnwrap(JSONSerialization.jsonObject(with: reply) as? [[String: Any]]) {
                lines.append(String(repeating: "  ", count: depth) + "bookmark \(node["title"] ?? "-") \(node["url"] ?? "folder") added=\(node["dateAdded"] ?? "-")")
                if node["url"] == nil, let id = node["id"] as? String { try bookmarks(id, depth: depth + 1) }
            }
        }
        lines.append("bookmarks bar")
        try bookmarks("1", depth: 1)
        lines.append("bookmarks other")
        try bookmarks("2", depth: 1)
        let icons = core.favicons(of: fixture.icons.map { "https://\($0.host)/page" }, partition: nil)
        for icon in fixture.icons {
            let found = icons[icon.host]
            lines.append("favicon \(icon.host) \(found?.dataURL ?? "-") color=\(found.map { $0.color.isEmpty ? "-" : $0.color } ?? "-") checked=\(found.map { Int64($0.checked) } ?? -1)")
        }
        return lines
    }

    private static let tabFields = ["url", "title", "isPinned", "isBookmarked", "isClosed", "customTitle", "homeURL", "homeTitle", "kind", "cwd"]

    private func name(_ id: UUID?, _ fixture: Fixture) -> String {
        id.map { fixture.names[$0] ?? $0.uuidString } ?? "-"
    }

    private func layout(_ layout: SplitLayout?, _ fixture: Fixture) -> String {
        switch layout {
        case nil: "-"
        case let .pane(tabId): name(tabId, fixture)
        case let .split(vertical, ratio, first, second): "(\(vertical ? "v" : "h") \(ratio) \(self.layout(first, fixture)) \(self.layout(second, fixture)))"
        }
    }

    // MARK: - Fixture

    private struct Page {
        var url: String
        var title: String
        var visits: [Date]
        var openedFrom: String?
    }

    private struct Fixture {
        var profileId: UUID
        var spaces: [Space]
        var names: [UUID: String]
        var pages: [Page]
        var icons: [(host: String, dataURL: String, color: String?, updatedAt: Date)]
        var settings: [String: String]
        var windows: [StoredWindow]
        var expected: [String]
    }

    /// Writes a profile as the app wrote it before lilo-core: its databases through the same migrations, every row and
    /// blob in the shape the old stores gave it.
    private func writeFixture() throws -> Fixture {
        var names: [UUID: String] = [:]
        func id(_ name: String) -> UUID {
            let id = UUID()
            names[id] = name
            return id
        }
        func tab(_ name: String, _ url: String?, pinned: Bool = false, bookmarked: Bool = false, closed: Bool = false,
                 custom: String? = nil, kind: String? = nil, cwd: String? = nil) -> LegacyNode {
            let home = pinned || bookmarked
            return .tab(LegacyTab(id: id(name), url: url, title: "\(name) title", faviconDominantColor: "#102030", isPinned: pinned, isBookmarked: bookmarked,
                                  isClosed: closed, homeURL: home ? url : nil, homeTitle: home ? "\(name) home" : nil,
                                  homeFaviconDominantColor: nil, kind: kind, cwd: cwd, resumeCommand: nil, customTitle: custom,
                                  pageColor: nil, agentId: nil, agentSessionId: nil))
        }
        func folder(_ name: String, _ children: [LegacyNode], collapsed: Bool = false, lock: Bool? = nil, split: LegacyLayout? = nil) -> LegacyNode {
            .folder(LegacyFolder(id: id(name), name: name, color: "#5865f2", isCollapsed: collapsed, children: children, splitLayout: split,
                                 lock: lock.map(LegacyLock.init), isAgentOwned: nil))
        }
        func tabId(_ node: LegacyNode) -> UUID {
            if case let .tab(tab) = node { return tab.id }
            return UUID()
        }

        let profileId = UUID()
        let left = tab("left", "https://left.example.com/")
        let top = tab("top", "https://top.example.com/")
        let bottom = tab("bottom", "https://bottom.example.com/")
        let split = LegacyLayout.split(vertical: true, ratio: 0.4, first: .pane(tabId: tabId(left)),
                                       second: .split(vertical: false, ratio: 0.5, first: .pane(tabId: tabId(top)), second: .pane(tabId: tabId(bottom))))
        let recent = tab("recent", "https://recent.example.com/")
        let work = LegacyTree(
            pinned: [
                tab("mail", "https://mail.example.com/inbox", pinned: true, custom: "Mail"),
                tab("docs", "https://docs.example.com/", pinned: true, closed: true),
                folder("Pinned folder", [tab("calendar", "https://calendar.example.com/", pinned: true)], collapsed: true)
            ],
            unpinned: [
                tab("terminal", nil, kind: "terminal", cwd: "/tmp/example-project"),
                folder("Research", [
                    tab("paper", "https://paper.example.com/"),
                    folder("Nested", [
                        tab("notes", "https://notes.example.com/"),
                        folder("Deepest", [tab("secret", "https://secret.example.com/")], lock: true)
                    ])
                ]),
                folder("", [left, top, bottom], split: split),
                recent
            ],
            bookmarked: [tab("bookmarked", "https://saved.example.com/", bookmarked: true)]
        )
        let workActive = tabId(recent)
        let paper = names.first { $0.value == "paper" }!.key
        let workState = LegacyState(activeTabId: workActive, activationHistory: [workActive, paper, tabId(left)], tree: work,
                                    viewedAt: [workActive: Date(timeIntervalSince1970: 1_760_000_000)])
        let homeFirst = tab("news", "https://news.example.com/")
        let homeSecond = tab("shop", "https://shop.example.com/")
        let home = LegacyTree(pinned: [tab("music", "https://music.example.com/", pinned: true)], unpinned: [homeFirst, homeSecond], bookmarked: [])
        let homeState = LegacyState(activeTabId: tabId(homeFirst), activationHistory: [tabId(homeFirst), tabId(homeSecond)], tree: home, viewedAt: [:])

        let spaces = [
            Space(name: "Work", icon: "W", color: "#5865f2", profileId: profileId, sortOrder: 0),
            Space(name: "Home", icon: "H", color: "#3ba55c", profileId: profileId, sortOrder: 1)
        ]
        let settings = ["searchEngine": "duckduckgo", "sidebarWidth": "300.0", "httpsOnly": "true", "tabPosition": "left"]
        let windows = [
            StoredWindow(number: 1, frame: NSRect(x: 0, y: 0, width: 1200, height: 800), spaceId: spaces[0].id),
            StoredWindow(number: 2, frame: NSRect(x: 40, y: 40, width: 1000, height: 700), spaceId: spaces[1].id)
        ]
        let day: TimeInterval = 86_400
        let base = Date(timeIntervalSince1970: 1_750_000_000)
        let pages = [
            Page(url: "https://news.example.com/", title: "News", visits: [base, base.addingTimeInterval(day), base.addingTimeInterval(3 * day)]),
            Page(url: "https://paper.example.com/", title: "Paper", visits: [base.addingTimeInterval(2 * day)], openedFrom: "example-project · main"),
            Page(url: "https://example.com/once", title: "Once", visits: [base.addingTimeInterval(-day)])
        ]
        let icons: [(host: String, dataURL: String, color: String?, updatedAt: Date)] = [
            ("mail.example.com", "data:image/png;base64,TUFJTA==", "#112233", base),
            ("news.example.com", "data:image/png;base64,TkVXUw==", nil, base.addingTimeInterval(day))
        ]

        let global = try SQLiteFixture(appSupport.appendingPathComponent("global.db"))
        try global.execute("""
            CREATE TABLE profiles (id TEXT PRIMARY KEY NOT NULL, name TEXT NOT NULL DEFAULT 'Default', isDefault BOOLEAN NOT NULL,
                createdAt DATETIME NOT NULL, modifiedAt DATETIME NOT NULL, color TEXT NOT NULL DEFAULT '#92a8ff');
            CREATE TABLE settings (key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL)
            """)
        try global.insert("INSERT INTO profiles (id, name, isDefault, createdAt, modifiedAt) VALUES (?, 'Default', 1, ?, ?)",
                          [[profileId.uuidString, SQLiteFixture.date(base), SQLiteFixture.date(base)]])
        try global.insert("INSERT INTO settings (key, value) VALUES (?, ?)", settings.map { [$0.key, $0.value] })
        try writeLegacyGlobal(spaces: spaces, windows: windows, actives: [spaces[0].id: workActive, spaces[1].id: tabId(homeFirst)])
        let profileDirectory = appSupport.appendingPathComponent("Profiles/\(profileId.uuidString)")
        try FileManager.default.createDirectory(at: profileDirectory, withIntermediateDirectories: true)
        let profile = try SQLiteFixture(profileDirectory.appendingPathComponent("lilo.db"))
        try profile.execute("""
            CREATE TABLE spaceTabStates (spaceId TEXT PRIMARY KEY NOT NULL, version INTEGER NOT NULL, codec TEXT NOT NULL,
                state BLOB NOT NULL, updatedAt DATETIME NOT NULL);
            CREATE TABLE history (id TEXT PRIMARY KEY NOT NULL, url TEXT NOT NULL, title TEXT NOT NULL DEFAULT '',
                visitCount INTEGER NOT NULL DEFAULT 1, lastVisitedAt DATETIME NOT NULL, openedFrom TEXT, host TEXT NOT NULL DEFAULT '');
            CREATE TABLE historyVisit (id INTEGER PRIMARY KEY, pageId TEXT NOT NULL, visitedAt DATETIME NOT NULL, openedFrom TEXT);
            CREATE TABLE chromeBookmarks (id TEXT PRIMARY KEY, parentId TEXT, index_ INTEGER, url TEXT, title TEXT NOT NULL DEFAULT '',
                dateAdded INTEGER, dateGroupModified INTEGER);
            INSERT INTO chromeBookmarks (id, parentId, index_, title) VALUES
                ('0', NULL, NULL, 'Bookmarks'), ('1', '0', 0, 'Bookmarks bar'), ('2', '0', 1, 'Other bookmarks');
            CREATE TABLE favicons (host TEXT PRIMARY KEY NOT NULL, dataURL TEXT NOT NULL, dominantColor TEXT, updatedAt DATETIME NOT NULL)
            """)
        let encoder = PropertyListEncoder()
        encoder.outputFormat = .binary
        try profile.insert("INSERT INTO spaceTabStates (spaceId, version, codec, state, updatedAt) VALUES (?, 1, 'bplist', ?, ?)",
                           zip(spaces, [workState, homeState]).map { space, state -> [Any?] in
                               [space.id.uuidString, try encoder.encode(state), SQLiteFixture.date(base)]
                           })
        var visits: [[Any?]] = []
        try profile.insert("INSERT INTO history (id, url, title, visitCount, lastVisitedAt, openedFrom, host) VALUES (?, ?, ?, ?, ?, ?, ?)",
                           pages.map { page -> [Any?] in
                               let pageId = UUID().uuidString
                               for visit in page.visits {
                                   visits.append([pageId, SQLiteFixture.date(visit), visit == page.visits.max() ? page.openedFrom : nil])
                               }
                               return [pageId, page.url, page.title, page.visits.count, SQLiteFixture.date(page.visits.max()!), page.openedFrom,
                                       URL(string: page.url)?.host() ?? ""]
                           })
        try profile.insert("INSERT INTO historyVisit (pageId, visitedAt, openedFrom) VALUES (?, ?, ?)", visits)
        try profile.execute("""
            INSERT INTO chromeBookmarks (id, parentId, index_, url, title, dateAdded, dateGroupModified) VALUES
                ('10', '1', 0, NULL, 'Work links', 1700000000000, 1700000500000),
                ('11', '10', 1, 'https://wiki.example.com/', 'Wiki', 1700000100000, NULL),
                ('12', '10', 0, NULL, 'Team', 1700000200000, 1700000300000),
                ('13', '12', 0, 'https://team.example.com/', 'Team page', 1700000300000, NULL),
                ('14', '1', 1, 'https://example.com/', 'Example', 1700000400000, NULL),
                ('15', '2', 0, 'https://other.example.com/', 'Other', 1700000600000, NULL)
            """)
        try profile.insert("INSERT INTO favicons (host, dataURL, dominantColor, updatedAt) VALUES (?, ?, ?, ?)",
                           icons.map { [$0.host, $0.dataURL, $0.color, SQLiteFixture.date($0.updatedAt)] })
        let archived = [
            LegacyArchived(id: id("archived old"), spaceId: spaces[0].id, url: URL(string: "https://old.example.com/")!, title: "Old",
                           archivedAt: base, index: nil),
            LegacyArchived(id: id("archived home"), spaceId: spaces[1].id, url: URL(string: "https://home-old.example.com/")!, title: "Home old",
                           archivedAt: base.addingTimeInterval(day), index: 1),
            LegacyArchived(id: id("archived new"), spaceId: spaces[0].id, url: URL(string: "https://new.example.com/")!, title: "New",
                           archivedAt: base.addingTimeInterval(2 * day), index: 0)
        ]
        try JSONEncoder().encode(archived).write(to: appSupport.appendingPathComponent("ArchivedTabs.json"))

        func tabLine(_ tab: LegacyTab) -> String {
            let values: [String: String] = [
                "url": tab.url ?? "-", "title": tab.title, "isPinned": tab.isPinned ? "1" : "0", "isBookmarked": tab.isBookmarked ? "1" : "0",
                "isClosed": tab.isClosed ? "1" : "0", "customTitle": tab.customTitle ?? "-", "homeURL": tab.homeURL ?? "-",
                "homeTitle": tab.homeTitle ?? "-", "kind": tab.kind ?? "-", "cwd": tab.cwd ?? "-"
            ]
            return "tab " + Self.tabFields.map { "\($0)=\(values[$0]!)" }.joined(separator: " ") + " id=\(names[tab.id]!)"
        }
        func layoutLine(_ layout: LegacyLayout?) -> String {
            switch layout {
            case nil: "-"
            case let .pane(tabId): names[tabId]!
            case let .split(vertical, ratio, first, second): "(\(vertical ? "v" : "h") \(ratio) \(layoutLine(first)) \(layoutLine(second)))"
            }
        }
        var expected: [String] = []
        func walk(_ nodes: [LegacyNode], section: String?, depth: Int) {
            for node in nodes {
                let prefix = String(repeating: "  ", count: depth) + (section.map { "\($0) " } ?? "")
                switch node {
                case let .tab(tab):
                    expected.append(prefix + tabLine(tab))
                case let .folder(folder):
                    expected.append(prefix + "folder \(folder.name) color=\(folder.color) collapsed=\(folder.isCollapsed)"
                        + " lock=\(folder.lock.map { "\($0.allowsBiometrics)" } ?? "-") split=\(layoutLine(folder.splitLayout))")
                    walk(folder.children, section: nil, depth: depth + 1)
                }
            }
        }
        let archivedBySpace = Dictionary(grouping: archived.reversed(), by: \.spaceId)
        for (space, state) in zip(spaces, [workState, homeState]) {
            let history = state.activationHistory.map { names[$0]! }
            expected.append("space \(space.name) history \(history)")
            walk(state.tree.pinned, section: "pinned", depth: 1)
            walk(state.tree.unpinned, section: "unpinned", depth: 1)
            walk(state.tree.bookmarked, section: "bookmarked", depth: 1)
            for entry in archivedBySpace[space.id] ?? [] {
                expected.append("  archived \(entry.url.absoluteString) \(entry.title) index=\(entry.index.map(String.init) ?? "-") at=\(Int64(entry.archivedAt.timeIntervalSince1970 * 1000))"
                    + " id=\(names[entry.id]!)")
            }
        }
        for page in pages {
            expected.append("page \(page.url) \(page.title) visits=\(page.visits.count) last=\(Int64(page.visits.max()!.timeIntervalSince1970 * 1000))"
                + " from=\(page.openedFrom ?? "-")")
        }
        expected += [
            "bookmarks bar",
            "  bookmark Work links folder added=1700000000000",
            "    bookmark Team folder added=1700000200000",
            "      bookmark Team page https://team.example.com/ added=1700000300000",
            "    bookmark Wiki https://wiki.example.com/ added=1700000100000",
            "  bookmark Example https://example.com/ added=1700000400000",
            "bookmarks other",
            "  bookmark Other https://other.example.com/ added=1700000600000"
        ]
        for icon in icons {
            expected.append("favicon \(icon.host) \(icon.dataURL) color=\(icon.color ?? "-") checked=\(Int64(icon.updatedAt.timeIntervalSince1970 * 1000))")
        }
        return Fixture(profileId: profileId, spaces: spaces, names: names, pages: pages, icons: icons, settings: settings, windows: windows,
                       expected: expected)
    }
}

// MARK: - The shapes the app saved before lilo-core, as their Codable types encoded them

private struct LegacyState: Encodable {
    var version = 1
    var activeTabId: UUID?
    var activationHistory: [UUID]
    var tree: LegacyTree
    var viewedAt: [UUID: Date]
}

private struct LegacyTree: Encodable {
    var pinned: [LegacyNode]
    var unpinned: [LegacyNode]
    var bookmarked: [LegacyNode]
}

private indirect enum LegacyNode: Encodable {
    case tab(LegacyTab)
    case folder(LegacyFolder)
}

/// Optional fields go absent when nil, and `kind` is absent for a web tab, as the old encoder wrote them.
private struct LegacyTab: Encodable {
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
    var kind: String?
    var cwd: String?
    var resumeCommand: String?
    var customTitle: String?
    var pageColor: String?
    var agentId: String?
    var agentSessionId: String?
}

private struct LegacyFolder: Encodable {
    var id: UUID
    var name: String
    var color: String
    var isCollapsed: Bool
    var children: [LegacyNode]
    var splitLayout: LegacyLayout?
    var lock: LegacyLock?
    var isAgentOwned: Bool?
}

private struct LegacyLock: Encodable {
    var allowsBiometrics: Bool
}

private indirect enum LegacyLayout: Encodable {
    case pane(tabId: UUID)
    case split(vertical: Bool, ratio: Double, first: LegacyLayout, second: LegacyLayout)
}

/// An entry of ArchivedTabs.json, its date in JSONEncoder's default: seconds since 2001.
private struct LegacyArchived: Encodable {
    var id: UUID
    var spaceId: UUID
    var url: URL
    var title: String
    var archivedAt: Date
    var index: Int?
}
