import AppKit
import Stitch
import XCTest
@testable import Lilo

/// The windows a page opens: each a tab beside its page, in front or behind as the user's click asks, refused without the
/// user's activation unless the site may open pop-ups.
@MainActor
final class PagePopupTests: XCTestCase {
    private var browserContext: TemporaryBrowserContext!
    private var server: TinyHTTPServer!
    private var controller: MainWindowController!
    private var opener: Tab!
    private var view: StitchTabView!

    override func setUp() async throws {
        try await super.setUp()
        browserContext = try await TemporaryBrowserContext()
        server = try await TinyHTTPServer { request in
            let path = request.split(separator: " ").dropFirst().first.map(String.init) ?? ""
            let html = switch path {
            // Its own click handlers open a tab, as X's trending list does.
            case "/": #"<title>Opener</title><script>onclick = onauxclick = () => open('/next')</script>"#
            // A widget from another site: another host for the same server.
            case "/frame": """
                <title>Opener</title><iframe id="widget"></iframe>
                <script>onmessage = () => document.title = 'Opener ready'; widget.src = `http://localhost:${location.port}/widget`</script>
                """
            case "/widget": "<script>onmessage = () => open('/next'); parent.postMessage('', '*')</script>"
            default: "<title>Other</title>"
            }
            return ("200 OK", ["Content-Type: text/html"], Data(html.utf8))
        }
        let context = browserContext.context
        let profileId = try context.profileManager!.createProfile(name: "P").id
        let space = try context.spaceManager!.createSpace(name: "S", profileId: profileId)
        controller = makeTestWindow(context, showing: space.id, size: NSSize(width: 1000, height: 800))
        try await openOpener("/")
    }

    override func tearDown() {
        browserContext.tearDown()
        browserContext = nil
        server = nil
        super.tearDown()
    }

    private func url(_ path: String, host: String = "127.0.0.1") -> URL { URL(string: "http://\(host):\(server.port)\(path)")! }

    private func openOpener(_ path: String) async throws {
        XCTAssertTrue(StitchSessionRef.isAvailable, "the build ships the hosted library and its helper")
        opener = try XCTUnwrap(controller.createTabStateFirst(url: url(path)))
        view = try XCTUnwrap(controller.tabManager.stitchTabs.view(for: opener.id))
        let loaded = await pollUntil { self.view.title.hasPrefix("Opener") && !self.view.isLoading }
        XCTAssertTrue(loaded, "the opener loads")
    }

    /// Runs `script` in the opener's page, as the page itself would: without the user's activation.
    private func run(_ script: String) async throws {
        let reply = try await AgentStitch.session(view).call("Runtime.evaluate", ["expression": script, "returnByValue": true])
        XCTAssertNil(reply["exceptionDetails"], "\(reply)")
    }

    /// A press and release on the opener's page: the middle button, or the left with `modifiers`.
    private func click(middle: Bool = false, modifiers: UInt32 = 0) throws {
        let page = try XCTUnwrap(view.page)
        for kind in [STITCH_INPUT_KIND_POINTER_DOWN, STITCH_INPUT_KIND_POINTER_UP] {
            var input = unsafe StitchInput()
            unsafe (input.kind, input.time_ns, input.x, input.y, input.modifiers) = (kind, StitchPageRef.now, 100, 100, modifiers)
            let held: UInt32 = kind == STITCH_INPUT_KIND_POINTER_DOWN ? (middle ? 4 : 1) : 0
            unsafe (input.click_count, input.button, input.buttons) = (1, middle ? 1 : 0, held)
            try unsafe page.input(input)
        }
    }

    private var openTabCount: Int { controller.tabManager.openTabs.count }

    /// Clicks the opener's page and waits for the tab its handler opens.
    private func clickOpener(middle: Bool = false, modifiers: UInt32 = 0) async throws {
        controller.activateTabStateFirst(id: opener.id)
        let tabs = openTabCount
        try click(middle: middle, modifiers: modifiers)
        let opened = await pollUntil { self.openTabCount > tabs }
        XCTAssertTrue(opened, "the click opens a tab")
    }

