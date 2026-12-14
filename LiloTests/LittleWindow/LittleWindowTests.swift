import AppKit
import Stitch
import XCTest
@testable import Lilo

/// A Little window holds one page outside the tab list until it moves into a Space or closes.
@MainActor
final class LittleWindowTests: XCTestCase {
    private var browserContext: TemporaryBrowserContext!
    private var server: TinyHTTPServer!
    private var controller: MainWindowController!
    private var home: Space!
    private var work: Space!
    private var otherProfileSpace: Space!

    override func setUp() async throws {
        try await super.setUp()
        UserDefaults.standard.removeObject(forKey: "NSWindow Frame \(LittleWindowController.frameName)")
        browserContext = try await TemporaryBrowserContext()
        server = try await TinyHTTPServer { request in
            // A click anywhere opens a new window.
            let html = request.hasPrefix("GET /opens ") ? "<title>Opens</title><script>onclick = () => open('/next')</script>" : "<title>Page</title>"
            return ("200 OK", ["Content-Type: text/html"], Data(html.utf8))
        }
        let context = browserContext.context
        let profileId = try context.profileManager!.createProfile(name: "P").id
        home = try context.spaceManager!.createSpace(name: "Home", profileId: profileId)
        work = try context.spaceManager!.createSpace(name: "Work", profileId: profileId)
        let otherProfileId = try context.profileManager!.createProfile(name: "Q").id
        otherProfileSpace = try context.spaceManager!.createSpace(name: "Other", profileId: otherProfileId)
        controller = makeTestWindow(context, showing: home.id, size: NSSize(width: 1000, height: 800))
        controller.didCompleteSessionRestore = true
    }

    override func tearDown() {
        controller.littleWindows.values.forEach { $0.window.close() }
        browserContext.tearDown()
        browserContext = nil
        server = nil
        super.tearDown()
    }

    private func url(_ path: String) -> URL { URL(string: "http://127.0.0.1:\(server.port)\(path)")! }

    private func load(_ little: LittleWindowController, _ url: URL) async throws {
        little.page.load(url)
        let loaded = await pollUntil { !little.page.isLoading && little.page.url == url }
        XCTAssertTrue(loaded)
    }

    private func openPage(_ address: String = "https://example.com/page") throws -> LittleWindowController {
        try XCTUnwrap(controller.openLittleWindow(url: try XCTUnwrap(URL(string: address))))
    }

