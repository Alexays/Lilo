import AppKit
import os
import XCTest
@testable import Lilo

/// A page's alert, confirm, prompt or sign-in covers its own tab only, and a beforeunload prompt never waits where
/// nobody can see it: a page off screen leaves without one unless the user closes its tab.
@MainActor
final class StitchTabDialogTests: XCTestCase {
    private var browserContext: TemporaryBrowserContext!
    private var controller: MainWindowController!
    private var profileId: UUID!
    private var server: TinyHTTPServer!
    private let pages = OSAllocatedUnfairLock(initialState: [String: String]())

    override func setUp() async throws {
        try await super.setUp()
        let pages = pages
        // /auth asks user:secret, /deny refuses every sign-in; any other path serves the page stored for it.
        server = try await TinyHTTPServer { request in
            let path = request.split(separator: " ").dropFirst().first.map(String.init) ?? ""
            if path.hasPrefix("/auth") || path == "/deny" {
                if path != "/deny", request.range(of: "Authorization: Basic dXNlcjpzZWNyZXQ=", options: .caseInsensitive) != nil {
                    return ("200 OK", ["Content-Type: text/html"], Data("<p>welcome</p>".utf8))
                }
                return ("401 Unauthorized", ["WWW-Authenticate: Basic realm=\"test\"", "Content-Type: text/html"], Data("<p>denied</p>".utf8))
            }
            return ("200 OK", ["Content-Type: text/html"], Data((pages.withLock { $0[path] } ?? "<p>page</p>").utf8))
        }
        browserContext = try await TemporaryBrowserContext()
        let context = browserContext.context
        profileId = try context.profileManager!.createProfile(name: "P").id
        let space = try context.spaceManager!.createSpace(name: "S", profileId: profileId)
        controller = MainWindowController(context: context)
        // Transparent, off screen and never key, so nothing shows to whoever runs the tests.
        let window = try XCTUnwrap(controller.window)
        window.alphaValue = 0
        window.orderFrontRegardless()
        window.setFrame(NSRect(x: -20000, y: -20000, width: 1000, height: 700), display: false)
        let container = NSView(frame: NSRect(x: 0, y: 0, width: 1000, height: 650))
        try XCTUnwrap(window.contentView).addSubview(container)
        controller.contentContainerView = container
        context.windows.add(controller)
        controller.switchToSpace(space.id)
    }

    override func tearDown() {
        if let window = controller.window, let sheet = window.attachedSheet { window.endSheet(sheet) }
        controller.window?.close()
        controller = nil
        browserContext.tearDown()
        browserContext = nil
        server = nil
        super.tearDown()
    }

    private var host: String { "127.0.0.1:\(server.port)" }

    private func url(_ path: String) -> URL { URL(string: "http://\(host)\(path)")! }

    /// A tab loading `path`, shown unless `activate` is false, and its Stitch view.
    private func tab(_ path: String, activate: Bool = true) throws -> (UUID, StitchTabView) {
        let tab = try XCTUnwrap(controller.createTabStateFirst(url: url(path), activate: activate))
        return (tab.id, try XCTUnwrap(controller.tabManager.stitchTabs.view(for: tab.id)))
    }

    /// A page tab with `html` loaded, shown unless `activate` is false.
    private func pageTab(_ html: String = "<p>page</p>", activate: Bool = true) async throws -> (UUID, StitchTabView) {
        let path = "/page/\(UUID().uuidString)"
        pages.withLock { $0[path] = html }
        let (id, view) = try tab(path, activate: activate)
        let loaded = await pollUntil { !view.isLoading && view.page?.paint.load ?? 0 > 0 }
        XCTAssertTrue(loaded, "the page loads")
        return (id, view)
    }

    /// The value of `script` in the page's own world, run as from a click.
    @discardableResult
    private func js(_ script: String, in view: StitchTabView) async throws -> Any? {
        let reply = try await AgentStitch.session(view).call("Runtime.evaluate", [
            "expression": script, "returnByValue": true, "awaitPromise": true, "userGesture": true
        ])
        let value = (reply["result"] as? [String: Any])?["value"]
        return value is NSNull ? nil : value
    }

    /// Runs `script` on the page once the evaluation returned: a dialog blocks the page until it is answered.
    private func raise(_ script: String, in view: StitchTabView) async throws -> TabModalDialogView {
        try await js("setTimeout(() => { \(script) }); true", in: view)
        let raised = await pollUntil { !view.modalDialogs.isEmpty }
        XCTAssertTrue(raised, script)
        return try XCTUnwrap(view.modalDialogs.first)
    }

    private func pageValue(_ expression: String, in view: StitchTabView) async -> Any? {
        try? await js(expression, in: view)
    }

