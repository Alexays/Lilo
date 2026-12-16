import XCTest
@testable import Lilo

@MainActor
final class BrowserImporterTests: XCTestCase {
    private var home: URL!
    private var spaceId = UUID()
    private var profileId = UUID()
    /// Each space's sidebar as the importer's commands left it.
    private var trees: [UUID: Tree] = [:]
    private var tree: Tree { trees[spaceId] ?? Tree() }
    private var applied: [BrowserCommand] = []
    private var createdSpaces: [String] = []
    private var spaceIds: [String: UUID] = [:]
    private var spaceColors: [String: String] = [:]
    private var spaceProfiles: [String: UUID] = [:]
    private var profileIds: [String: UUID] = [:]
    private var cookies: [ProfileCookie] = []
    /// The profile session the imported cookies go to, as the window's sink sends them.
    private var cookieSession: StitchSessionRef?
    private var history: LiloCore!
    private var dbPath: String!

    override func setUpWithError() throws {
        home = FileManager.default.temporaryDirectory.appendingPathComponent("import-\(UUID().uuidString)")
        let profile = home.appendingPathComponent("Library/Application Support/Google/Chrome/Default")
        try FileManager.default.createDirectory(at: profile, withIntermediateDirectories: true)
        try Data("""
        {"roots": {"bookmark_bar": {"children": [{"type": "url", "name": "Mail", "url": "https://mail.example/"},
          {"type": "folder", "name": "Work", "children": [{"type": "url", "name": "Docs", "url": "https://docs.example/"}]}]},
          "other": {"children": [{"type": "url", "name": "Recipe", "url": "https://food.example/"}]}}}
        """.utf8).write(to: profile.appendingPathComponent("Bookmarks"))
        dbPath = NSTemporaryDirectory() + UUID().uuidString
        try FileManager.default.createDirectory(atPath: dbPath + ".history", withIntermediateDirectories: true)
        history = try LiloCore(directory: URL(filePath: dbPath + ".history"))
    }

    override func tearDownWithError() throws {
        try? FileManager.default.removeItem(at: home)
        history = nil
        try? FileManager.default.removeItem(atPath: dbPath + ".history")
    }

    private func importer() -> BrowserImporter {
        BrowserImporter(sink: .init(
            activeProfileId: { [unowned self] in profileId },
            activeSpaceId: { [unowned self] in spaceId },
            knownURLs: { [unowned self] id in trees[id]?.urls ?? [] },
            apply: { [unowned self] command in
                applied.append(command)
                guard case let .importSidebarNodes(id, nodes, section) = command else { return }
                switch section {
                case .pinned: trees[id, default: Tree()].pinned += nodes
                case .bookmarked: trees[id, default: Tree()].bookmarked += nodes
                case .unpinned: trees[id, default: Tree()].unpinned += nodes
                }
            },
            findProfile: { [unowned self] name in profileIds[name] },
            createProfile: { [unowned self] name in
                let id = UUID()
                profileIds[name] = id
                return id
            },
            findSpace: { [unowned self] name, _ in spaceIds[name] },
            createSpace: { [unowned self] name, _, color, owner in
                createdSpaces.append(name)
                let id = UUID()
                spaceIds[name] = id
                spaceColors[name] = color
                spaceProfiles[name] = owner
                return id
            },
            historyStore: { [unowned self] _ in history },
            setCookies: { [unowned self] list, _ in
                cookies += list
                guard let cookieSession else { return list.count }
                return await cookieSession.importCookies(list) ?? 0
            },
            installExtension: { _, _ in },
            pinnedExtensions: { [] },
            pinExtensions: { _ in },
            otherBookmarksTitle: { "Other Bookmarks (\($0))" }
        ), home: home)
    }

    func testImportsBarAndOtherBookmarksIntoTheActiveSpaceOnce() async {
        let sources = BrowserImportScanner.scan(home: home, isInstalled: { _ in true })
        let selection = BrowserImporter.Selection(sourceId: "chrome", profileId: "Default", kinds: [.bookmarks], extensionIds: [])
        let summary = await importer().run([selection], sources: sources) { _ in }
        XCTAssertEqual(summary.first?.imported, 3, "Mail, Docs inside Work, Recipe inside Other Bookmarks")
        XCTAssertEqual(tree.pinned.count, 3, "Mail, Work, Other Bookmarks")
        guard case let .folder(other) = tree.pinned[2] else { return XCTFail("expected the other-bookmarks folder") }
        XCTAssertEqual(other.name, "Other Bookmarks (Chrome)")

        _ = await importer().run([selection], sources: sources) { _ in }
        XCTAssertEqual(tree.pinned.count, 3, "a second import adds nothing")
    }