    func testWindowOpenWithoutSizeOpensATab() async throws {
        let tabs = openTabCount
        try await clickOpener()

        XCTAssertEqual(openTabCount, tabs + 1)
        let opened = try XCTUnwrap(controller.tabManager.openTabs.first { $0.id != opener.id })
        XCTAssertNotNil(controller.tabManager.stitchTabs.view(for: opened.id), "the opened page runs on Stitch too")
    }

    func testAWindowOpenWithoutAUserActivationIsBlocked() async throws {
        let tabs = openTabCount

        try await run("open('/next'); true")
        try await Task.sleep(nanoseconds: 300_000_000)

        XCTAssertEqual(openTabCount, tabs)
    }

    func testABlockedWindowOpenShowsUntilThePageLeaves() async throws {
        try await run("open('/next'); true")
        let shown = await pollUntil(timeout: 5) { self.controller.tabManager.tab(for: self.opener.id)?.hasBlockedPopup == true }
        XCTAssertTrue(shown, "the address bar shows the refused window")

        view.load(url("/other", host: "localhost"))
        let cleared = await pollUntil(timeout: 5) { self.controller.tabManager.tab(for: self.opener.id)?.hasBlockedPopup == false }
        XCTAssertTrue(cleared, "a new page starts with nothing refused")
    }

    func testASiteAllowedPopupsOpensWindowsWithoutAUserActivation() async throws {
        let tabs = openTabCount
        try await run("open('/next'); true")
        await pollUntil(timeout: 5) { self.controller.tabManager.tab(for: self.opener.id)?.hasBlockedPopup == true }

        controller.allowPopupsForActiveTab()
        XCTAssertEqual(controller.tabManager.tab(for: opener.id)?.hasBlockedPopup, false)
        let origin = try XCTUnwrap(PermissionOriginKey.of(url("/")))
        XCTAssertEqual(controller.storedPermissionDecision(type: "popups", origin: origin, tabId: opener.id), true)

        try await run("open('/next'); true")
        let opened = await pollUntil(timeout: 5) { self.openTabCount == tabs + 1 }
        XCTAssertTrue(opened, "the page's next try goes through")
    }

    func testATabAPageOpensFromAMiddleOrCommandClickOpensBehind() async throws {
        try await clickOpener(middle: true)
        XCTAssertEqual(controller.tabManager.activeTabId, opener.id)

        try await clickOpener(modifiers: StitchModifiers.meta.rawValue)
        XCTAssertEqual(controller.tabManager.activeTabId, opener.id)
    }

    func testATabAPageOpensFromAPlainClickComesForward() async throws {
        try await clickOpener()
        let forward = await pollUntil { self.controller.tabManager.activeTabId != self.opener.id }
        XCTAssertTrue(forward)
    }

    func testCloseTabWithAPageShellClosesTheShellNotTheTab() throws {
        let tabs = openTabCount
        controller.pageShellOpen = true
        let events = BridgeEventRecorder(controller.bridgeRouter)

        controller.closeCurrentTab(nil)

        XCTAssertEqual(openTabCount, tabs, "the tab under the system screen stays")
        XCTAssertEqual(controller.tabManager.activeOpenTabId, opener.id)
        XCTAssertEqual(events.data("closePageShell").count, 1, "the chrome is asked to close the screen")
    }

    func testReloadedChromeForgetsTheOpenPageShell() {
        controller.pageShellOpen = true

        controller.sendInitialState()

        XCTAssertFalse(controller.pageShellOpen, "a reloaded chrome has no system screen open, so ⌘W closes the tab again")
    }
}