    private static let asksToLeave = "<script>addEventListener('beforeunload', e => e.preventDefault())</script>"

    func testTabOfABackgroundSpaceLeavesWithoutABeforeunloadPrompt() async throws {
        let (_, view) = try await pageTab(Self.asksToLeave)
        // A page asks before leaving only once the user used it.
        try await js("document.body.click(); true", in: view)
        controller.switchToSpace(try browserContext.context.spaceManager!.createSpace(name: "Other", profileId: profileId).id)
        XCTAssertNil(view.window)

        try await js("setTimeout(() => location.href = '/left'); true", in: view)

        let left = await pollUntil { view.url?.path == "/left" }
        XCTAssertTrue(left, "the page-initiated navigation completes")
    }

    func testAlertOfABackgroundTabWaitsOverItsOwnPage() async throws {
        let window = try XCTUnwrap(controller.window)
        let (_, active) = try await pageTab("<p>active</p>")
        let (tabId, view) = try await pageTab(activate: false)
        XCTAssertNil(view.window)

        let dialog = try await raise("window.answered = alert('hi') ?? true", in: view)

        XCTAssertNotNil(controller.tabManager.tab(for: tabId)?.awaitingInputSince, "the sidebar marks the tab as waiting for the user")
        XCTAssertTrue(dialog.superview === view, "the alert waits over its own page")
        XCTAssertNil(window.attachedSheet, "nothing covers the window")

        // The tab on screen goes on: its own page asks and gets its answer while the other one waits.
        let confirm = try await raise("window.answer = confirm('sure?')", in: active)
        try XCTUnwrap(defaultButton(of: confirm)).performClick(nil)
        let confirmed = await pollUntil { await self.pageValue("window.answer", in: active) as? Bool == true }
        XCTAssertTrue(confirmed, "the shown tab's page runs on")
        XCTAssertEqual(view.modalDialogs.count, 1, "the background alert still waits")

        controller.activateTabStateFirst(id: tabId)

        let focused = await pollUntil { (window.firstResponder as? NSView)?.isDescendant(of: dialog) == true }
        XCTAssertTrue(focused, "the alert takes the keyboard once its tab shows")
        try XCTUnwrap(defaultButton(of: dialog)).performClick(nil)
        let answered = await pollUntil { await self.pageValue("window.answered === true", in: view) as? Bool == true }
        XCTAssertTrue(answered, "the page runs on once the alert is answered")
        XCTAssertNil(dialog.superview)
        XCTAssertNil(controller.tabManager.tab(for: tabId)?.awaitingInputSince)
    }

    func testSwitchingTabsKeepsTheDialogAndWhatWasTyped() async throws {
        let window = try XCTUnwrap(controller.window)
        let (tabId, view) = try await pageTab()

        let dialog = try await raise("window.answer = prompt('Name?', 'default')", in: view)
        let field = try XCTUnwrap(textFields(in: dialog).first)
        let typing = await pollUntil { ((window.firstResponder as? NSText)?.delegate as? NSView) === field }
        XCTAssertTrue(typing, "the prompt's field takes the keyboard")
        (window.firstResponder as? NSTextView)?.insertText("typed", replacementRange: NSRange(location: NSNotFound, length: 0))

        controller.createTabStateFirst(url: nil)
        XCTAssertNil(view.window)
        XCTAssertNotNil(controller.tabManager.tab(for: tabId)?.awaitingInputSince, "the tab it left is marked as waiting")
        controller.activateTabStateFirst(id: tabId)

        XCTAssertTrue(view.modalDialogs.first === dialog)
        XCTAssertEqual(field.stringValue, "typed", "what was typed is still there")
        let refocused = await pollUntil { ((window.firstResponder as? NSText)?.delegate as? NSView) === field }
        XCTAssertTrue(refocused, "the field has the keyboard again")
        try XCTUnwrap(defaultButton(of: dialog)).performClick(nil)
        let answered = await pollUntil { await self.pageValue("window.answer", in: view) as? String == "typed" }
        XCTAssertTrue(answered, "the page gets what was typed")
    }

    func testClosingTheTabAnswersItsDialog() async throws {
        let (tabId, view) = try await pageTab()
        let dialog = try await raise("confirm('sure?')", in: view)

        controller.closeTabStateFirst(id: tabId)

        let closed = await pollUntil { self.controller.tabManager.tab(for: tabId) == nil }
        XCTAssertTrue(closed, "the page blocked on its dialog does not hold the close")
        XCTAssertNil(dialog.superview, "the dialog is answered")
        XCTAssertTrue(view.modalDialogs.isEmpty)
    }