    private func escape(in window: NSWindow) throws -> NSEvent {
        try XCTUnwrap(NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber,
            context: nil, characters: "\u{1b}", charactersIgnoringModifiers: "\u{1b}", isARepeat: false, keyCode: 53
        ))
    }

    private func command(_ key: String, _ flags: NSEvent.ModifierFlags = [], keyCode: UInt16, in window: NSWindow) throws -> NSEvent {
        try XCTUnwrap(NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: flags.union(.command), timestamp: 0, windowNumber: window.windowNumber,
            context: nil, characters: key, charactersIgnoringModifiers: key, isARepeat: false, keyCode: keyCode
        ))
    }

    func testNewLittleWindowOpensTheStartCardOutsideTheTabList() throws {
        XCTAssertTrue(StitchSessionRef.isAvailable, "the build ships the hosted library and its helper")
        let tabs = controller.tabManager.openTabs.count

        let little = try XCTUnwrap(controller.openLittleWindow(url: nil))

        XCTAssertTrue(controller.littleWindows[little.page.id] === little)
        XCTAssertNil(controller.tabManager.stitchTabs.view(for: little.page.id), "the page is no tab's")
        XCTAssertEqual(controller.tabManager.openTabs.count, tabs)
        XCTAssertEqual(little.spaceId, home.id)
        XCTAssertNil(little.page.url)
        XCTAssertEqual(little.mode, .start)
        XCTAssertEqual(little.window.frame.size, LittleWindowController.startSize)
        XCTAssertIdentical(little.window.firstResponder, little.chromeView, "the command bar's chrome has the keyboard")
        XCTAssertNotIdentical(little.window.firstResponder, little.page)
        for type in [NSWindow.ButtonType.closeButton, .miniaturizeButton, .zoomButton] {
            XCTAssertEqual(little.window.standardWindowButton(type)?.isHidden, true, "the card has no traffic lights")
        }
    }

    func testThePanelJoinsEverySpaceAndSitsBesideAFullScreenWindow() throws {
        let little = try XCTUnwrap(controller.openLittleWindow(url: nil))

        XCTAssertTrue(little.window.collectionBehavior.contains(.canJoinAllSpaces))
        XCTAssertTrue(little.window.collectionBehavior.contains(.fullScreenAuxiliary))
        XCTAssertTrue(little.window.styleMask.contains(.nonactivatingPanel))
        XCTAssertTrue(little.window.canBecomeKey)
        XCTAssertFalse(little.window.hidesOnDeactivate)
    }

    func testANavigationTurnsTheCardIntoThePageWindow() throws {
        let little = try XCTUnwrap(controller.openLittleWindow(url: nil))

        little.navigate(to: try XCTUnwrap(URL(string: "https://example.com/page")))

        XCTAssertEqual(little.mode, .page)
        XCTAssertEqual(little.window.frame.size, LittleWindowController.defaultSize)
        for type in [NSWindow.ButtonType.closeButton, .miniaturizeButton, .zoomButton] {
            XCTAssertEqual(little.window.standardWindowButton(type)?.isHidden, false)
        }
        XCTAssertIdentical(little.window.firstResponder, little.page)
        XCTAssertEqual(little.window.level, .normal)
        XCTAssertTrue(little.window.isVisible)
    }

    func testOnlyWebPagesAndLocalFilesAreOpenedFromTheBar() throws {
        let little = try XCTUnwrap(controller.openLittleWindow(url: nil))

        for address in ["javascript:alert(1)", "data:text/html,hi", "lilo-chrome://ui/index.html"] {
            little.navigate(to: try XCTUnwrap(URL(string: address)))
            XCTAssertEqual(little.mode, .start, address)
        }
    }

    func testCommandWInALittleWindowClosesItNotATabBehind() throws {
        let tab = try XCTUnwrap(controller.createTabStateFirst(url: URL(string: "https://example.com/behind")))
        let little = try openPage()

        XCTAssertTrue(controller.handleMonitoredKeyboardEvent(try command("w", keyCode: 13, in: little.window)),
                      "the page never sees the key")

        XCTAssertFalse(little.window.isVisible)
        XCTAssertTrue(controller.littleWindows.isEmpty)
        XCTAssertNotNil(controller.tabManager.tab(for: tab.id), "the tab in the browser window behind stays open")
    }

    func testShiftCommandWInALittleWindowClosesItNotTheBrowserWindow() throws {
        let little = try openPage()

        XCTAssertTrue(controller.handleMonitoredKeyboardEvent(try command("w", .shift, keyCode: 13, in: little.window)))

        XCTAssertFalse(little.window.isVisible)
        XCTAssertTrue(controller.littleWindows.isEmpty)
        XCTAssertTrue(browserContext.context.windows.windows.contains { $0 === controller }, "the browser window stays open")
    }

    func testABrowserShortcutInALittleWindowStillActsOnTheBrowserWindow() throws {
        _ = try XCTUnwrap(controller.createTabStateFirst(url: URL(string: "https://example.com/first")))
        let last = try XCTUnwrap(controller.createTabStateFirst(url: URL(string: "https://example.com/last")))
        let first = try XCTUnwrap(controller.tabManager.currentTabs.first { !$0.isClosed })
        controller.activateTabStateFirst(id: last.id)
        let little = try openPage()

        XCTAssertTrue(controller.handleMonitoredKeyboardEvent(try command("1", keyCode: 18, in: little.window)))

        XCTAssertEqual(controller.tabManager.activeTabId, first.id)
        XCTAssertTrue(little.window.isVisible)
    }

    func testEscapeClosesAPageWindowWhileThePageHasTheKeyboard() throws {
        let little = try openPage()
        little.chromeDidLoad()
        XCTAssertIdentical(little.window.firstResponder, little.page)

        little.window.sendEvent(try escape(in: little.window))

        XCTAssertFalse(little.window.isVisible)
        XCTAssertTrue(controller.littleWindows.isEmpty)
    }

    func testEscapeInTheStartCardIsTheCommandBarsToHandle() throws {
        let little = try XCTUnwrap(controller.openLittleWindow(url: nil))
        little.chromeDidLoad()

        little.window.sendEvent(try escape(in: little.window))

        XCTAssertTrue(little.window.isVisible, "the chrome's own Escape leaves a scope first, then asks the window to close")
    }

    func testEscapeClosesBeforeTheChromeHasLoaded() throws {
        let little = try XCTUnwrap(controller.openLittleWindow(url: nil))
        XCTAssertFalse(little.isChromeReady)

        little.window.sendEvent(try escape(in: little.window))

        XCTAssertFalse(little.window.isVisible)
    }

    func testTheStartCardClosesWhenTheUserClicksAwayButAPageWindowStays() throws {
        let card = try XCTUnwrap(controller.openLittleWindow(url: nil))
        let page = try openPage()
        for little in [card, page] {
            little.windowDidBecomeKey(Notification(name: NSWindow.didBecomeKeyNotification))
            little.chromeDidLoad()
            little.windowDidResignKey(Notification(name: NSWindow.didResignKeyNotification))
        }

        XCTAssertFalse(card.window.isVisible)
        XCTAssertTrue(page.window.isVisible)
        XCTAssertTrue(card.page.url == nil && controller.profileContext?.history.closedEntries().isEmpty == true, "an empty card leaves nothing behind")
    }

    func testTheBarsBridgeNavigatesAndFilesThePage() async throws {
        let little = try XCTUnwrap(controller.openLittleWindow(url: nil))
        let handler = LittleWindowBridgeHandler(little: little)

        _ = await handler.handle(message: try XCTUnwrap(BridgeMessage(dictionary: ["action": "navigate", "payload": ["url": "https://example.com/a"]])))
        XCTAssertEqual(little.mode, .page)

        _ = await handler.handle(message: try XCTUnwrap(BridgeMessage(dictionary: ["action": "littleOpenInSpace", "payload": ["spaceId": work.id.uuidString]])))
        XCTAssertEqual(controller.tabManager.currentSpaceId, work.id)
        XCTAssertTrue(controller.littleWindows.isEmpty)
        XCTAssertFalse(little.window.isVisible)
    }

    func testCommandEnterInTheBarOpensTheAddressAsATabAndClosesTheWindow() async throws {
        let little = try XCTUnwrap(controller.openLittleWindow(url: nil))
        let tabs = controller.tabManager.openTabs.count
        let handler = LittleWindowBridgeHandler(little: little)

        _ = await handler.handle(message: try XCTUnwrap(BridgeMessage(dictionary: ["action": "createTab", "payload": ["url": "https://example.com/b"]])))

        XCTAssertEqual(controller.tabManager.openTabs.count, tabs + 1)
        XCTAssertEqual(controller.tabManager.activeTab?.url, URL(string: "https://example.com/b"))
        XCTAssertFalse(little.window.isVisible)
    }

    func testTheBarsBridgeSharesOnlyTheSearchSettings() async throws {
        let little = try XCTUnwrap(controller.openLittleWindow(url: nil))
        let handler = LittleWindowBridgeHandler(little: little)
        XCTAssertTrue(handler.handledActions.isDisjoint(with: ["setSetting", "closeTab", "createSpace", "toggleSidebar"]))
        XCTAssertTrue(handler.handledActions.contains("getSettings"))
    }

    func testOpenInSpaceMovesTheLivePageIntoThatSpace() throws {
        let little = try XCTUnwrap(controller.openLittleWindow(url: nil))
        let page = little.page

        little.openInSpace(work.id)

        XCTAssertEqual(controller.tabManager.currentSpaceId, work.id)
        XCTAssertEqual(controller.tabManager.activeOpenTabId, page.id, "the live page became the active tab")
        XCTAssertTrue(controller.tabManager.stitchTabs.view(for: page.id) === page)
        XCTAssertTrue(controller.littleWindows.isEmpty)
        XCTAssertFalse(little.window.isVisible)
        XCTAssertEqual(controller.profileContext?.history.closedEntries().isEmpty, true, "a moved page is not a closed one")
    }

    func testOpenInASpaceOfAnotherProfileReloadsThePageThere() async throws {
        let little = try XCTUnwrap(controller.openLittleWindow(url: nil))
        let url = url("/doc")
        try await load(little, url)

        little.openInSpace(otherProfileSpace.id)

        XCTAssertEqual(controller.tabManager.currentSpaceId, otherProfileSpace.id)
        let active = try XCTUnwrap(controller.tabManager.activeTab)
        XCTAssertNotEqual(active.id, little.page.id, "another profile's session never takes this page")
        XCTAssertEqual(active.url, url)
        XCTAssertTrue(controller.littleWindows.isEmpty)
    }

    func testAPageOpeningANewTabGetsAnotherLittleWindowOnItsOwnSpace() async throws {
        let little = try XCTUnwrap(controller.openLittleWindow(url: nil))
        try await load(little, url("/opens"))
        controller.switchToSpace(work.id)
        let tabs = controller.tabManager.openTabs.count

        let page = try XCTUnwrap(little.page.page)
        for kind in [STITCH_INPUT_KIND_POINTER_DOWN, STITCH_INPUT_KIND_POINTER_UP] {
            var input = unsafe StitchInput()
            unsafe (input.kind, input.time_ns, input.x, input.y) = (kind, StitchPageRef.now, 50, 50)
            unsafe (input.click_count, input.buttons) = (1, kind == STITCH_INPUT_KIND_POINTER_DOWN ? 1 : 0)
            try unsafe page.input(input)
        }

        let shown = await pollUntil { self.controller.littleWindows.values.contains { $0 !== little && $0.page.url == self.url("/next") } }
        XCTAssertTrue(shown)
        XCTAssertEqual(controller.tabManager.openTabs.count, tabs, "no tab in the window behind")
        let opened = try XCTUnwrap(controller.littleWindows.values.first { $0 !== little })
        XCTAssertEqual(opened.spaceId, home.id)
        XCTAssertTrue(opened.page.session === little.page.session)
    }

    func testClosingTheBrowserWindowHandsItsLittleWindowsToAnother() throws {
        let little = try openPage()
        let other = makeTestWindow(browserContext.context, showing: work.id)
        defer { other.littleWindows.values.forEach { $0.window.close() }; other.window?.close() }

        controller.window?.close()

        XCTAssertTrue(little.window.isVisible)
        XCTAssertTrue(other.littleWindows[little.page.id] === little)
        XCTAssertTrue(little.owner === other)
    }

    func testTheLastBrowserWindowHidesWhileALittleWindowIsOpen() throws {
        let little = try openPage()
        let window = try XCTUnwrap(controller.window)
        window.makeKeyAndOrderFront(nil)

        XCTAssertFalse(controller.windowShouldClose(window), "closing it would quit the app")
        XCTAssertFalse(window.isVisible)
        XCTAssertTrue(little.window.isVisible)
    }

    func testClosingTheWindowSendsItsPageToRecentlyClosed() async throws {
        let little = try XCTUnwrap(controller.openLittleWindow(url: nil))
        let url = url("/read")
        try await load(little, url)

        little.closeCurrentTab(nil)

        let closed = await pollUntil { self.controller.littleWindows.isEmpty }
        XCTAssertTrue(closed, "the window closes once the page's beforeunload handlers let it")
        let entry = try XCTUnwrap(controller.profileContext?.history.closedEntries().first)
        XCTAssertEqual(entry.page?.url, url)
        XCTAssertEqual(entry.spaceId, home.id)
    }

    func testTheTitleBarWearsTheColorOfItsSpace() throws {
        let red = try browserContext.context.spaceManager!.createSpace(name: "Red", color: "#ff0000", profileId: home.profileId)
        let page = try XCTUnwrap(controller.tabManager.stitchTabs.makeView(dataStore: browserContext.context.engineFactory.defaultDataStore()))
        let other = LittleWindowController(page: page, spaceId: red.id, owner: controller)
        defer { other.window.close() }
        let expected = MainWindowController.resolvedSidebarBackgroundCSSColor(accentColor: "#ff0000")
        XCTAssertEqual(other.window.backgroundColor.cssHexString, expected, "a Space the window does not show")

        let shown = try XCTUnwrap(controller.openLittleWindow(url: nil))
        controller.applyWindowChromeColors("#841b23")
        controller.pendingWindowBackgroundPersistWork?.cancel()

        XCTAssertEqual(shown.window.backgroundColor.cssHexString, "#841b23", "the shown Space's new color")
        XCTAssertEqual(other.window.backgroundColor.cssHexString, expected)
    }
}
