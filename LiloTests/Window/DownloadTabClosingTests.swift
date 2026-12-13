import AppKit
import Stitch
import XCTest
@testable import Lilo

/// A tab whose only navigation becomes a download closes when a page opened it, never when the user typed the URL.
@MainActor
final class DownloadTabClosingTests: XCTestCase {
    private var browserContext: TemporaryBrowserContext!
    private var controller: MainWindowController!
    private var server: TinyHTTPServer!
    private var folder: URL!

    override func setUp() async throws {
        try await super.setUp()
        browserContext = try await TemporaryBrowserContext()
        let context = browserContext.context
        let profileId = try context.profileManager!.createProfile(name: "P").id
        let space = try context.spaceManager!.createSpace(name: "S", profileId: profileId)
        controller = makeTestWindow(context, showing: space.id)
        folder = FileManager.default.temporaryDirectory.appendingPathComponent("lilo-downloads-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        context.downloadManager.downloadsFolderProvider = { [folder] in folder }
        server = try await TinyHTTPServer { request in
            let path = request.split(separator: " ").dropFirst().first.map(String.init) ?? ""
            return switch path {
            case "/link": ("200 OK", ["Content-Type: text/html"], Data(#"<title>Opener</title><a href="/file.zip" target="_blank" style="display:block;height:50px">file</a>"#.utf8))
            case "/script": ("200 OK", ["Content-Type: text/html"], Data(#"<title>Opener</title><script>onclick = () => open('/file.zip')</script>"#.utf8))
            default: ("200 OK", ["Content-Type: application/zip", #"Content-Disposition: attachment; filename="file.zip""#], Data("zip".utf8))
            }
        }
    }

    override func tearDown() {
        browserContext.tearDown()
        browserContext = nil
        try? FileManager.default.removeItem(at: folder)
        super.tearDown()
    }

    private var fileURL: URL { URL(string: "http://127.0.0.1:\(server.port)/file.zip")! }

    /// A tab showing the server's page at `path`, once loaded.
    private func opener(_ path: String) async throws -> StitchTabView {
        let tab = try XCTUnwrap(controller.createTabStateFirst(url: URL(string: "http://127.0.0.1:\(server.port)\(path)")))
        let view = try XCTUnwrap(controller.tabManager.stitchTabs.view(for: tab.id))
        let loaded = await pollUntil { view.title == "Opener" && !view.isLoading }
        XCTAssertTrue(loaded, "the opener loads")
        return view
    }

    private func click(_ view: StitchTabView) throws {
        let page = try XCTUnwrap(view.page)
        for kind in [STITCH_INPUT_KIND_POINTER_DOWN, STITCH_INPUT_KIND_POINTER_UP] {
            var input = unsafe StitchInput()
            unsafe (input.kind, input.time_ns, input.x, input.y) = (kind, StitchPageRef.now, 10, 10)
            unsafe (input.click_count, input.buttons) = (1, kind == STITCH_INPUT_KIND_POINTER_DOWN ? 1 : 0)
            try unsafe page.input(input)
        }
    }

    /// Waits for the download's row, then for the main queue turn the tab closing is deferred to.
    private func awaitDownloadStart() async {
        var started = false
        let token = browserContext.context.downloadManager.addObserver { _ in started = true }
        defer { browserContext.context.downloadManager.removeObserver(token) }
        _ = await pollUntil(timeout: 60) { started }
        await Task.yield()
        _ = await pollUntil(timeout: 1) { false }
    }

    func testABlankTabTheUserTypedADownloadURLIntoStaysOpen() async throws {
        let tab = try XCTUnwrap(controller.createTabStateFirst(url: nil))
        controller.tabManager.load(fileURL, inTab: tab.id)

        await awaitDownloadStart()

        XCTAssertTrue(controller.tabManager.openTabs.contains { $0.id == tab.id })
    }

    func testATabAPageOpenedForADownloadCloses() async throws {
        let view = try await opener("/script")
        let tabs = controller.tabManager.openTabs.count

        try click(view)
        await awaitDownloadStart()

        XCTAssertEqual(controller.tabManager.openTabs.count, tabs)
    }

    func testATargetBlankTabForADownloadCloses() async throws {
        let view = try await opener("/link")
        let tabs = controller.tabManager.openTabs.count

        try click(view)
        await awaitDownloadStart()

        XCTAssertEqual(controller.tabManager.openTabs.count, tabs)
    }
}