    func testNavigatingAwayAnswersTheDialog() async throws {
        let (tabId, view) = try await pageTab()
        _ = try await raise("alert('hi')", in: view)

        view.load(url("/next"))

        let left = await pollUntil { view.url?.path == "/next" && !view.isLoading }
        XCTAssertTrue(left, "the new page loads")
        XCTAssertTrue(view.modalDialogs.isEmpty)
        XCTAssertNil(controller.tabManager.tab(for: tabId)?.awaitingInputSince)
    }

    func testKeysAnswerTheDialogOnlyWhileItHasTheKeyboard() async throws {
        let window = try XCTUnwrap(controller.window)
        let (_, view) = try await pageTab()
        let dialog = try await raise("window.answer = confirm('sure?')", in: view)

        window.makeFirstResponder(controller.chromeView)
        _ = window.performKeyEquivalent(with: try key(53, in: window))
        XCTAssertNotNil(dialog.superview, "Escape typed in the sidebar or address bar leaves the dialog alone")

        window.makeFirstResponder(view)
        XCTAssertTrue((window.firstResponder as? NSView)?.isDescendant(of: dialog) == true, "focusing the page focuses its dialog")
        XCTAssertTrue(window.performKeyEquivalent(with: try key(36, in: window)))
        let accepted = await pollUntil { await self.pageValue("window.answer", in: view) as? Bool == true }
        XCTAssertTrue(accepted, "Return answers as the default button")
        XCTAssertTrue((window.firstResponder as? NSView)?.isDescendant(of: view) == true, "the page has the keyboard back")

        let again = try await raise("window.answer = confirm('again?')", in: view)
        XCTAssertTrue((window.firstResponder as? NSView)?.isDescendant(of: again) == true)
        XCTAssertTrue(window.performKeyEquivalent(with: try key(53, in: window)))
        let cancelled = await pollUntil { await self.pageValue("window.answer", in: view) as? Bool == false }
        XCTAssertTrue(cancelled, "Escape answers as Cancel")
    }

    func testReturnAnywhereElseInTheWindowLeavesTheDialogAlone() async throws {
        let window = try XCTUnwrap(controller.window)
        let (_, view) = try await pageTab()
        let dialog = try await raise("window.answer = confirm('sure?')", in: view)
        XCTAssertNil(window.defaultButtonCell, "the dialog's default button is not the window's")

        window.makeFirstResponder(nil)
        window.sendEvent(try key(36, in: window))
        _ = window.performKeyEquivalent(with: try key(36, in: window))

        XCTAssertNotNil(dialog.superview, "a Return nothing handles does not answer the dialog")
        XCTAssertEqual(view.modalDialogs.count, 1)
    }

    func testCommittingANewPageAnswersTheDialogOfTheOldOne() async throws {
        let (tabId, view) = try await pageTab()
        _ = try await raise("fetch('/auth')", in: view)

        try await js("location.href = '/left'; true", in: view)

        let left = await pollUntil { view.url?.path == "/left" && view.modalDialogs.isEmpty }
        XCTAssertTrue(left, "the old page's sign-in goes with it")
        XCTAssertNil(controller.tabManager.tab(for: tabId)?.awaitingInputSince)
    }

    func testAnEndedPageProcessAnswersTheDialog() async throws {
        let (_, view) = try await pageTab()
        _ = try await raise("alert('hi')", in: view)

        XCTAssertEqual(kill(pid_t(try XCTUnwrap(view.page?.helperPid)), SIGKILL), 0)

        let answered = await pollUntil { view.modalDialogs.isEmpty }
        XCTAssertTrue(answered, "the dialog of a page that is gone does not stay over its tab")
    }

    func testStoppingALoadAnswersItsSignIn() async throws {
        let (tabId, view) = try tab("/deny")
        let asked = await pollUntil { !view.modalDialogs.isEmpty }
        XCTAssertTrue(asked)

        view.stopLoading()

        XCTAssertTrue(view.modalDialogs.isEmpty)
        XCTAssertNil(controller.tabManager.tab(for: tabId)?.awaitingInputSince)
    }

    func testVoiceOverReadsTheDialogInPlaceOfThePage() async throws {
        let (_, view) = try await pageTab()
        let dialog = try await raise("alert('hi')", in: view)

        let children = NSAccessibility.unignoredChildren(from: view.accessibilityChildren() ?? [])
        XCTAssertEqual(children.count, 1, "the page under the dialog is out of reach")
        XCTAssertTrue(children.first as? TabModalDialogView === dialog)
        XCTAssertEqual(dialog.accessibilitySubrole(), .dialog)
        XCTAssertEqual(dialog.accessibilityLabel(), "\(host) says")
    }

