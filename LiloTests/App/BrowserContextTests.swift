import WebKit
import XCTest
@testable import Lilo

@MainActor
final class BrowserContextTests: XCTestCase {
    private var tempDir: URL!

    override func setUp() async throws {
        try await super.setUp()
        tempDir = FileManager.default.temporaryDirectory.appendingPathComponent("browser-context-\(UUID().uuidString)")
    }

    override func tearDown() {
        if let tempDir { try? FileManager.default.removeItem(at: tempDir) }
        super.tearDown()
    }

    func testBootstrapOpensTheDatabaseUnderItsDirectoryAndLoadsStores() async throws {
        weak var closed: BrowserContext?
        do {
            let context = BrowserContext(appSupportDirectory: tempDir.path, makeProfileId: { TestProfileIds.next() })
            try await context.bootstrap()
            XCTAssertNotNil(context.settingsStore)
            XCTAssertNotNil(context.profileManager)
            XCTAssertNotNil(context.spaceManager)
            XCTAssertNotNil(context.startupSnapshot)
            closed = context
        }
        // The stores write on lilo-core's writer thread; closing them waits for what they handed over.
        for _ in 0..<20 where closed != nil { await Task.yield() }
        XCTAssertNil(closed)
        XCTAssertTrue(FileManager.default.fileExists(atPath: tempDir.appendingPathComponent("state.log").path))
    }

    /// Several windows await the same bootstrap: the database opens once.
    func testConcurrentBootstrapsShareOneDatabaseManager() async throws {
        let context = BrowserContext(appSupportDirectory: tempDir.path, makeProfileId: { TestProfileIds.next() })
        async let first: Void = context.bootstrap()
        async let second: Void = context.bootstrap()
        _ = try await (first, second)
        let manager = context.dbManager
        try await context.bootstrap()
        XCTAssertTrue(context.dbManager === manager)
    }

    /// Closures the context's own objects keep must not keep the context, or it and its pools never go.
    func testContextIsReleasedWithItsWindow() async throws {
        weak var released: BrowserContext?
        do {
            let context = BrowserContext(appSupportDirectory: tempDir.path, makeProfileId: { TestProfileIds.next() })
            try await context.bootstrap()
            let window = MainWindowController(context: context)
            context.windows.add(window)
            context.windows.remove(window)
            released = context
        }
        for _ in 0..<20 where released != nil { await Task.yield() }
        XCTAssertNil(released)
    }

    /// The windows to reopen are read at bootstrap by number, the slot each reopens in.
    func testWindowsToReopenAreReadByNumber() async throws {
        let stored = [
            StoredWindow(number: 1, frame: NSRect(x: 0, y: 0, width: 900, height: 700), spaceId: UUID()),
            StoredWindow(number: 3, frame: NSRect(x: 30, y: 30, width: 900, height: 700), spaceId: UUID())
        ]
        do {
            try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
            let seed = try AppStore(directory: tempDir)
            stored.reversed().forEach(seed.put)
        }

        let context = BrowserContext(appSupportDirectory: tempDir.path, makeProfileId: { TestProfileIds.next() })
        try await context.bootstrap()

        XCTAssertEqual(context.startupSnapshot!.windows, stored)
    }

    /// Spaces the global database held before the app store are in the space list at the first bootstrap.
    func testMigratedSpacesAreInTheSpaceList() async throws {
        let profileId = UUID(), spaceId = UUID()
        do {
            try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
            let seed = try SQLiteFixture(tempDir.appending(path: "global.db"))
            let now = SQLiteFixture.date(Date())
            try seed.execute("""
                CREATE TABLE profiles (id TEXT PRIMARY KEY NOT NULL, name TEXT NOT NULL, isDefault BOOLEAN NOT NULL,
                    createdAt DATETIME NOT NULL, modifiedAt DATETIME NOT NULL, color TEXT NOT NULL);
                CREATE TABLE spaces (id TEXT PRIMARY KEY NOT NULL, name TEXT NOT NULL, icon TEXT NOT NULL, color TEXT NOT NULL,
                    profileId TEXT NOT NULL, isPrivate BOOLEAN NOT NULL DEFAULT 0, activeTabId TEXT, sortOrder INTEGER NOT NULL,
                    createdAt DATETIME NOT NULL, modifiedAt DATETIME NOT NULL, archiveAfterHours INTEGER NOT NULL DEFAULT 12);
                CREATE TABLE windows (sortOrder INTEGER PRIMARY KEY, frame TEXT NOT NULL, spaceId TEXT)
                """)
            try seed.insert("INSERT INTO profiles VALUES (?, 'Moved', 1, ?, ?, '#92a8ff')", [[profileId.uuidString, now, now]])
            try seed.insert("""
                INSERT INTO spaces (id, name, icon, color, profileId, sortOrder, createdAt, modifiedAt)
                VALUES (?, 'Old', 'O', '#123456', ?, 0, ?, ?)
                """, [[spaceId.uuidString, profileId.uuidString, now, now]])
        }

        let context = BrowserContext(appSupportDirectory: tempDir.path, makeProfileId: { TestProfileIds.next() })
        try await context.bootstrap()

        XCTAssertEqual(context.spaceManager!.space(with: spaceId)?.name, "Old")
        XCTAssertEqual(context.spaceManager!.space(with: spaceId)?.profileId, profileId)
    }

