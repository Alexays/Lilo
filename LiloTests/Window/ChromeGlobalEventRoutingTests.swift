import AppKit
import XCTest
@testable import Lilo

@MainActor
final class ChromeGlobalEventRoutingTests: XCTestCase {
    private var server: TinyHTTPServer!

    override func tearDown() {
        server = nil
        super.tearDown()
    }

    /// A window showing a Stitch tab that holds two committed pages, the second current, its field focused on load.
    private func makeTabWithHistory(_ browserContext: TemporaryBrowserContext) async throws -> (MainWindowController, StitchTabView, first: URL, second: URL) {
        server = try await TinyHTTPServer { request in
            let body = request.hasPrefix("GET /second ") ? "<input id=i autofocus>" : "<p>first</p>"
            return ("200 OK", ["Content-Type: text/html"], Data(body.utf8))
        }
        let context = browserContext.context
        let space = try context.spaceManager!.createSpace(name: "S", profileId: context.profileManager!.createProfile(name: "P").id)
        let controller = makeTestWindow(context, showing: space.id)
        let first = try XCTUnwrap(URL(string: "http://127.0.0.1:\(server.port)/"))
        let second = try XCTUnwrap(URL(string: "http://127.0.0.1:\(server.port)/second"))
        let tab = try XCTUnwrap(controller.createTabStateFirst(url: first))
        let view = try XCTUnwrap(controller.tabManager.stitchTabs.view(for: tab.id))
        // Each load must commit, not just start, before the next one: only then is it a back-forward entry.
        var committed = await pollUntil { view.url == first && !view.isLoading }
        XCTAssertTrue(committed, "\(first) never committed")
        view.load(second)
        committed = await pollUntil { view.url == second && !view.isLoading && view.canGoBack }
        XCTAssertTrue(committed, "\(second) never committed")
        return (controller, view, first, second)
    }

    /// A real release of a mouse's back then forward button, through the window's own monitor.
    func testAMouseBackAndForwardButtonGoThroughTheActiveTabsHistory() async throws {
        let browserContext = try await TemporaryBrowserContext()
        defer { browserContext.tearDown() }
        let (controller, view, first, second) = try await makeTabWithHistory(browserContext)
        controller.chromeInput.startMonitoring()
        defer { controller.chromeInput.stop() }
        // NSEvent's factory sets no button number; one built from a bare CGEvent loses its window.
        func release(_ button: Int64) throws {
            let cgEvent = try XCTUnwrap(NSEvent.mouseEvent(
                with: .otherMouseUp, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: controller.window!.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 0
            )?.cgEvent)
            cgEvent.setIntegerValueField(.mouseEventButtonNumber, value: button)
            NSApp.sendEvent(try XCTUnwrap(NSEvent(cgEvent: cgEvent)))
        }

        try release(3)
        let wentBack = await pollUntil { view.url == first }
        XCTAssertTrue(wentBack, "at \(view.url?.absoluteString ?? "nil"), loading \(view.isLoading)")
        try release(4)
        let wentForward = await pollUntil { view.url == second }
        XCTAssertTrue(wentForward, "at \(view.url?.absoluteString ?? "nil"), loading \(view.isLoading)")
    }

    func testThePreviousPageOpensInABackgroundTab() async throws {
        let browserContext = try await TemporaryBrowserContext()
        defer { browserContext.tearDown() }
        let (controller, view, first, second) = try await makeTabWithHistory(browserContext)
        let tabs = controller.tabManager.openTabs.count

        controller.openHistoryInNewTab(forward: false, inBackground: true)

        XCTAssertEqual(controller.tabManager.openTabs.count, tabs + 1)
        XCTAssertEqual(controller.tabManager.activeTabId, view.id)
        XCTAssertTrue(controller.tabManager.openTabs.contains { $0.id != view.id && $0.url == first })
        XCTAssertEqual(view.url, second, "the tab itself stays where it is")
    }

    /// A shown window whose focused page is `view`'s, with the window's key monitor running.
    private func focusPage(of view: StitchTabView, in controller: MainWindowController) throws -> NSWindow {
        let window = try XCTUnwrap(controller.window)
        window.alphaValue = 0
        window.orderFrontRegardless()
        window.setFrame(NSRect(x: -20000, y: -20000, width: 800, height: 600), display: false)
        view.frame = NSRect(x: 0, y: 0, width: 600, height: 400)
        window.contentView?.addSubview(view)
        // The view Stitch attaches over the tab's takes its keys.
        XCTAssertTrue(window.makeFirstResponder(view.subviews.first ?? view))
        window.makeKey()
        controller.chromeInput.startMonitoring()
        return window
    }