    func testAuthPromptOfABackgroundTabWaitsOverItsPageAndSignsIn() async throws {
        let window = try XCTUnwrap(controller.window)
        let (tabId, view) = try tab("/auth", activate: false)

        let marked = await pollUntil { self.controller.tabManager.tab(for: tabId)?.awaitingInputSince != nil }
        XCTAssertTrue(marked, "the sidebar marks the tab as waiting for the user")
        XCTAssertNil(window.attachedSheet, "nothing covers the window")
        let dialog = try XCTUnwrap(view.modalDialogs.first)
        XCTAssertTrue(texts(in: dialog).contains("Authentication Required"), "\(texts(in: dialog))")

        controller.activateTabStateFirst(id: tabId)

        let fields = textFields(in: dialog)
        XCTAssertEqual(fields.count, 2)
        let password = try XCTUnwrap(fields.last as? NSSecureTextField, "the password is typed in secure entry")
        let typing = await pollUntil { ((window.firstResponder as? NSText)?.delegate as? NSView) === fields.first }
        XCTAssertTrue(typing, "the username field takes the keyboard once the tab shows")
        XCTAssertFalse(buttons(in: dialog).contains { $0.title == "Remember this password" }, "a cleartext password is never kept")
        XCTAssertTrue(texts(in: dialog).contains { $0.contains("Realm: \"test\"") && $0.contains("sent unencrypted") }, "\(texts(in: dialog))")
        fields.first?.stringValue = "user"
        password.stringValue = "secret"
        try XCTUnwrap(defaultButton(of: dialog)).performClick(nil)

        let signedIn = await pollUntil { await self.pageValue("document.body?.innerText ?? ''", in: view) as? String == "welcome" }
        XCTAssertTrue(signedIn, "the server gets the credentials")
    }

    func testCancellingTheAuthPromptShowsTheServersPage() async throws {
        let (_, view) = try tab("/deny")
        let asked = await pollUntil { !view.modalDialogs.isEmpty }
        XCTAssertTrue(asked)
        let dialog = try XCTUnwrap(view.modalDialogs.first)

        try XCTUnwrap(buttons(in: dialog).first { $0.title == "Cancel" }).performClick(nil)

        let shown = await pollUntil { await self.pageValue("document.body?.innerText ?? ''", in: view) as? String == "denied" }
        XCTAssertTrue(shown, "the server's own 401 page shows")
    }

    func testRepeatedDialogsCanBeStopped() async throws {
        let (_, view) = try await pageTab()

        let first = try await raise("window.count = 0; while (window.count < 1000) { window.count++; alert(window.count) }", in: view)
        XCTAssertNil(suppressionBox(in: first), "the first dialog offers nothing more")
        try XCTUnwrap(defaultButton(of: first)).performClick(nil)

        let offered = await pollUntil { view.modalDialogs.first.flatMap(self.suppressionBox(in:)) != nil }
        XCTAssertTrue(offered, "the next one offers to stop them")
        let second = try XCTUnwrap(view.modalDialogs.first)
        try XCTUnwrap(suppressionBox(in: second)).state = .on
        try XCTUnwrap(defaultButton(of: second)).performClick(nil)

        let freed = await pollUntil { await self.pageValue("window.count", in: view) as? Int == 1000 }
        XCTAssertTrue(freed, "the page's further dialogs are dismissed")
        XCTAssertTrue(view.modalDialogs.isEmpty)
    }

    /// Every view under `root`, depth first.
    private func views(in root: NSView) -> [NSView] {
        root.subviews.flatMap { [$0] + views(in: $0) }
    }

    private func texts(in dialog: NSView) -> [String] {
        views(in: dialog).compactMap { ($0 as? NSTextField)?.stringValue ?? ($0 as? NSTextView)?.string }
    }

    private func textFields(in dialog: NSView) -> [NSTextField] {
        views(in: dialog).compactMap { $0 as? NSTextField }.filter(\.isEditable)
    }

    private func buttons(in dialog: NSView) -> [NSButton] {
        views(in: dialog).compactMap { $0 as? NSButton }
    }

    private func defaultButton(of dialog: NSView) -> NSButton? {
        buttons(in: dialog).first { $0.tintProminence == .primary }
    }

    private func suppressionBox(in dialog: NSView) -> NSButton? {
        buttons(in: dialog).first { $0.title.hasPrefix("Prevent this page") }
    }

    private func key(_ keyCode: UInt16, in window: NSWindow) throws -> NSEvent {
        let characters = keyCode == 53 ? "\u{1b}" : "\r"
        return try XCTUnwrap(NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: window.windowNumber, context: nil, characters: characters,
            charactersIgnoringModifiers: characters, isARepeat: false, keyCode: keyCode
        ))
    }
}