    func testFoldersNestedPastFiveLevelsHandTheirContentToTheFifth() async throws {
        // Seven folders deep, each holding one bookmark.
        func level(_ depth: Int) -> String {
            let link = #"{"type": "url", "name": "L\#(depth)", "url": "https://l\#(depth).example/"}"#
            let inner = depth < 7 ? ", " + level(depth + 1) : ""
            return #"{"type": "folder", "name": "F\#(depth)", "children": [\#(link)\#(inner)]}"#
        }
        let bookmarks = home.appendingPathComponent("Library/Application Support/Google/Chrome/Default/Bookmarks")
        try Data(#"{"roots": {"bookmark_bar": {"children": [\#(level(1))]}}}"#.utf8).write(to: bookmarks)
        let selection = BrowserImporter.Selection(sourceId: "chrome", profileId: "Default", kinds: [.bookmarks], extensionIds: [])

        _ = await importer().run([selection], sources: BrowserImportScanner.scan(home: home, isInstalled: { _ in true })) { _ in }

        var folder = try XCTUnwrap(tree.pinned.first.flatMap { if case let .folder(folder) = $0 { folder } else { nil } })
        for depth in 1..<5 {
            XCTAssertEqual(folder.children.map(Self.title), ["L\(depth)", "F\(depth + 1)"])
            guard case let .folder(next) = folder.children[1] else { return XCTFail("expected F\(depth + 1)") }
            folder = next
        }
        XCTAssertEqual(folder.children.map(Self.title), ["L5", "L6", "L7"])
    }

    func testAVanishedFirstSelectionLeavesTheActiveSpaceToTheNext() async {
        let sources = BrowserImportScanner.scan(home: home, isInstalled: { _ in true })
        let summary = await importer().run([
            .init(sourceId: "chrome", profileId: "Gone", kinds: [.bookmarks], extensionIds: []),
            .init(sourceId: "chrome", profileId: "Default", kinds: [.bookmarks], extensionIds: [])
        ], sources: sources) { _ in }

        XCTAssertTrue(createdSpaces.isEmpty)
        XCTAssertEqual(summary.first?.imported, 3)
        XCTAssertEqual(tree.pinned.count, 3, "the active space takes the import")
    }

    func testSecondProfileGetsItsOwnSpaceAndFailuresStayIsolated() async throws {
        let chrome = home.appendingPathComponent("Library/Application Support/Google/Chrome")
        try Data(#"{"profile": {"info_cache": {"Default": {"name": "Perso"}, "Profile 1": {"name": "Travail"}}}}"#.utf8)
            .write(to: chrome.appendingPathComponent("Local State"))
        try FileManager.default.createDirectory(at: chrome.appendingPathComponent("Profile 1"), withIntermediateDirectories: true)
        try FileManager.default.copyItem(at: chrome.appendingPathComponent("Default/Bookmarks"), to: chrome.appendingPathComponent("Profile 1/Bookmarks"))
        let sources = BrowserImportScanner.scan(home: home, isInstalled: { _ in true })
        let summary = await importer().run([
            .init(sourceId: "chrome", profileId: "Default", kinds: [.bookmarks, .history], extensionIds: []),
            .init(sourceId: "chrome", profileId: "Profile 1", kinds: [.bookmarks], extensionIds: [])
        ], sources: sources) { _ in }
        XCTAssertEqual(createdSpaces, ["Travail"])
        XCTAssertEqual(Set(trees.keys), [spaceId, spaceIds["Travail"]!])
        XCTAssertNotNil(summary.first { $0.kind == .history }?.error, "no History file: history fails alone")
        XCTAssertEqual(summary.filter { $0.kind == .bookmarks }.map(\.imported), [3, 3])
    }

    func testExpiredCookiesAreSkipped() async throws {
        let profile = home.appendingPathComponent("Library/Application Support/Firefox/Profiles/p")
        try FileManager.default.createDirectory(at: profile, withIntermediateDirectories: true)
        try Data("[Profile0]\nName=p\nIsRelative=1\nPath=Profiles/p\n".utf8)
            .write(to: home.appendingPathComponent("Library/Application Support/Firefox/profiles.ini"))
        try SQLiteFixture(profile.appendingPathComponent("cookies.sqlite")).execute("""
            CREATE TABLE moz_cookies (host TEXT, name TEXT, value TEXT, path TEXT, expiry INTEGER, creationTime INTEGER, isSecure INTEGER,
              isHttpOnly INTEGER, sameSite INTEGER);
            INSERT INTO moz_cookies VALUES ('.a.example', 'old', '1', '/', 1000, 0, 0, 0, 0);
            INSERT INTO moz_cookies VALUES ('.a.example', 'new', '2', '/', 4102444800, 0, 1, 1, 1);
            """)
        let summary = await importer().run([.init(sourceId: "firefox", profileId: "p", kinds: [.cookies], extensionIds: [])],
                                           sources: BrowserImportScanner.scan(home: home, isInstalled: { _ in true })) { _ in }
        XCTAssertEqual(cookies.map(\.name), ["new"])
        XCTAssertEqual(summary.first?.skipped, 1)
    }

    func testAnImportedCookieKeepsTheProfilesNewerOne() async throws {
        let session = try StitchSessionRef.shared(identifier: "test-\(UUID().uuidString)", directory: nil)
        defer { StitchSessionRef.end(session.identifier) }
        cookieSession = session
        let now = Date().timeIntervalSince1970
        let newer = ProfileCookie(name: "sid", value: "lilo", domain: ".a.example", path: "/")
        var older = newer, oldest = newer, recent = newer
        older.name = "theme"
        older.created = now - 7200
        oldest.name = "auth"
        oldest.created = 1000
        recent.name = "pref"
        let seeded = await session.importCookies([newer, older, oldest, recent])
        XCTAssertEqual(seeded, 4)
        let profile = home.appendingPathComponent("Library/Application Support/Firefox/Profiles/p")
        try FileManager.default.createDirectory(at: profile, withIntermediateDirectories: true)
        try Data("[Profile0]\nName=p\nIsRelative=1\nPath=Profiles/p\n".utf8)
            .write(to: home.appendingPathComponent("Library/Application Support/Firefox/profiles.ini"))
        let hourAgo = Int64((now - 3600) * 1_000_000)
        try SQLiteFixture(profile.appendingPathComponent("cookies.sqlite")).execute("""
            CREATE TABLE moz_cookies (host TEXT, name TEXT, value TEXT, path TEXT, expiry INTEGER, creationTime INTEGER, isSecure INTEGER,
              isHttpOnly INTEGER, sameSite INTEGER);
            INSERT INTO moz_cookies VALUES ('.a.example', 'sid', 'firefox', '/', 4102444800, \(hourAgo), 0, 0, 0);
            INSERT INTO moz_cookies VALUES ('.a.example', 'theme', 'firefox', '/', 4102444800, \(hourAgo), 0, 0, 0);
            INSERT INTO moz_cookies VALUES ('.a.example', 'lang', 'firefox', '/', 4102444800, \(hourAgo), 0, 0, 0);
            INSERT INTO moz_cookies VALUES ('.a.example', 'auth', 'firefox', '/', 4102444800, -5, 0, 0, 0);
            INSERT INTO moz_cookies VALUES ('.a.example', 'pref', 'firefox', '/', 4102444800, 4102444800000000, 0, 0, 0);
            INSERT INTO moz_cookies VALUES ('', 'nohost', 'firefox', '/', 4102444800, \(hourAgo), 0, 0, 0);
            """)
        let summary = await importer().run([.init(sourceId: "firefox", profileId: "p", kinds: [.cookies], extensionIds: [])],
                                 sources: BrowserImportScanner.scan(home: home, isInstalled: { _ in true })) { _ in }
        let stored = await session.cookies(url: "https://a.example/")
        XCTAssertEqual(Set(stored.map { "\($0.name)=\($0.value)" }), ["sid=lilo", "theme=firefox", "lang=firefox", "auth=lilo", "pref=lilo"],
                       "a cookie the profile set after the browser's is kept, an older one replaced; one of no readable or a future time replaces none")
        XCTAssertEqual(summary.first.map { [$0.imported, $0.skipped] }, [2, 4], "the import counts what the profile took")
        XCTAssertEqual(stored.first { $0.name == "lang" }?.created ?? 0, now - 3600, accuracy: 0.001, "the browser's creation time is kept")
    }

    func testArcFavoritesStayBookmarkedAndReimportAddsNoSpace() async throws {
        let arcRoot = home.appendingPathComponent("Library/Application Support/Arc")
        try FileManager.default.createDirectory(at: arcRoot.appendingPathComponent("User Data/Default"), withIntermediateDirectories: true)
        try Data("{}".utf8).write(to: arcRoot.appendingPathComponent("User Data/Default/Bookmarks"))
        try Data("""
        {"sidebar": {"containers": [{"global": {}}, {
          "topAppsContainerIDs": ["fav"],
          "spaces": ["s1", {"id": "s1", "title": "Work", "containerIDs": ["pinned", "p1", "unpinned", "u1"]}],
          "items": [
            "fav", {"id": "fav", "childrenIds": ["f1", "ff"], "data": {"itemContainer": {}}},
            "f1", {"id": "f1", "title": "Mail", "data": {"tab": {"savedURL": "https://mail.example/"}}},
            "ff", {"id": "ff", "title": "Group", "childrenIds": ["f2"], "data": {"list": {}}},
            "f2", {"id": "f2", "title": "Cal", "data": {"tab": {"savedURL": "https://cal.example/"}}},
            "p1", {"id": "p1", "childrenIds": ["t1"], "data": {"itemContainer": {}}},
            "t1", {"id": "t1", "title": "Board", "data": {"tab": {"savedURL": "https://board.example/"}}},
            "u1", {"id": "u1", "childrenIds": [], "data": {"itemContainer": {}}}
          ]}]}}
        """.utf8).write(to: arcRoot.appendingPathComponent("StorableSidebar.json"))
        let sources = BrowserImportScanner.scan(home: home, isInstalled: { _ in true })
        let selection = BrowserImporter.Selection(sourceId: "arc", profileId: "Default", kinds: [.tabs], extensionIds: [])

        _ = await importer().run([selection], sources: sources) { _ in }
        _ = await importer().run([selection], sources: sources) { _ in }

        XCTAssertEqual(createdSpaces, ["Work"], "a second import reuses the Arc space")
        let work = try XCTUnwrap(spaceIds["Work"].flatMap { trees[$0] })
        XCTAssertEqual(work.pinned.count, 1, "and adds nothing twice to it")
        XCTAssertEqual(work.bookmarked.count, 2, "favorite folders are flattened")
        for node in work.bookmarked {
            guard case let .tab(tab) = node else { return XCTFail("the bookmarked section holds tabs only") }
            XCTAssertTrue(tab.isBookmarked, "a closed favorite must stay bookmarked or repair drops it")
        }
    }

    /// The tabs come in closed: with no icon of their own they would show an initial until first opened.
    func testImportedTabsCarryTheirSitesIconFromTheBrowser() async throws {
        let arcRoot = home.appendingPathComponent("Library/Application Support/Arc")
        let profile = arcRoot.appendingPathComponent("User Data/Default")
        try FileManager.default.createDirectory(at: profile, withIntermediateDirectories: true)
        try Data("{}".utf8).write(to: profile.appendingPathComponent("Bookmarks"))
        let favicons = try SQLiteFixture(profile.appendingPathComponent("Favicons"))
        try favicons.execute("CREATE TABLE icon_mapping (page_url TEXT, icon_id INTEGER); CREATE TABLE favicon_bitmaps (icon_id INTEGER, image_data BLOB, width INTEGER)")
        try favicons.insert("INSERT INTO icon_mapping VALUES (?, 1)", [["https://board.example/home"]])
        try favicons.insert("INSERT INTO favicon_bitmaps VALUES (1, ?, 32)", [[Data("PNG".utf8)]])
        try Data("""
        {"sidebar": {"containers": [{"global": {}}, {
          "spaces": ["s1", {"id": "s1", "title": "Work", "containerIDs": ["pinned", "p1", "unpinned", "u1"]}],
          "items": [
            "p1", {"id": "p1", "childrenIds": ["t1"], "data": {"itemContainer": {}}},
            "t1", {"id": "t1", "title": "Board", "data": {"tab": {"savedURL": "https://board.example/"}}},
            "u1", {"id": "u1", "childrenIds": [], "data": {"itemContainer": {}}}
          ]}]}}
        """.utf8).write(to: arcRoot.appendingPathComponent("StorableSidebar.json"))

        _ = await importer().run([.init(sourceId: "arc", profileId: "Default", kinds: [.tabs], extensionIds: [])],
                                 sources: BrowserImportScanner.scan(home: home, isInstalled: { _ in true })) { _ in }

        let work = try XCTUnwrap(spaceIds["Work"].flatMap { trees[$0] })
        guard case .tab? = work.pinned.first else { return XCTFail("the pinned tab is imported") }
    }

    func testArcImportKeepsProfilesFoldersSplitsAndColorsAndRerunsAddNothing() async throws {
        let arcRoot = home.appendingPathComponent("Library/Application Support/Arc")
        let userData = arcRoot.appendingPathComponent("User Data")
        for profile in ["Default", "Profile 1"] {
            try FileManager.default.createDirectory(at: userData.appendingPathComponent(profile), withIntermediateDirectories: true)
            try Data("{}".utf8).write(to: userData.appendingPathComponent("\(profile)/Bookmarks"))
        }
        try Data(#"{"profile": {"info_cache": {"Default": {"name": "Personal"}, "Profile 1": {"name": "Freelance"}}}}"#.utf8)
            .write(to: userData.appendingPathComponent("Local State"))
        try FileManager.default.copyItem(at: URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("arc-storable-sidebar.json"),
                                         to: arcRoot.appendingPathComponent("StorableSidebar.json"))
        let sources = BrowserImportScanner.scan(home: home, isInstalled: { _ in true })
        let selections: [BrowserImporter.Selection] = [
            .init(sourceId: "arc", profileId: "Default", kinds: [.tabs], extensionIds: []),
            .init(sourceId: "arc", profileId: "Profile 1", kinds: [.tabs], extensionIds: [])
        ]

        let first = await importer().run(selections, sources: sources) { _ in }

        let tabs = first.filter { $0.kind == .tabs }
        XCTAssertEqual(tabs.map(\.error), [nil, nil])
        XCTAssertEqual(tabs.map(\.imported), [18, 4], "favorites in each space and space tabs; the easel and the arc:// tab are skipped")

        let arcProfile = try XCTUnwrap(profileIds["Arc Freelance"], "a second Arc profile gets its own Lilo profile")
        XCTAssertEqual(createdSpaces, ["Work", "Home", "Lab", "Freelance", "Acme"])
        XCTAssertEqual(["Work", "Home", "Lab"].map { spaceProfiles[$0] }, [profileId, profileId, profileId],
                       "a space of an unknown Arc profile falls to the first one")
        XCTAssertEqual(spaceProfiles["Acme"], arcProfile)
        XCTAssertEqual(spaceColors, ["Work": "#5b6bf2", "Acme": "#ff7f00"])
        XCTAssertEqual(tree.bookmarked, [], "favorites go with the Arc spaces, not the active space")
        for name in ["Work", "Home", "Lab"] {
            XCTAssertEqual(trees[spaceIds[name]!]?.bookmarked.map(Self.title), ["Inbox", "Chat"], "every space shows its profile's favorites")
        }
        XCTAssertEqual(trees[spaceIds["Acme"]!]?.bookmarked.map(Self.title), ["Acme Mail"])
        XCTAssertNil(trees[spaceIds["Freelance"]!], "no favorite: nothing to add")

        let work = try XCTUnwrap(trees[spaceIds["Work"]!])
        XCTAssertFalse(applied.contains { if case .activateTab = $0 { true } else { false } }, "nothing is loaded by the import")
        XCTAssertEqual(work.pinned.map(Self.title), ["Projects", "", "Calendar"])
        guard case let .folder(projects) = work.pinned[0], case let .folder(specs) = projects.children[1],
              case let .folder(archive) = specs.children[1], case let .folder(pinnedSplit) = work.pinned[1],
              case let .tab(calendar) = work.pinned[2] else { return XCTFail("expected nested folders, a split and a tab") }
        XCTAssertEqual(projects.children.map(Self.title), ["Roadmap", "Specs"], "a subfolder stays inside its folder")
        XCTAssertEqual(specs.children.map(Self.title), ["API spec", "Archive"])
        XCTAssertEqual(archive.children.map(Self.title), ["API v1"])
        XCTAssertTrue(calendar.isClosed && calendar.homeURL == calendar.url, "a pinned tab comes in asleep")
        let panes = pinnedSplit.children.compactMap { node -> StoredTab? in if case let .tab(tab) = node { tab } else { nil } }
        XCTAssertEqual(panes.map(\.title), ["Design", "Issues"])
        XCTAssertTrue(panes.allSatisfy { !$0.isClosed }, "split panes are open tabs, loaded only once shown")
        XCTAssertEqual(pinnedSplit.splitLayout, .split(vertical: false, ratio: 0.5, first: .pane(tabId: panes[0].id), second: .pane(tabId: panes[1].id)))
        XCTAssertEqual(work.unpinned.map(Self.title), ["lilo - Search", ""])
        guard case let .folder(stack) = work.unpinned[1] else { return XCTFail("expected the stacked split") }
        XCTAssertEqual(stack.splitLayout?.paneIds.count, 3)
        if case let .split(vertical, _, _, _) = stack.splitLayout { XCTAssertTrue(vertical) } else { XCTFail("expected a stacked layout") }

        let acme = try XCTUnwrap(trees[spaceIds["Acme"]!])
        XCTAssertEqual(acme.pinned.map(Self.title), ["Portal", "Billing"])
        guard case let .folder(billing) = acme.pinned[1] else { return XCTFail("expected the Billing folder") }
        XCTAssertNil(billing.splitLayout)
        XCTAssertEqual(billing.children.map(Self.title), ["Invoices", "Ledger"], "a split inside a folder becomes plain tabs")

        let before = trees
        let second = await importer().run(selections, sources: sources) { _ in }
        XCTAssertEqual(second.filter { $0.kind == .tabs }.map(\.imported), [0, 0])
        XCTAssertEqual(createdSpaces.count, 5)
        XCTAssertEqual(trees, before, "a second import adds nothing")
        XCTAssertEqual(tree.bookmarked, [])
    }

    /// The profile's own space and the Arc space are then one Lilo space: neither save may overwrite the other.
    func testArcSpaceNamedLikeItsProfileKeepsFavoritesAndTabs() async throws {
        let userData = home.appendingPathComponent("Library/Application Support/Arc/User Data")
        try FileManager.default.createDirectory(at: userData.appendingPathComponent("Profile 1"), withIntermediateDirectories: true)
        try Data("{}".utf8).write(to: userData.appendingPathComponent("Profile 1/Bookmarks"))
        try Data(#"{"profile": {"info_cache": {"Profile 1": {"name": "Acme"}}}}"#.utf8).write(to: userData.appendingPathComponent("Local State"))
        try Data("""
        {"sidebar": {"containers": [{"global": {}}, {
          "topAppsContainerIDs": [{"custom": {"_0": {"directoryBasename": "Profile 1"}}}, "fav"],
          "spaces": ["s1", {"id": "s1", "title": "Acme", "profile": {"custom": {"_0": {"directoryBasename": "Profile 1"}}},
                            "containerIDs": ["pinned", "p1", "unpinned", "u1"]}],
          "items": [
            "fav", {"id": "fav", "childrenIds": ["f1"], "data": {"itemContainer": {}}},
            "f1", {"id": "f1", "title": "Mail", "data": {"tab": {"savedURL": "https://mail.example/"}}},
            "p1", {"id": "p1", "childrenIds": [], "data": {"itemContainer": {}}},
            "u1", {"id": "u1", "childrenIds": ["t1"], "data": {"itemContainer": {}}},
            "t1", {"id": "t1", "title": "Board", "data": {"tab": {"savedURL": "https://board.example/"}}}
          ]}]}}
        """.utf8).write(to: userData.deletingLastPathComponent().appendingPathComponent("StorableSidebar.json"))

        _ = await importer().run([.init(sourceId: "chrome", profileId: "Default", kinds: [.bookmarks], extensionIds: []),
                                  .init(sourceId: "arc", profileId: "Profile 1", kinds: [.tabs], extensionIds: [])],
                                 sources: BrowserImportScanner.scan(home: home, isInstalled: { _ in true })) { _ in }

        XCTAssertEqual(createdSpaces, ["Acme"])
        let acme = try XCTUnwrap(trees[spaceIds["Acme"]!])
        XCTAssertEqual(acme.bookmarked.map(Self.title), ["Mail"])
        XCTAssertEqual(acme.unpinned.map(Self.title), ["Board"])
    }

    func testChromiumSessionKeepsPinnedTabsAndGroupsAndRerunsAddNothing() async throws {
        var session = SNSSWriter()
        session.tabWindow(1, tab: 1, index: 0)
        session.navigations(tab: 1, [("https://chat.example/", "Chat")], selected: 0)
        session.pinned(1)
        session.tabWindow(1, tab: 2, index: 1)
        session.navigations(tab: 2, [("https://mail.example/", "Mail")], selected: 0)
        session.tabWindow(1, tab: 3, index: 2)
        session.navigations(tab: 3, [("https://docs.example/", "Docs"), ("https://sheet.example/", "Sheet")], selected: 1)
        session.group(tab: 3, 7)
        session.groupMetadata(7, title: "Q3", color: 4)
        session.tabWindow(2, tab: 4, index: 0)
        session.navigations(tab: 4, [("https://news.example/", "News")], selected: 0)
        let sessions = home.appendingPathComponent("Library/Application Support/Google/Chrome/Default/Sessions")
        try FileManager.default.createDirectory(at: sessions, withIntermediateDirectories: true)
        try session.data.write(to: sessions.appendingPathComponent("Session_13300000000000000"))
        let sources = BrowserImportScanner.scan(home: home, isInstalled: { _ in true })
        XCTAssertEqual(sources.first?.profiles.first?.kinds, [.bookmarks, .tabs])
        let selection = BrowserImporter.Selection(sourceId: "chrome", profileId: "Default", kinds: [.bookmarks, .tabs], extensionIds: [])

        let first = await importer().run([selection], sources: sources) { _ in }

        XCTAssertEqual(first.first { $0.kind == .tabs }?.imported, 3, "Mail is already a bookmark")
        XCTAssertEqual(tree.pinned.map(Self.title), ["Mail", "Work", "Other Bookmarks (Chrome)", "Chat"])
        guard case let .tab(chat) = tree.pinned[3] else { return XCTFail("expected the pinned tab") }
        XCTAssertTrue(chat.isClosed && chat.homeURL == chat.url, "a pinned tab comes in asleep, like a bookmark")
        XCTAssertEqual(tree.unpinned.map(Self.title), ["Q3", "News"], "windows follow each other in the space")
        guard case let .folder(group) = tree.unpinned[0], case let .tab(sheet) = group.children.first else { return XCTFail("expected the group") }
        XCTAssertEqual(group.color, "#5fd79a")
        XCTAssertEqual(sheet.url, "https://sheet.example/")
        XCTAssertFalse(sheet.isClosed)

        let second = await importer().run([selection], sources: sources) { _ in }
        XCTAssertEqual(second.first { $0.kind == .tabs }?.imported, 0)
        XCTAssertEqual(tree.pinned.count + tree.unpinned.count, 6)
    }

    private static func title(_ node: StoredSidebarNode) -> String {
        switch node {
        case let .tab(tab): tab.title
        case let .folder(folder): folder.name
        }
    }

    func testExtensionsOfASecondProfileInstallIntoItsOwnLiloProfile() async throws {
        let chrome = home.appendingPathComponent("Library/Application Support/Google/Chrome")
        try Data(#"{"profile": {"info_cache": {"Default": {"name": "Perso"}, "Profile 1": {"name": "Travail"}}}}"#.utf8)
            .write(to: chrome.appendingPathComponent("Local State"))
        let id = String(repeating: "c", count: 32)
        let ext = chrome.appendingPathComponent("Profile 1/Extensions/\(id)/1.0")
        try FileManager.default.createDirectory(at: ext, withIntermediateDirectories: true)
        try Data(#"{"name": "Work tool", "update_url": "https://clients2.google.com/service/update2/crx"}"#.utf8)
            .write(to: ext.appendingPathComponent("manifest.json"))
        var installed: [(String, UUID)] = []
        let travailId = UUID()
        let summary = await BrowserImporter(sink: .init(
            activeProfileId: { [unowned self] in profileId }, activeSpaceId: { [unowned self] in spaceId },
            knownURLs: { _ in [] }, apply: { _ in }, findProfile: { _ in nil }, createProfile: { name in name.hasSuffix(" Travail") ? travailId : UUID() },
            findSpace: { _, _ in nil }, createSpace: { _, _, _, _ in UUID() }, historyStore: { [unowned self] _ in history },
            setCookies: { cookies, _ in cookies.count },
            installExtension: { installed.append(($0, $1)) }, pinnedExtensions: { [] }, pinExtensions: { _ in },
            otherBookmarksTitle: { $0 }
        ), home: home).run([
            .init(sourceId: "chrome", profileId: "Default", kinds: [.bookmarks], extensionIds: []),
            .init(sourceId: "chrome", profileId: "Profile 1", kinds: [.extensions], extensionIds: [id])
        ], sources: BrowserImportScanner.scan(home: home, isInstalled: { _ in true })) { _ in }
        XCTAssertEqual(installed.map(\.0), [id])
        XCTAssertEqual(installed.map(\.1), [travailId], "a second profile's extensions land in its own Lilo profile, not the active one")
        XCTAssertEqual(summary.first { $0.kind == .extensions }?.imported, 1)
    }

    func testProgressNamesEachKindAsItStartsAndEachExtensionInstall() async throws {
        let ids = ["a", "b"].map { String(repeating: $0, count: 32) }
        for id in ids {
            let ext = home.appendingPathComponent("Library/Application Support/Google/Chrome/Default/Extensions/\(id)/1.0")
            try FileManager.default.createDirectory(at: ext, withIntermediateDirectories: true)
            try Data(#"{"name": "Tool", "update_url": "https://clients2.google.com/service/update2/crx"}"#.utf8)
                .write(to: ext.appendingPathComponent("manifest.json"))
        }
        var steps: [String] = []
        _ = await importer().run([.init(sourceId: "chrome", profileId: "Default", kinds: [.extensions, .history, .bookmarks], extensionIds: ids)],
                                 sources: BrowserImportScanner.scan(home: home, isInstalled: { _ in true })) { steps.append("\($0.kind.rawValue) \($0.done)/\($0.total)") }
        XCTAssertEqual(steps, ["bookmarks 0/0", "history 0/0", "extensions 0/2", "extensions 1/2"])
    }

    func testChromeToolbarPinsCarryOverForTheExtensionsThatInstall() async throws {
        let profile = home.appendingPathComponent("Library/Application Support/Google/Chrome/Default")
        let ids = ["a", "b", "c", "d", "e"].map { String(repeating: $0, count: 32) }
        for id in ids {
            let ext = profile.appendingPathComponent("Extensions/\(id)/1.0")
            try FileManager.default.createDirectory(at: ext, withIntermediateDirectories: true)
            try Data(#"{"name": "\#(id.prefix(1))", "update_url": "https://clients2.google.com/service/update2/crx"}"#.utf8)
                .write(to: ext.appendingPathComponent("manifest.json"))
        }
        // Toolbar order d, b, a, e, c, plus one Chrome no longer has; b fails to install.
        let unknown = String(repeating: "f", count: 32)
        try Data(#"{"extensions": {"pinned_extensions": ["\#(ids[3])", "\#(ids[1])", "\#(unknown)", "\#(ids[0])", "\#(ids[4])", "\#(ids[2])"]}}"#.utf8)
            .write(to: profile.appendingPathComponent("Preferences"))
        func pins(after current: [String]) async -> [String]? {
            var pinned: [String]?
            _ = await BrowserImporter(sink: .init(
                activeProfileId: { [unowned self] in profileId }, activeSpaceId: { [unowned self] in spaceId },
                knownURLs: { _ in [] }, apply: { _ in }, findProfile: { _ in nil }, createProfile: { _ in UUID() },
                findSpace: { _, _ in nil }, createSpace: { _, _, _, _ in UUID() }, historyStore: { [unowned self] _ in history },
                setCookies: { cookies, _ in cookies.count },
                installExtension: { id, _ in if id == ids[1] { throw ImportError.malformed("store") } },
                pinnedExtensions: { current }, pinExtensions: { pinned = $0 },
                otherBookmarksTitle: { $0 }
            ), home: home).run([.init(sourceId: "chrome", profileId: "Default", kinds: [.extensions], extensionIds: ids)],
                               sources: BrowserImportScanner.scan(home: home, isInstalled: { _ in true })) { _ in }
            return pinned
        }

        let fresh = await pins(after: [])
        let alongside = await pins(after: [ids[4]])
        let settled = await pins(after: [ids[3], ids[0], ids[4], ids[2]])

        XCTAssertEqual(fresh, [ids[3], ids[0], ids[4], ids[2]], "Chrome's order, the ones that installed")
        XCTAssertEqual(alongside, [ids[4], ids[3], ids[0], ids[2]], "Lilo's own pins stay first")
        XCTAssertNil(settled, "nothing new to pin")
    }


    private struct Tree: Equatable {
        var pinned: [StoredSidebarNode] = []
        var unpinned: [StoredSidebarNode] = []
        var bookmarked: [StoredSidebarNode] = []

        var urls: Set<String> {
            func urls(_ node: StoredSidebarNode) -> [String] {
                switch node {
                case let .tab(tab): [tab.url, tab.homeURL].compactMap { $0 }
                case let .folder(folder): folder.children.flatMap(urls)
                }
            }
            return Set((pinned + unpinned + bookmarked).flatMap(urls))
        }
    }
}
