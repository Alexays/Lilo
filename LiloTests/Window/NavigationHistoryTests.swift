import os
import XCTest
@testable import Lilo

/// What a tab's navigations leave in the history and in the tab's title.
@MainActor
final class NavigationHistoryTests: XCTestCase {
    private var browserContext: TemporaryBrowserContext!
    private var server: TinyHTTPServer!

    override func setUp() async throws {
        browserContext = try await TemporaryBrowserContext()
        let loads = OSAllocatedUnfairLock(initialState: 0)
        server = try await TinyHTTPServer { request in
            let path = request.split(separator: " ").dropFirst().first.map(String.init) ?? ""
            return switch path {
            case "/a": ("200 OK", ["Content-Type: text/html"], Data("<title>A</title><p>a</p>".utf8))
            case "/counter": ("200 OK", ["Content-Type: text/html"], Data("<title>T\(loads.withLock { $0 += 1; return $0 })</title>".utf8))
            default: ("200 OK", ["Content-Type: text/plain"], Data("plain text".utf8))
            }
        }
    }

    override func tearDown() {
        browserContext.tearDown()
        browserContext = nil
        server = nil
        super.tearDown()
    }

    private func url(_ path: String) -> String { "http://127.0.0.1:\(server.port)\(path)" }

    /// A window's active tab and its page, in a public space.
    private func makeTab() throws -> (MainWindowController, StitchTabView) {
        let context = browserContext.context
        let space = try context.spaceManager!.createSpace(name: "S", profileId: context.profileManager!.createProfile(name: "P").id)
        let window = makeTestWindow(context, showing: space.id)
        let tab = try XCTUnwrap(window.createTabStateFirst(url: nil))
        return (window, try XCTUnwrap(window.tabManager.ensureStitchView(forTabId: tab.id)))
    }

    private func load(_ path: String, in view: StitchTabView) async throws {
        view.load(try XCTUnwrap(URL(string: url(path))))
        let loaded = await pollUntil(timeout: 10) { view.url?.absoluteString == self.url(path) && !view.isLoading }
        XCTAssertTrue(loaded, "\(path) never loaded")
    }

    /// Runs `script` in the page, as the page itself would.
    private func run(_ script: String, in view: StitchTabView) async throws {
        let reply = try await AgentStitch.session(view).call("Runtime.evaluate", ["expression": script, "returnByValue": true])
        XCTAssertNil(reply["exceptionDetails"], "\(reply)")
    }

    private func entry(_ path: String, in window: MainWindowController) throws -> HistoryEntry? {
        try XCTUnwrap(window.profileContext?.history).entry(forURL: url(path))
    }

    func testATitleAfterTheTabWentIntoALockedFolderRenamesNoVisit() async throws {
        let (window, view) = try makeTab()
        try await load("/counter", in: view)
        let spaceId = try XCTUnwrap(window.tabManager.currentSpaceId)
        let folder = TabFolder(spaceId: spaceId, name: "Finances")
        window.applyContextMenuStateCommands([
            .createFolder(spaceId: spaceId, folder: folder, section: .unpinned),
            .moveSidebarItem(spaceId: spaceId, kind: .tab, itemId: view.id, parentFolderId: folder.id, section: .unpinned, insert: .index(0)),
            .setFolderLock(spaceId: spaceId, folderId: folder.id, lock: FolderLock(allowsBiometrics: false))
        ])

        view.reload()
        let renamed = await pollUntil(timeout: 5) { view.title == "T2" && !view.isLoading }
        XCTAssertTrue(renamed)
        try XCTUnwrap(window.profileContext?.history).flushPendingWrites()

        XCTAssertEqual(try entry("/counter", in: window)?.title, "T1")
    }

    func testATabMovedToAPrivateSpaceLeavesItsPageInTheProfilesSession() async throws {
        let (window, view) = try makeTab()
        try await load("/a", in: view)
        let context = browserContext.context
        let profileId = try XCTUnwrap(window.tabManager.tab(for: view.id)?.spaceId.flatMap { context.spaceManager?.space(with: $0) }?.profileId)
        let privateSpace = try context.spaceManager!.createSpace(name: "Private", profileId: profileId, isPrivate: true)

        try window.moveToSpace(.tab, id: view.id, targetSpaceId: privateSpace.id)

        XCTAssertNil(context.stitchTabs.view(for: view.id), "the private space makes its own page")
    }

    func testBackInANewTabOpensOnlyAWebAddress() async throws {
        let (window, view) = try makeTab()
        let file = FileManager.default.temporaryDirectory.appending(path: "lilo-\(UUID().uuidString).html")
        try Data("<title>File</title>".utf8).write(to: file)
        defer { try? FileManager.default.removeItem(at: file) }
        view.load(file)
        let loadedFile = await pollUntil(timeout: 10) { view.url?.lastPathComponent == file.lastPathComponent && !view.isLoading }
        XCTAssertTrue(loadedFile)
        try await load("/a", in: view)
        let tabs = window.tabManager.openTabs.count

        window.openHistoryInNewTab(forward: false, inBackground: true)

        XCTAssertEqual(window.tabManager.openTabs.count, tabs, "a file of the history opens no tab")
    }

    func testEveryCommittedPageAndEveryAddressWithinItIsOneVisit() async throws {
        let (window, view) = try makeTab()
        try await load("/a", in: view)
        let page = try entry("/a", in: window)
        XCTAssertEqual(page?.visitCount, 1, "commit and load are one visit")

        try await run("location.hash = 'c'; 0", in: view)
        let fragment = await pollUntil(timeout: 5) { (try? self.entry("/a#c", in: window)) != nil }
        XCTAssertTrue(fragment, "a fragment is a visit")

        try await run("history.replaceState({}, '', location.href); location.hash = 'c'; 0", in: view)
        try await Task.sleep(nanoseconds: 300_000_000)
        XCTAssertEqual(try entry("/a#c", in: window)?.visitCount, 1, "staying at the same address is no visit")
        XCTAssertEqual(try entry("/a#c", in: window)?.title, "A")
    }

    func testAPageWithoutTitleShowsItsAddressRatherThanThePreviousPagesTitle() async throws {
        let home = try XCTUnwrap(URL(string: url("/raw.txt")))
        let (window, view) = try makeTab()
        window.updateRuntimeTab(id: view.id) { $0.homeURL = home }
        try await load("/a", in: view)
        let titled = await pollUntil(timeout: 10) { window.tabManager.tab(for: view.id)?.title == "A" }
        XCTAssertTrue(titled)

        try await load("/raw.txt", in: view)
        let tab = try XCTUnwrap(window.tabManager.tab(for: view.id))
        XCTAssertEqual(tab.title, Tab.fallbackTitle(for: home))
        XCTAssertEqual(tab.homeTitle, Tab.fallbackTitle(for: home), "the home page's title is not the previous page's")
    }
}