@MainActor
final class PopupHeaderViewTests: XCTestCase {
    func testThePopupHeaderNamesASecureLockAndLeavesNotSecureToTheHost() throws {
        let header = PopupHeaderView(inWindow: true)
        let icon = { () throws -> NSImageView in
            try XCTUnwrap(header.subviews.flatMap(\.subviews).compactMap { $0 as? NSImageView }.first)
        }

        header.setHost("example.com", insecure: false)
        XCTAssertTrue(try icon().isAccessibilityElement())
        XCTAssertEqual(try icon().image?.accessibilityDescription, "Secure Connection".localized)

        header.setHost("example.com", insecure: true)
        XCTAssertFalse(try icon().isAccessibilityElement(), "the host label says it already")
    }

    func testThePeekHostPillFitsTheWholeHostWhenThereIsRoom() throws {
        let header = PopupHeaderView(inWindow: false)
        header.frame = NSRect(x: 0, y: 0, width: 600, height: 44)
        header.setHost("github.com", insecure: false)
        header.layoutSubtreeIfNeeded()

        let label = try XCTUnwrap(header.subviews.flatMap(\.subviews).compactMap { $0 as? NSTextField }.first)
        XCTAssertGreaterThanOrEqual(label.frame.width, try XCTUnwrap(label.cell).cellSize.width, "the host is drawn without truncation")
    }

    func testANarrowPeekKeepsTheRegistrableDomainAndButtonsAtTheirSize() throws {
        let header = PopupHeaderView(inWindow: false)
        header.frame = NSRect(x: 0, y: 0, width: 320, height: 44)
        header.showsSplitButton = true
        header.setHost("accounts.some-very-long-domain-name.example.co.uk", insecure: false)
        header.layoutSubtreeIfNeeded()

        let pill = try XCTUnwrap(header.subviews.first { $0 is PillView })
        let label = try XCTUnwrap(pill.subviews.compactMap { $0 as? NSTextField }.first)
        XCTAssertTrue(label.stringValue.hasPrefix("acc"), label.stringValue)
        XCTAssertTrue(label.stringValue.hasSuffix("\u{2026}example.co.uk"), label.stringValue)
        XCTAssertGreaterThanOrEqual(label.frame.width, try XCTUnwrap(label.cell).cellSize.width.rounded(.up), "shown whole")
        for case let button as NSButton in header.subviews where !button.isHidden {
            XCTAssertGreaterThanOrEqual(button.frame.width, button.intrinsicContentSize.width, "\(button.toolTip ?? "") at its size")
        }
    }

    /// The narrowest peek, 240 points: the host keeps its room and nothing overlaps.
    func testANarrowPeekKeepsTheHostInItsPill() throws {
        let header = PopupHeaderView(inWindow: false)
        header.frame = NSRect(x: 0, y: 0, width: 240, height: 44)
        header.showsSplitButton = true
        header.setHost("accounts.example.com", insecure: false)
        header.layoutSubtreeIfNeeded()

        let pill = try XCTUnwrap(header.subviews.first { $0 is PillView })
        XCTAssertGreaterThanOrEqual(pill.frame.width, 80, "room for the lock and part of the host")
        let label = try XCTUnwrap(pill.subviews.compactMap { $0 as? NSTextField }.first)
        XCTAssertTrue(label.stringValue.hasSuffix("example.com"), label.stringValue)
        XCTAssertFalse(label.stringValue.hasPrefix("\u{2026}"), "the label's own truncation adds the one ellipsis")
        for view in pill.subviews { XCTAssertTrue(pill.bounds.contains(view.frame), "\(view) inside the pill") }
        let shown = header.subviews.filter { !$0.isHidden && !($0 is PopupProgressBar) }
        for (index, view) in shown.enumerated() {
            XCTAssertTrue(header.bounds.contains(view.frame), "\(view) inside the bar")
            for other in shown[(index + 1)...] { XCTAssertFalse(view.frame.intersects(other.frame), "\(view) overlaps \(other)") }
        }
    }
}
