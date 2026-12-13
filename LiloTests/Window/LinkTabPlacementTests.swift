import Stitch
import XCTest
@testable import Lilo

/// A tab a page opens from a link sits right after that page, in its folder, consecutive ones in the order they opened.
@MainActor
final class LinkTabPlacementTests: XCTestCase {
    private var browserContext: TemporaryBrowserContext!
    private var server: TinyHTTPServer!

    override func setUp() async throws {
        try await super.setUp()
        browserContext = try await TemporaryBrowserContext()
        server = try await TinyHTTPServer { request in
            let path = request.split(separator: " ").dropFirst().first.map(String.init) ?? ""
            let html = path == "/opener"
                ? #"<title>Opener</title><body style="margin:0"><a href="/one" style="display:block;height:50px">1</a><a href="/two" style="display:block;height:50px">2</a>"#
                : "<title>\(path)</title>"
            return ("200 OK", ["Content-Type: text/html"], Data(html.utf8))
        }
    }

    override func tearDown() {
        browserContext.tearDown()
        browserContext = nil
        server = nil
        super.tearDown()
    }

    private func url(_ path: String) -> URL { URL(string: "http://127.0.0.1:\(server.port)\(path)")! }

    /// A middle click on the page at `y`, which opens the link there in a background tab.
    private func middleClick(_ view: StitchTabView, y: Float) throws {
        let page = try XCTUnwrap(view.page)
        for kind in [STITCH_INPUT_KIND_POINTER_DOWN, STITCH_INPUT_KIND_POINTER_UP] {
            var input = unsafe StitchInput()
            unsafe (input.kind, input.time_ns, input.x, input.y) = (kind, StitchPageRef.now, 10, y)
            unsafe (input.click_count, input.button, input.buttons) = (1, 1, kind == STITCH_INPUT_KIND_POINTER_DOWN ? 4 : 0)
            try unsafe page.input(input)
        }
    }

    func testLinksOpenInOrderAfterTheirPageInItsFolder() async throws {
        let context = browserContext.context
        let space = try context.spaceManager!.createSpace(name: "S", profileId: try context.profileManager!.createProfile(name: "P").id)
        let window = makeTestWindow(context, showing: space.id)
        let folder = TabFolder(spaceId: space.id, name: "Work")
        try window.applyBrowserCommand(.createFolder(spaceId: space.id, folder: folder, section: .unpinned))
        let pages = try ["/opener", "/neighbour"].map { try XCTUnwrap(window.createTabStateFirst(url: url($0))) }
        for (index, page) in pages.enumerated() {
            try window.applyBrowserCommand(.moveSidebarItem(
                spaceId: space.id, kind: .tab, itemId: page.id, parentFolderId: folder.id, section: .unpinned, insert: .index(index)
            ))
        }
        window.activateTabStateFirst(id: pages[0].id)
        let opener = try XCTUnwrap(window.tabManager.stitchTabs.view(for: pages[0].id))
        let loaded = await pollUntil { opener.title == "Opener" && !opener.isLoading }
        XCTAssertTrue(loaded, "the opener loads")

        let folderURLs = {
            window.tabManager.sidebarTreeItems(forSpace: space.id)
                .filter { $0.kind == .tab && $0.parentFolderId == folder.id }
                .sorted { $0.sortOrder < $1.sortOrder }
                .map { window.tabManager.tab(for: $0.itemId)?.url?.path() }
        }
        try middleClick(opener, y: 25)
        var opened = await pollUntil { folderURLs().contains("/one") }
        XCTAssertTrue(opened, "the first link opens a tab")
        try middleClick(opener, y: 75)
        opened = await pollUntil { folderURLs().contains("/two") }
        XCTAssertTrue(opened, "the second link opens a tab")

        XCTAssertEqual(folderURLs(), ["/opener", "/one", "/two", "/neighbour"])
    }
}