    /// An unreadable profile database from before lilo-core does not stop the launch, and is set aside once.
    func testBootstrapGoesOnPastAnUnreadableProfileDatabase() async throws {
        weak var closed: BrowserContext?
        let profileId: UUID
        do {
            let first = BrowserContext(appSupportDirectory: tempDir.path, makeProfileId: { TestProfileIds.next() })
            try await first.bootstrap()
            profileId = try XCTUnwrap(first.profileManager?.defaultProfile?.id)
            closed = first
        }
        // Its stores write on lilo-core's writer thread: the next launch reads them once they are closed.
        for _ in 0..<20 where closed != nil { await Task.yield() }
        XCTAssertNil(closed)
        let profileDirectory = tempDir.appendingPathComponent("Profiles/\(profileId.uuidString)")
        try FileManager.default.createDirectory(at: profileDirectory, withIntermediateDirectories: true)
        let garbage = Data((0..<8192).map { _ in UInt8.random(in: .min ... .max) })
        try garbage.write(to: profileDirectory.appendingPathComponent("lilo.db"))

        let context = BrowserContext(appSupportDirectory: tempDir.path, makeProfileId: { TestProfileIds.next() })
        try await context.bootstrap()

        XCTAssertEqual(context.startupSnapshot!.storedSpaceIdsByProfile[profileId], [:])
        _ = try context.profileContexts.context(for: profileId)
        XCTAssertEqual(try Data(contentsOf: profileDirectory.appendingPathComponent("lilo.db.unreadable")), garbage, "kept for recovery")
        XCTAssertFalse(FileManager.default.fileExists(atPath: profileDirectory.appendingPathComponent("lilo.db").path))
    }

    /// Deleting a space by any path, agents included, drops its saved tab tree and interaction states.
    func testDeletingASpaceDropsItsSavedState() async throws {
        let context = BrowserContext(appSupportDirectory: tempDir.path, makeProfileId: { TestProfileIds.next() })
        try await context.bootstrap()
        let profileId = try context.profileManager!.createProfile(name: "P").id
        let kept = try context.spaceManager!.createSpace(name: "Kept", profileId: profileId)
        let gone = try context.spaceManager!.createSpace(name: "Gone", profileId: profileId)
        let core = try context.profileContexts.context(for: profileId).history
        for space in [kept, gone] {
            try context.browserState.mutate(.createTab(spaceId: space.id, tab: Tab(url: URL(string: "https://a.example/"), title: "A"), activate: false))
        }
        core.saveInteractionStates([UUID(): ArchivedInteractionState(data: Data([1]))], space: kept.id, synchronous: true)
        core.saveInteractionStates([UUID(): ArchivedInteractionState(data: Data([2]))], space: gone.id, synchronous: true)

        try context.spaceManager!.deleteSpace(id: gone.id)
        // The write queue is serial: this waits for the delete's sweep.
        core.flushPendingWrites()

        XCTAssertNil(context.browserState.core(gone.id)?.activity(of: gone.id))
        XCTAssertTrue(core.interactionStates(of: gone.id).isEmpty)
        XCTAssertEqual(context.browserState.tabs(inSpace: kept.id).count, 1)
        XCTAssertEqual(core.interactionStates(of: kept.id).count, 1)
    }

    /// `clients.openWindow()` from a service worker: a tab in a Space of the worker's profile, and none for a private store.
    func testAServiceWorkerOpensItsWindowInASpaceOfItsProfile() async throws {
        let browserContext = try await TemporaryBrowserContext()
        defer { browserContext.tearDown() }
        let context = browserContext.context
        let work = try context.profileManager!.createProfile(name: "Work").id
        let home = try context.profileManager!.createProfile(name: "Home").id
        _ = try context.spaceManager!.createSpace(name: "Office", profileId: work)
        let homeSpace = try context.spaceManager!.createSpace(name: "Family", profileId: home)
        let window = MainWindowController(context: context)
        defer { window.window?.close() }
        window.contentContainerView = NSView(frame: NSRect(x: 0, y: 0, width: 800, height: 600))
        context.windows.add(window)
        window.switchToSpace(homeSpace.id)
        let url = try XCTUnwrap(URL(string: "https://example.com/inbox"))
        let open = try XCTUnwrap(context.engineFactory.notificationBridge.openWindowHandler)

        let webView = try XCTUnwrap(open(WKEngineFactory.persistentDataStore(for: work), url))

        let tabId = try XCTUnwrap(window.tabManager.engineTab(forWebView: webView)?.id)
        XCTAssertEqual(window.tabManager.activeTabId, tabId)
        XCTAssertEqual(window.tabManager.tab(for: tabId)?.url, url)
        XCTAssertEqual(context.spaceManager!.space(with: window.tabManager.currentSpaceId)?.profileId, work)

        XCTAssertNil(open(WKWebsiteDataStore.nonPersistent(), url))
        XCTAssertEqual(window.tabManager.activeTabId, tabId)
    }
}