    private func sendKey(_ characters: String, _ flags: NSEvent.ModifierFlags, keyCode: UInt16, to window: NSWindow) throws {
        NSApp.sendEvent(try XCTUnwrap(NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: flags, timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: window.windowNumber, context: nil, characters: characters, charactersIgnoringModifiers: characters,
            isARepeat: false, keyCode: keyCode
        )))
    }

    private func evaluate(_ script: String, in view: StitchTabView) async throws -> Any? {
        let reply = try await AgentStitch.session(view).call("Runtime.evaluate", ["expression": script, "returnByValue": true])
        return (reply["result"] as? [String: Any])?["value"]
    }

    /// ⇧⌘C copies the page's address whether the page or the interface holds the focus, through the window's monitor.
    func testCommandShiftCCopiesThePageURLFromThePageOrTheInterface() async throws {
        let browserContext = try await TemporaryBrowserContext()
        defer { browserContext.tearDown() }
        let (controller, view, _, second) = try await makeTabWithHistory(browserContext)
        let pasteboard = NSPasteboard(name: NSPasteboard.Name("lilo.tests.\(UUID().uuidString)"))
        defer { pasteboard.releaseGlobally() }
        controller.chromeView.pasteboard = pasteboard
        let window = try focusPage(of: view, in: controller)
        defer { controller.chromeInput.stop() }

        try sendKey("C", [.shift, .command], keyCode: 8, to: window)
        let fromPage = await pollUntil { pasteboard.string(forType: .string) == second.absoluteString }
        XCTAssertTrue(fromPage, "copied from the page: \(pasteboard.string(forType: .string) ?? "nothing")")

        pasteboard.clearContents()
        controller.chromeView.frame = NSRect(x: 0, y: 0, width: 800, height: 40)
        window.contentView?.addSubview(controller.chromeView)
        XCTAssertTrue(window.makeFirstResponder(controller.chromeView))
        try sendKey("C", [.shift, .command], keyCode: 8, to: window)
        let fromInterface = await pollUntil { pasteboard.string(forType: .string) == second.absoluteString }
        XCTAssertTrue(fromInterface, "copied from the interface: \(pasteboard.string(forType: .string) ?? "nothing")")
    }

    func testCmdLRemainsReservedToLilo() {
        let controller = MainWindowController()
        let event = NSEvent.keyEvent(
            with: .keyDown,
            location: .zero,
            modifierFlags: [.command],
            timestamp: 0,
            windowNumber: controller.window!.windowNumber,
            context: nil,
            characters: "l",
            charactersIgnoringModifiers: "l",
            isARepeat: false,
            keyCode: 37
        )!

        XCTAssertTrue(controller.handleKeyboardShortcut(event))
    }

    func testReservedShortcutStaysWithLilo() {
        let controller = MainWindowController()
        let event = NSEvent.keyEvent(
            with: .keyDown,
            location: .zero,
            modifierFlags: [.command],
            timestamp: 0,
            windowNumber: controller.window!.windowNumber,
            context: nil,
            characters: "w",
            charactersIgnoringModifiers: "w",
            isARepeat: false,
            keyCode: 13
        )!

        XCTAssertTrue(controller.handleKeyboardShortcut(event))
    }

    func testNonReservedKeyFallsThroughToActiveContent() {
        let controller = MainWindowController()
        let sink = TestGlobalKeySinkView(frame: NSRect(x: 0, y: 0, width: 200, height: 200))

        controller.chromeInput.setContentView(sink)

        let event = NSEvent.keyEvent(
            with: .keyDown,
            location: .zero,
            modifierFlags: [],
            timestamp: 0,
            windowNumber: controller.window!.windowNumber,
            context: nil,
            characters: "x",
            charactersIgnoringModifiers: "x",
            isARepeat: false,
            keyCode: 7
        )!

        _ = controller.routeUnhandledGlobalEvent(event)

        XCTAssertEqual(sink.calls, [.keyDown("x")])
    }

    func testNonReservedKeyStaysLocalWhenChromeHasFocus() {
        let controller = MainWindowController()
        let sink = TestGlobalKeySinkView(frame: NSRect(x: 0, y: 0, width: 200, height: 200))

        controller.chromeInput.setContentView(sink)
        controller.chromeView.frame = controller.window!.contentView!.bounds
        controller.window?.contentView?.addSubview(controller.chromeView)
        XCTAssertTrue(controller.window!.makeFirstResponder(controller.chromeView))
        XCTAssertTrue(controller.isFirstResponderInsideChromeUI())

        let event = NSEvent.keyEvent(
            with: .keyDown,
            location: .zero,
            modifierFlags: [],
            timestamp: 0,
            windowNumber: controller.window!.windowNumber,
            context: nil,
            characters: "x",
            charactersIgnoringModifiers: "x",
            isARepeat: false,
            keyCode: 7
        )!

        XCTAssertFalse(controller.routeUnhandledGlobalEvent(event))
        XCTAssertEqual(sink.calls, [])
    }

    func testEscapeUsesNativeDeliveryWhenContentHasFocus() {
        let controller = MainWindowController()
        let sink = TestGlobalKeySinkView(frame: NSRect(x: 0, y: 0, width: 200, height: 200))

        controller.chromeInput.setContentView(sink)
        controller.window?.contentView?.addSubview(sink)
        XCTAssertTrue(controller.window!.makeFirstResponder(sink))

        let event = NSEvent.keyEvent(
            with: .keyDown,
            location: .zero,
            modifierFlags: [],
            timestamp: 0,
            windowNumber: controller.window!.windowNumber,
            context: nil,
            characters: "\u{1b}",
            charactersIgnoringModifiers: "\u{1b}",
            isARepeat: false,
            keyCode: 53
        )!

        XCTAssertFalse(controller.handleKeyboardShortcut(event))
        XCTAssertFalse(controller.routeUnhandledGlobalEvent(event))
        XCTAssertEqual(sink.calls, [])
    }

    func testKeyStaysWithFocusedNonContentViewLikeExtensionPopup() {
        let controller = MainWindowController()
        let contentSink = TestGlobalKeySinkView(frame: NSRect(x: 0, y: 0, width: 200, height: 200))
        controller.chromeInput.setContentView(contentSink)

        // An extension action popup hosted in this window's responder chain needs native delivery: the global fallback
        // would re-dispatch to the active tab and double-type every character.
        let popup = TestGlobalKeySinkView(frame: NSRect(x: 0, y: 0, width: 100, height: 100))
        controller.window?.contentView?.addSubview(popup)
        XCTAssertTrue(controller.window!.makeFirstResponder(popup))
        XCTAssertFalse(controller.isFirstResponderInsideChromeUI())
        XCTAssertFalse(controller.isFirstResponderInsideContentView())

        let event = NSEvent.keyEvent(
            with: .keyDown,
            location: .zero,
            modifierFlags: [],
            timestamp: 0,
            windowNumber: controller.window!.windowNumber,
            context: nil,
            characters: "a",
            charactersIgnoringModifiers: "a",
            isARepeat: false,
            keyCode: 0
        )!

        XCTAssertFalse(controller.routeUnhandledGlobalEvent(event))
        XCTAssertEqual(contentSink.calls, [])
    }

    func testOpenHistoryMenuActionFocusesChromeBeforeOpeningCommandBar() {
        let controller = MainWindowController()
        let sink = TestGlobalKeySinkView(frame: NSRect(x: 0, y: 0, width: 200, height: 200))

        controller.chromeView.frame = controller.window!.contentView!.bounds
        controller.window?.contentView?.addSubview(controller.chromeView)
        controller.window?.contentView?.addSubview(sink)
        XCTAssertTrue(controller.window!.makeFirstResponder(sink))
        XCTAssertFalse(controller.isFirstResponderInsideChromeUI())

        controller.openHistory(nil)

        XCTAssertTrue(controller.isFirstResponderInsideChromeUI())
    }
}

@MainActor
private final class TestGlobalKeySinkView: NSView {
    enum Call: Equatable {
        case keyDown(String)
    }

    var calls: [Call] = []

    override var acceptsFirstResponder: Bool { true }

    override func keyDown(with event: NSEvent) {
        calls.append(.keyDown(event.charactersIgnoringModifiers ?? ""))
    }
}
