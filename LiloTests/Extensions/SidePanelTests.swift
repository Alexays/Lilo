import AppKit
import Network
import Stitch
import WebKit
import XCTest
@testable import Lilo

/// `chrome.sidePanel` as in Chrome: the panel docks in the browser window beside the content, one at
/// a time, and follows the active tab between the extension-wide panel and tab-specific ones.
@MainActor
final class SidePanelTests: XCTestCase {
    private var browserContext: TemporaryBrowserContext!
    private var tempDir: URL!
    private var window: MainWindowController!
    private var registry: ProfileExtensionRegistry!
    private var router: GapBridgeRouter!
    private var extensionId: String!
    /// The window's two tabs: `first` is active at the start.
    private var first: UUID!
    private var second: UUID!
    private var savedWidth: Any?

    override func setUp() async throws {
        try await super.setUp()
        savedWidth = UserDefaults.lilo.object(forKey: "sidePanel.width")
        UserDefaults.lilo.removeObject(forKey: "sidePanel.width")
        browserContext = try await TemporaryBrowserContext()
        tempDir = FileManager.default.temporaryDirectory.appendingPathComponent("side-panel-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)

        let context = browserContext.context
        let profileId = try context.profileManager!.createProfile(name: "P").id
        let space = try context.spaceManager!.createSpace(name: "S", profileId: profileId)
        registry = try context.profileContexts.context(for: profileId).extensions
        extensionId = try await install("Panel")

        window = MainWindowController(context: context)
        window.window?.setContentSize(NSSize(width: 1200, height: 800))
        window.setupViews()
        context.windows.add(window)
        window.switchToSpace(space.id)
        first = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "about:blank"))?.id)
        second = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "about:blank"), activate: false)?.id)
        window.activateTabStateFirst(id: first)
        router = context.engineFactory.gapRouter
    }

    override func tearDown() async throws {
        window.sidePanel.closeAll()
        browserContext.tearDown()
        browserContext = nil
        try? FileManager.default.removeItem(at: tempDir)
        UserDefaults.lilo.set(savedWidth, forKey: "sidePanel.width")
        try await super.tearDown()
    }

    private func install(_ name: String) async throws -> String {
        let dir = tempDir.appendingPathComponent(name)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let manifest = #"{"manifest_version":3,"name":"\#(name)","version":"1.0","permissions":["sidePanel"],"side_panel":{"default_path":"panel.html"}}"#
        try manifest.write(to: dir.appendingPathComponent("manifest.json"), atomically: true, encoding: .utf8)
        for page in ["panel", "tab", "other"] {
            try "<title>\(page)</title>".write(to: dir.appendingPathComponent("\(page).html"), atomically: true, encoding: .utf8)
        }
        try #"""
        chrome.sidePanel.onOpened.addListener((info) => { document.title = 'opened ' + JSON.stringify(info); });
        chrome.sidePanel.onClosed.addListener((info) => { document.title = 'closed ' + JSON.stringify(info); });
        """#.write(to: dir.appendingPathComponent("listener.js"), atomically: true, encoding: .utf8)
        try #"<title>listening</title><script src="listener.js"></script>"#.write(to: dir.appendingPathComponent("listener.html"), atomically: true, encoding: .utf8)
        let before = Set(registry.loadedExtensions.map(\.id))
        try await registry.load(from: dir)
        return try XCTUnwrap(registry.loadedExtensions.map(\.id).first { !before.contains($0) })
    }

    @discardableResult
    private func call(_ method: String, _ params: [String: Any] = [:], from id: String? = nil) async -> (result: Any?, error: String?) {
        await router.route(namespace: "sidePanel", method: method, params: params, extensionId: id ?? extensionId, fromWorker: true, registry: registry)
    }

    /// What JS sends for `{tabId}`: the tab's position beside its WebKit id.
    private func tab(_ tabId: UUID, webKitId: Int = 1) throws -> [String: Any] {
        let adapter = try XCTUnwrap(window.tabManager.tabAdapter(for: tabId))
        return ["tabId": webKitId, "tab": try XCTUnwrap(registry.tabPosition(of: adapter, extensionId: extensionId))]
    }

    private var thisWindow: [String: Any] {
        ["windowId": 1, "windowPosition": window.tabManager.windowAdapter.flatMap { registry.windowPosition(of: $0, extensionId: extensionId) } ?? -1]
    }

    private func gesture(_ params: [String: Any]) -> [String: Any] {
        params.merging(["userGesture": true]) { $1 }
    }

    private func panelLoads(_ page: String) async -> Bool {
        await pollUntil { self.window.sidePanel.webView?.url?.lastPathComponent == "\(page).html" && self.window.sidePanel.webView?.isLoading == false }
    }

    private var panelView: SidePanelView? {
        window.window?.contentView?.subviews.lazy.compactMap { $0 as? SidePanelView }.first
    }

    // MARK: - Docking

    func testThePanelDocksRightOfTheContentWhichShrinks() async throws {
        let fullWidth = window.contentFrameRect().width

        let (_, error) = await call("open", gesture(thisWindow))

        XCTAssertNil(error)
        let loaded = await panelLoads("panel")
        XCTAssertTrue(loaded)
        let panel = try XCTUnwrap(panelView)
        XCTAssertEqual(panel.frame.width, SidePanelController.minimumWidth, "Chrome's default width")
        XCTAssertEqual(window.contentFrameRect().width, fullWidth - SidePanelController.minimumWidth - SplitDividerView.width)
        XCTAssertEqual(panel.frame.maxX, try XCTUnwrap(window.window?.contentView).bounds.maxX - MainWindowController.contentInset)
        XCTAssertNil(registry.tabPosition(of: try XCTUnwrap(window.sidePanel.webView), extensionId: extensionId), "a side panel is not a tab")
    }

    func testRightPositionDocksThePanelAgainstThePage() async throws {
        window.tabLayout = TabLayout(position: .right, storedAddress: nil)
        window.applySidebarLayout(animated: false)

        await call("open", gesture(thisWindow))

        let panel = try XCTUnwrap(panelView)
        let bounds = try XCTUnwrap(window.window?.contentView).bounds
        XCTAssertEqual(panel.frame.maxX, bounds.maxX - window.sidebarWidth - MainWindowController.contentInset, "between the page and the sidebar")
        XCTAssertEqual(panel.frame.minX, window.contentFrameRect().maxX + SplitDividerView.width)
        XCTAssertEqual(panel.frame.maxY, bounds.maxY - MainWindowController.contentInset, "a card of its own beside the page toolbar")
    }

    func testThePanelAndDividerStayAboveTheFrameAndBelowTheChrome() async throws {
        await call("open", gesture(thisWindow))

        let subviews = try XCTUnwrap(window.window?.contentView).subviews
        let frameIndex = try XCTUnwrap(subviews.firstIndex { $0 === window.windowFrameView })
        let panelIndex = try XCTUnwrap(subviews.firstIndex { $0 is SidePanelView })
        let dividerIndex = try XCTUnwrap(subviews.firstIndex { $0 is SplitDividerView })
        let chromeIndex = try XCTUnwrap(subviews.firstIndex { $0 === window.chromeView })
        XCTAssertGreaterThan(panelIndex, frameIndex, "the opaque frame covers the room reserved for the panel")
        XCTAssertGreaterThan(dividerIndex, frameIndex, "the resize handle stays visible too")
        XCTAssertLessThan(panelIndex, chromeIndex, "chrome overlays can still cover the panel")
        XCTAssertLessThan(dividerIndex, chromeIndex)
    }

    func testThePanelTakesTheNewSpaceColor() async throws {
        await call("open", gesture(thisWindow))
        let panel = try XCTUnwrap(panelView)
        window.contentContainerView.wantsLayer = true

        window.applyWindowChromeColors("#841b23")

        let surface = window.currentContentSurfaceColor.cssHexString
        XCTAssertEqual(panel.layer?.backgroundColor.flatMap(NSColor.init(cgColor:))?.cssHexString, surface, "the header band")
    }

    /// The gap beside the panel is the frame's own band: the divider leaves it clear and takes
    /// the frame color only for its corner bites, on solid and on glass.
    func testTheDividerLeavesItsGapToTheFrameBand() async throws {
        await call("open", gesture(thisWindow))
        let loaded = await panelLoads("panel")
        XCTAssertTrue(loaded)
        let panel = try XCTUnwrap(panelView)
        let divider = try XCTUnwrap(try XCTUnwrap(window.window?.contentView).subviews
            .lazy.compactMap { $0 as? SplitDividerView }.first { $0.frame.maxX == panel.frame.minX })
        window.pendingWindowBackgroundPersistWork?.cancel()

        let spaceColor = try XCTUnwrap(NSColor(cssHex: "#841b23"))
        func assertDivider(_ expected: NSColor, _ label: String, file: StaticString = #filePath, line: UInt = #line) {
            let layers = divider.layer?.sublayers ?? []
            let gap = layers.first?.backgroundColor.flatMap { NSColor(cgColor: $0) }
            XCTAssertEqual(gap?.alphaComponent ?? -1, 0, "\(label): the gap stays clear for the frame band", file: file, line: line)
            // Sublayer 2 is the first corner bite; a shape layer paints with fillColor.
            let bite = (layers.dropFirst(2).first as? CAShapeLayer)?.fillColor.flatMap { NSColor(cgColor: $0) }
            XCTAssertEqual(bite?.cssHexString, expected.cssHexString, "\(label) bite", file: file, line: line)
            XCTAssertEqual(bite?.alphaComponent ?? -1, expected.alphaComponent, accuracy: 0.001, "\(label) bite", file: file, line: line)
        }

        window.applyWindowChromeColors("#841b23")
        assertDivider(spaceColor, "solid")
        window.applyWindowMaterial("glass")
        assertDivider(spaceColor.withAlphaComponent(0.06), "glass")
        window.applyWindowMaterial("solid")
        assertDivider(spaceColor, "solid again")
    }

    func testAShrinkingWindowNarrowsThePanelInsteadOfCoveringTheSidebar() async throws {
        await call("open", gesture(thisWindow))
        let panel = try XCTUnwrap(panelView)

        window.window?.setContentSize(NSSize(width: 600, height: 400))

        let content = window.contentFrameRect()
        XCTAssertGreaterThanOrEqual(content.width, 200, "the content keeps room")
        XCTAssertEqual(window.contentContainerView.frame, content)
        XCTAssertEqual(panel.frame.minX, content.maxX + SplitDividerView.width, "beside the content, clear of the sidebar")
        XCTAssertEqual(panel.frame.maxX, 600 - MainWindowController.contentInset)

        window.window?.setContentSize(NSSize(width: 1200, height: 800))
        XCTAssertEqual(panel.frame.width, SidePanelController.minimumWidth, "back to its width once there is room")
    }

    func testShowingTheSidebarNarrowsThePanel() async throws {
        window.toggleSidebar()
        window.window?.setContentSize(NSSize(width: 800, height: 600))
        await call("open", gesture(thisWindow))
        let panel = try XCTUnwrap(panelView)
        XCTAssertEqual(panel.frame.width, SidePanelController.minimumWidth)

        window.toggleSidebar()

        XCTAssertGreaterThanOrEqual(window.contentFrameRect().width, 200, "the content keeps room")
        XCTAssertEqual(panel.frame.minX, window.contentFrameRect().maxX + SplitDividerView.width)
    }

    func testThePanelIsListedAsASidePanelContext() async throws {
        await call("open", gesture(thisWindow))
        let loaded = await panelLoads("panel")
        XCTAssertTrue(loaded)

        let (views, error) = await router.route(
            namespace: "runtime", method: "extensionViews", params: [:], extensionId: extensionId, fromWorker: true, registry: registry
        )

        XCTAssertNil(error)
        let url = try XCTUnwrap(window.sidePanel.webView?.url)
        XCTAssertEqual(views as? [[String: String]], [["contextType": "SIDE_PANEL", "url": url.absoluteString]])
    }

    func testHoveringTheDividerTintsItWithTheSidebarsAccent() async throws {
        await call("open", gesture(thisWindow))
        let loaded = await panelLoads("panel")
        XCTAssertTrue(loaded)
        window.sidePanel.setAccentColor("#7a52d6")
        let panel = try XCTUnwrap(panelView)
        let contentView = try XCTUnwrap(window.window?.contentView)
        let divider = try XCTUnwrap(contentView.subviews.lazy.compactMap { $0 as? SplitDividerView }.first { $0.frame.maxX == panel.frame.minX })
        let handle = try XCTUnwrap(divider.layer?.sublayers?[1])

        window.sidePanel.pointerMoved(to: divider.convert(NSPoint(x: divider.bounds.midX, y: divider.bounds.midY), to: nil))
        XCTAssertEqual(handle.opacity, 1)
        XCTAssertEqual(handle.frame, divider.bounds, "the whole edge, as the sidebar's")
        XCTAssertEqual(handle.backgroundColor, NSColor(cssHex: "#7a52d6")?.withAlphaComponent(0.12).cgColor)

        window.sidePanel.pointerMoved(to: panel.convert(NSPoint(x: panel.bounds.midX, y: panel.bounds.midY), to: nil))
        XCTAssertEqual(handle.opacity, 0)
    }

    func testTheUserResizesThePanelAndTheWidthIsRemembered() async throws {
        await call("open", gesture(thisWindow))
        let divider = try XCTUnwrap(window.window?.contentView?.subviews.lazy.compactMap { $0 as? SplitDividerView }.first)
        let bounds = try XCTUnwrap(window.window?.contentView).bounds

        divider.onDrag?(NSPoint(x: bounds.maxX - MainWindowController.contentInset - 500 - SplitDividerView.width / 2, y: 100))
        divider.onDragEnd?()
        XCTAssertEqual(panelView?.frame.width, 500)
        divider.onDrag?(NSPoint(x: bounds.maxX - 100, y: 100))
        divider.onDragEnd?()
        XCTAssertEqual(panelView?.frame.width, SidePanelController.minimumWidth, "never narrower than Chrome's minimum")
        divider.onDrag?(NSPoint(x: bounds.maxX - MainWindowController.contentInset - 420 - SplitDividerView.width / 2, y: 100))
        divider.onDragEnd?()

        window.sidePanel.closePanel()
        XCTAssertNil(panelView)
        await call("open", gesture(thisWindow))
        XCTAssertEqual(panelView?.frame.width, 420, "every extension panel opens at the last width")
        XCTAssertEqual(UserDefaults.lilo.double(forKey: "sidePanel.width"), 420)
    }

    func testTheHeaderAndWindowCloseCloseThePanel() async throws {
        await call("open", gesture(thisWindow))
        let fullWidth = window.contentFrameRect().width + SidePanelController.minimumWidth + SplitDividerView.width
        try XCTUnwrap(panelView).onClose?()

        XCTAssertNil(window.sidePanel.shown)
        XCTAssertNil(panelView)
        XCTAssertEqual(window.contentFrameRect().width, fullWidth, "the content takes the room back")

        await call("open", gesture(thisWindow))
        window.tabDidRequestClose(try XCTUnwrap(panelView?.engine))
        XCTAssertNil(window.sidePanel.shown, "window.close() in the panel closes it")
    }

    func testTheHeaderIconLeavesVoiceOverToTheExtensionsName() async throws {
        await call("open", gesture(thisWindow))
        let icon = try XCTUnwrap(panelView?.subviews.flatMap(\.subviews).compactMap { $0 as? NSImageView }.first)
        XCTAssertFalse(icon.isAccessibilityElement())
    }

    func testOpeningAnotherExtensionsPanelReplacesIt() async throws {
        let otherId = try await install("Other")
        await call("open", gesture(thisWindow))

        let (_, error) = await call("open", gesture(thisWindow), from: otherId)

        XCTAssertNil(error)
        XCTAssertEqual(window.sidePanel.shown, .init(extensionId: otherId, tabId: nil))
        XCTAssertEqual(window.window?.contentView?.subviews.filter { $0 is SidePanelView }.count, 1, "one panel per window")
    }

    // MARK: - Following the active tab

    func testTheExtensionWidePanelStaysAcrossTabSwitches() async throws {
        await call("open", gesture(thisWindow))
        let loaded = await panelLoads("panel")
        XCTAssertTrue(loaded)
        let webView = window.sidePanel.webView

        window.activateTabStateFirst(id: second)

        XCTAssertEqual(window.tabManager.activeOpenTabId, second)
        XCTAssertTrue(window.sidePanel.webView === webView, "the same page, not reloaded")
    }

    func testATabSpecificPanelShowsOnlyInItsTabAndComesBack() async throws {
        await call("setOptions", ["enabled": false])
        await call("setOptions", try tab(first).merging(["path": "tab.html"]) { $1 })
        await call("open", gesture(try tab(first)))
        let loaded = await panelLoads("tab")
        XCTAssertTrue(loaded)
        XCTAssertEqual(window.sidePanel.shown, .init(extensionId: extensionId, tabId: first))

        window.activateTabStateFirst(id: second)
        XCTAssertNil(window.sidePanel.shown, "no extension-wide panel is open")
        XCTAssertNil(window.sidePanel.webView, "a hidden panel's page is released")

        window.activateTabStateFirst(id: first)
        XCTAssertEqual(window.sidePanel.shown, .init(extensionId: extensionId, tabId: first))
        let reloaded = await panelLoads("tab")
        XCTAssertTrue(reloaded)
    }

    func testTabsWithTheirOwnOptionsShowTheirOwnPanel() async throws {
        await call("setOptions", try tab(second).merging(["path": "other.html"]) { $1 })
        await call("open", gesture(thisWindow))

        window.activateTabStateFirst(id: second)
        XCTAssertEqual(window.sidePanel.shown, .init(extensionId: extensionId, tabId: second))
        let loaded = await panelLoads("other")
        XCTAssertTrue(loaded)

        window.activateTabStateFirst(id: first)
        XCTAssertEqual(window.sidePanel.shown, .init(extensionId: extensionId, tabId: nil), "tabs without options show the extension-wide panel")
    }

    func testADisabledTabStillShowsTheExtensionWidePanelButCannotOpenIts() async throws {
        await call("setOptions", try tab(second).merging(["enabled": false]) { $1 })
        await call("open", gesture(thisWindow))

        window.activateTabStateFirst(id: second)
        XCTAssertEqual(window.sidePanel.shown, .init(extensionId: extensionId, tabId: nil), "as Chrome's side panel UI does")
        let (_, error) = await call("open", gesture(try tab(second, webKitId: 9)))
        XCTAssertEqual(error, "No active side panel for tabId: 9")
    }

    // MARK: - Options

    func testSetOptionsNavigatesTheShownPanelOrClosesIt() async throws {
        await call("open", gesture(thisWindow))
        let loaded = await panelLoads("panel")
        XCTAssertTrue(loaded)
        let webView = window.sidePanel.webView

        await call("setOptions", ["path": "other.html"])
        let navigated = await panelLoads("other")
        XCTAssertTrue(navigated)
        XCTAssertTrue(window.sidePanel.webView === webView, "a new path loads in place")

        await call("setOptions", ["enabled": false])
        XCTAssertNil(window.sidePanel.shown)
        let (_, error) = await call("open", gesture(thisWindow))
        XCTAssertEqual(error, "No active side panel for windowId: 1")
    }

    func testGetOptionsFallsBackFromTheTabToTheExtensionToTheManifest() async throws {
        let manifest = await call("getOptions").result as? [String: Any]
        XCTAssertEqual(manifest?["path"] as? String, "panel.html")
        XCTAssertEqual(manifest?["enabled"] as? Bool, true)

        await call("setOptions", ["path": "other.html"])
        await call("setOptions", try tab(first, webKitId: 4).merging(["enabled": false]) { $1 })

        let global = await call("getOptions", try tab(second)).result as? [String: Any]
        XCTAssertEqual(global?["path"] as? String, "other.html")
        XCTAssertNil(global?["tabId"])
        let own = await call("getOptions", try tab(first, webKitId: 4)).result as? [String: Any]
        XCTAssertEqual(own?["enabled"] as? Bool, false)
        XCTAssertNil(own?["path"], "tab options never inherit a path")
        XCTAssertEqual(own?["tabId"] as? Int, 4)
    }

    func testOptionsEndWithTheExtension() async throws {
        await call("setOptions", ["enabled": false])
        await call("open", gesture(thisWindow))
        await registry.disable(extensionId: extensionId)
        try await registry.enable(extensionId: extensionId)

        let options = await call("getOptions").result as? [String: Any]
        XCTAssertEqual(options?["enabled"] as? Bool, true, "Chrome keeps options for the session only")
    }

    // MARK: - open and close

    func testOpenNeedsAUserGesture() async throws {
        let (_, refused) = await call("open", thisWindow)
        XCTAssertEqual(refused, "`sidePanel.open()` may only be called in response to a user gesture.")

        registry.noteUserGesture(extensionId: extensionId)
        let (_, error) = await call("open", thisWindow)
        XCTAssertNil(error, "right after a toolbar click, command or menu item")
    }

    func testOpenAndCloseReportChromesErrors() async throws {
        var unknownTab = try tab(first, webKitId: 5)
        unknownTab["tab"] = nil

        let missing = await call("open", gesture([:])).error
        XCTAssertEqual(missing, "At least one of `tabId` and `windowId` must be provided")
        let noTab = await call("close", unknownTab).error
        XCTAssertEqual(noTab, "No tab with id: 5.")
        let noWindow = await call("open", gesture(["windowId": 3, "windowPosition": -1])).error
        XCTAssertEqual(noWindow, "No window with id: 3.")
        let notTabSpecific = await call("close", try tab(first, webKitId: 5)).error
        XCTAssertEqual(notTabSpecific, "No active tab-specific side panel for tabId: 5")
        let notOpen = await call("close", thisWindow).error
        XCTAssertNil(notOpen, "closing a closed panel is a no-op")
    }

    func testCloseClosesOnlyTheExtensionsOwnPanel() async throws {
        let otherId = try await install("Other")
        await call("open", gesture(thisWindow), from: otherId)

        await call("close", thisWindow)
        XCTAssertEqual(window.sidePanel.shown?.extensionId, otherId)

        await call("close", thisWindow, from: otherId)
        XCTAssertNil(window.sidePanel.shown)
    }

    func testTheToolbarActionTogglesThePanelWhenAsked() async throws {
        let toggle = try XCTUnwrap(registry.toggleSidePanelOnActionClick)
        XCTAssertFalse(toggle(extensionId, window), "without openPanelOnActionClick the click goes to the popup or onClicked")

        await call("setPanelBehavior", ["openPanelOnActionClick": true])
        XCTAssertTrue(toggle(extensionId, window))
        XCTAssertEqual(window.sidePanel.shown, .init(extensionId: extensionId, tabId: nil))
        XCTAssertFalse(registry.hasRecentUserGesture(extensionId: extensionId), "Chrome grants no gesture for this click")

        XCTAssertTrue(toggle(extensionId, window))
        XCTAssertNil(window.sidePanel.shown)
        UserDefaults.lilo.removeObject(forKey: "sidePanel.\(registry.profileId).\(extensionId!)")
    }

    func testTheActionShortcutTogglesThePanelAsTheClickDoes() async throws {
        let dir = tempDir.appendingPathComponent("Shortcut")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        try #"""
        {"manifest_version":3,"name":"Shortcut","version":"1.0","permissions":["sidePanel"],"side_panel":{"default_path":"panel.html"},
         "action":{},"commands":{"_execute_action":{"suggested_key":{"mac":"Command+Shift+Y"}}}}
        """#.write(to: dir.appendingPathComponent("manifest.json"), atomically: true, encoding: .utf8)
        try "<title>panel</title>".write(to: dir.appendingPathComponent("panel.html"), atomically: true, encoding: .utf8)
        try await registry.load(from: dir)
        let id = try XCTUnwrap(registry.loadedExtensions.map(\.id).first { $0 != extensionId })
        await call("setPanelBehavior", ["openPanelOnActionClick": true], from: id)
        let shortcut = try XCTUnwrap(NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: [.command, .shift], timestamp: 0, windowNumber: 0, context: nil,
            characters: "y", charactersIgnoringModifiers: "y", isARepeat: false, keyCode: 16
        ))

        XCTAssertTrue(registry.handleExtensionKeyDown(shortcut))
        XCTAssertEqual(window.sidePanel.shown, .init(extensionId: id, tabId: nil))
        XCTAssertTrue(registry.handleExtensionKeyDown(shortcut))
        XCTAssertNil(window.sidePanel.shown)
        UserDefaults.lilo.removeObject(forKey: "sidePanel.\(registry.profileId).\(id)")
    }

    // MARK: - Private spaces

    func testAPanelHidesInAPrivateSpaceUnlessTheExtensionIsAllowedThere() async throws {
        let normalWindow = thisWindow
        let normalSpace = try XCTUnwrap(window.tabManager.currentSpaceId)
        await call("open", gesture(normalWindow))
        XCTAssertEqual(window.sidePanel.shown, .init(extensionId: extensionId, tabId: nil))
        let privateSpace = try browserContext.context.spaceManager!.createSpace(name: "Private", profileId: registry.profileId, isPrivate: true)

        window.switchToSpace(privateSpace.id)
        window.createTabStateFirst(url: URL(string: "about:blank"))
        XCTAssertNil(window.sidePanel.shown, "an extension without private access shows no panel there")
        XCTAssertNil(window.sidePanel.webView)
        let refused = await call("open", gesture(normalWindow)).error
        XCTAssertEqual(refused, "No browser window for windowId: 1", "its window is a background space")

        window.switchToSpace(normalSpace)
        XCTAssertEqual(window.sidePanel.shown, .init(extensionId: extensionId, tabId: nil), "the panel stays open for its own space")

        window.switchToSpace(privateSpace.id)
        XCTAssertNil(window.sidePanel.shown)
        let settings = ExtensionUIBridgeHandler(extensionRegistryProvider: { self.registry })
        for allowed in [true, false] {
            let message = try XCTUnwrap(BridgeMessage(dictionary: [
                "action": "setExtensionPrivateAccess", "payload": ["id": extensionId as String, "allowed": allowed] as [String: Any]
            ]))
            _ = await settings.handle(message: message)
            XCTAssertEqual(window.sidePanel.shown, allowed ? SidePanelController.Entry(extensionId: extensionId, tabId: nil) : nil, "access applies at once")
        }
    }

    // MARK: - Events

    func testOpenedAndClosedReachTheExtensionWithChromesPayload() async throws {
        let pageURL = try XCTUnwrap(URL(string: "chrome-extension://\(extensionId!)/listener.html"))
        let listener = try XCTUnwrap(window.createTabStateFirst(url: pageURL)?.id)
        let listening = await pollUntil { self.window.tabManager.engineTab(for: listener)?.currentTitle == "listening" }
        XCTAssertTrue(listening)
        window.activateTabStateFirst(id: first)
        func title() -> String { window.tabManager.engineTab(for: listener)?.currentTitle ?? "" }

        await call("open", gesture(thisWindow))
        let opened = await pollUntil { title().hasPrefix("opened ") }
        XCTAssertTrue(opened)
        XCTAssertTrue(title().hasSuffix(#""path":"/panel.html"}"#), title())
        XCTAssertFalse(title().contains("tabId"), "only a tab-specific panel names its tab")

        window.sidePanel.closePanel()
        let closed = await pollUntil { title().hasPrefix("closed ") }
        XCTAssertTrue(closed)
    }

    func testAWindowClosingClosesItsPanel() async throws {
        await call("open", gesture(thisWindow))
        window.sidePanel.closeAll()

        XCTAssertNil(window.sidePanel.shown)
        XCTAssertNil(window.sidePanel.webView)
    }

    // MARK: - Framed sites
    func testASiteThePanelFramesRunsTheBlobWorkersItsPolicyAllows() async throws {
        let server = try await TinyHTTPServer { _ in
            ("200 OK", ["Content-Type: text/html", "Content-Security-Policy: worker-src 'self' blob:"], Data(#"""
            <script>const w = new Worker(URL.createObjectURL(new Blob(['postMessage(1)'])));
            w.onmessage = () => parent.postMessage('worker:ok', '*'); w.onerror = () => parent.postMessage('worker:refused', '*')</script>
            """#.utf8))
        }
        let dir = tempDir.appendingPathComponent("Worker")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        try #"{"manifest_version":3,"name":"Worker","version":"1.0","permissions":["sidePanel"],"side_panel":{"default_path":"p.html"}}"#.write(to: dir.appendingPathComponent("manifest.json"), atomically: true, encoding: .utf8)
        try "addEventListener('message', (e) => { document.title = e.data; });".write(to: dir.appendingPathComponent("p.js"), atomically: true, encoding: .utf8)
        try #"<title>w</title><script src="p.js"></script><iframe src="http://127.0.0.1:\#(server.port)/"></iframe>"#.write(to: dir.appendingPathComponent("p.html"), atomically: true, encoding: .utf8)
        let before = Set(registry.loadedExtensions.map(\.id))
        try await registry.load(from: dir)
        window.sidePanel.open(try XCTUnwrap(registry.loadedExtensions.map(\.id).first { !before.contains($0) }), tabSpecific: false, in: nil)
        let ran = await pollUntil { self.window.sidePanel.webView?.title?.hasPrefix("worker:") == true }
        XCTAssertTrue(ran)
        XCTAssertEqual(window.sidePanel.webView?.title, "worker:ok", "the site's own policy, not the extension's, decides")
    }

    /// A site that sets cookies at /set and /later and serves at /page a page that opens a WebSocket to /socket and fetches
    /// /sub, recording each request's cookies.
    private final class CookieSite: @unchecked Sendable {
        private let lock = NSLock()
        private var headers: [String: String] = [:]
        private var server: TinyHTTPServer?
        private var proxy: TinyCONNECTProxy?
        /// Where the site is served: a loopback port, or `framed.test` through `proxy`, which tracking prevention treats
        /// as a real site.
        private(set) var base = ""

        /// The Set-Cookie lines of `/sub`.
        private let subCookies: [String]

        /// `proxied` serves it through a CONNECT proxy, which the profile's store must use (`proxyConfiguration`).
        /// The handlers hold the site weakly: a page left open after the test, like an offscreen document, still requests.
        init(proxied: Bool = false, subCookies: [String] = []) async throws {
            self.subCookies = subCookies
            if proxied {
                proxy = try await TinyCONNECTProxy { [weak self] _, request in self?.respond(request) ?? ("503 Service Unavailable", [], Data()) }
                base = "http://framed.test"
            } else {
                let server = try await TinyHTTPServer { [weak self] request in self?.respond(request) ?? ("503 Service Unavailable", [], Data()) }
                self.server = server
                base = "http://127.0.0.1:\(server.port)"
            }
        }

        var proxyConfiguration: ProxyConfiguration? {
            proxy.flatMap { NWEndpoint.Port(rawValue: $0.port) }.map { ProxyConfiguration(httpCONNECTProxy: .hostPort(host: "127.0.0.1", port: $0)) }
        }

        private func respond(_ request: String) -> TinyHTTPServer.Response {
            let lines = request.split(separator: "\r\n")
            let path = lines.first.map { String($0.split(separator: " ")[1]) } ?? ""
            let cookie = lines.first { $0.lowercased().hasPrefix("cookie:") }.map { String($0.dropFirst(7)) } ?? ""
            lock.withLock { headers[path] = cookie }
            switch path {
            case "/set": return ("200 OK", ["Content-Type: text/html", "Set-Cookie: plain=1; Path=/", "Set-Cookie: lax=1; SameSite=Lax; Path=/"], Data("<title>set</title>".utf8))
            case "/later": return ("200 OK", ["Content-Type: text/html", "Set-Cookie: later=1; SameSite=Strict; Path=/"], Data("<title>later</title>".utf8))
            case "/sub": return ("200 OK", ["Content-Type: text/plain"] + subCookies.map { "Set-Cookie: \($0)" }, Data("sub".utf8))
            case "/socket": return ("403 Forbidden", [], Data())
            default: return ("200 OK", ["Content-Type: text/html"], Data(#"<script>new WebSocket('ws://' + location.host + '/socket'); fetch('/sub').finally(() => parent.postMessage('framed', '*'))</script>"#.utf8))
            }
        }

        /// The cookies the last request for `path` carried, sorted; nil before one arrives.
        func cookies(_ path: String) -> String? {
            lock.withLock { headers[path] }.map { $0.split(separator: ";").map { $0.trimmingCharacters(in: .whitespaces) }.sorted().joined(separator: "; ") }
        }

        func forget() { lock.withLock { headers = [:] } }
    }

    /// An extension whose side panel page frames `site`'s page.
    private func installFramer(_ name: String, hostPermissions: String, framing site: CookieSite) async throws -> String {
        let dir = tempDir.appendingPathComponent(name)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        try #"{"manifest_version":3,"name":"\#(name)","version":"1.0","permissions":["sidePanel","offscreen"],"host_permissions":\#(hostPermissions),"side_panel":{"default_path":"framer.html"}}"#
            .write(to: dir.appendingPathComponent("manifest.json"), atomically: true, encoding: .utf8)
        try "addEventListener('message', (e) => { document.title = e.data; });".write(to: dir.appendingPathComponent("framer.js"), atomically: true, encoding: .utf8)
        try #"<title>framing</title><script src="framer.js"></script><iframe src="\#(site.base)/page"></iframe>"#
            .write(to: dir.appendingPathComponent("framer.html"), atomically: true, encoding: .utf8)
        let before = Set(registry.loadedExtensions.map(\.id))
        try await registry.load(from: dir)
        return try XCTUnwrap(registry.loadedExtensions.map(\.id).first { !before.contains($0) })
    }

    /// Loads `path` in a tab, which sets `cookies` in the profile.
    private func visit(_ path: String, on site: CookieSite, setting cookies: Set<String>) async throws {
        let tab = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "\(site.base)\(path)"))?.id)
        let loaded = await pollUntil { self.window.tabManager.tab(for: tab)?.title == String(path.dropFirst()) }
        XCTAssertTrue(loaded)
        let stored = await pollUntil { cookies.isSubset(of: Set(await self.profileCookies("127.0.0.1").map { String($0.prefix { $0 != "=" }) })) }
        XCTAssertTrue(stored, "the tab's cookies are the profile's")
    }

    /// The profile's unpartitioned cookies of `domain`, as "name=value".
    private func profileCookies(_ domain: String) async -> [String] {
        await registry.stitchSession?()?.cookies(domain: domain).map { "\($0.name)=\($0.value)" } ?? []
    }

    func testASiteThePanelFramesGetsItsSameSiteCookiesWhenTheExtensionMayAccessIt() async throws {
        let site = try await CookieSite()
        func frame(in extensionId: String) async -> [String?] {
            site.forget()
            window.sidePanel.open(extensionId, tabSpecific: false, in: nil)
            let framed = await pollUntil { self.window.sidePanel.webView?.title == "framed" }
            XCTAssertTrue(framed)
            window.sidePanel.closePanel()
            return [site.cookies("/page"), site.cookies("/sub")]
        }
        let allowed = try await installFramer("Allowed", hostPermissions: #"["<all_urls>"]"#, framing: site)
        let denied = try await installFramer("Denied", hostPermissions: "[]", framing: site)
        try await visit("/set", on: site, setting: ["plain", "lax"])
        let twin = try XCTUnwrap(HTTPCookie(properties: [
            .name: "plain", .value: "stale", .domain: "127.0.0.1", .path: "/", HTTPCookiePropertyKey("StoragePartition"): "chrome-extension://\(allowed)"
        ]))
        await WKWebsiteDataStore(forIdentifier: registry.profileId).httpCookieStore.setCookie(twin)

        let first = await frame(in: allowed)
        XCTAssertEqual(first, ["lax=1; plain=1", "lax=1; plain=1"], "the framed page and what it requests carry its Lax cookie, as in Chrome, not a stale twin in the extension's partition")
        let socket = await pollUntil { site.cookies("/socket") != nil }
        XCTAssertTrue(socket)
        XCTAssertEqual(site.cookies("/socket"), "lax=1; plain=1", "its WebSocket too")

        try await visit("/later", on: site, setting: ["later"])
        let second = await frame(in: allowed)
        XCTAssertEqual(second, ["later=1; lax=1; plain=1", "later=1; lax=1; plain=1"], "a cookie set since reaches the next load")

        let withoutAccess = await frame(in: denied)
        XCTAssertEqual(withoutAccess, ["", ""], "without host access the frame gets none of the profile's cookies")
    }

    func testUnderTrackingPreventionAFramedSiteGetsEachOfItsCookiesOnce() async throws {
        browserContext.context.engineFactory.setTrackingPrevention(true)
        defer { browserContext.context.engineFactory.setTrackingPrevention(false) }
        let site = try await CookieSite(proxied: true)
        let store = WKWebsiteDataStore(forIdentifier: registry.profileId)
        store.proxyConfigurations = [try XCTUnwrap(site.proxyConfiguration)]
        defer { store.proxyConfigurations = [] }
        let extensionId = try await installFramer("Tracked", hostPermissions: #"["<all_urls>"]"#, framing: site)
        // What a visit to /set leaves in the profile, then what Cloudflare leaves in WebKit's store after challenging the
        // frame as a third party: its cookie again, partitioned under the extension. Only WebKit reaches framed.test, through its proxy.
        var plain = ProfileCookie(name: "plain", value: "1", domain: "framed.test", path: "/"), lax = plain, clearance = plain
        (plain.flags, lax.name, lax.flags, lax.sameSite) = (UInt32(STITCH_COOKIE_HOST_ONLY), "lax", UInt32(STITCH_COOKIE_HOST_ONLY), UInt32(STITCH_SAME_SITE_LAX))
        (clearance.name, clearance.value, clearance.domain) = ("clearance", "real", ".framed.test")
        let taken = await registry.stitchSession?()?.importCookies([plain, lax, clearance])
        XCTAssertEqual(taken, 3)
        for (name, domain) in [("plain", "framed.test"), ("clearance", ".framed.test")] {
            await store.httpCookieStore.setCookie(try XCTUnwrap(HTTPCookie(properties: [
                .name: name, .value: "stale", .domain: domain, .path: "/", HTTPCookiePropertyKey("StoragePartition"): "chrome-extension://\(extensionId)"
            ])))
        }

        window.sidePanel.open(extensionId, tabSpecific: false, in: nil)
        let framed = await pollUntil { self.window.sidePanel.webView?.title == "framed" }
        XCTAssertTrue(framed)
        let socket = await pollUntil { site.cookies("/socket") != nil }
        XCTAssertTrue(socket)
        for path in ["/page", "/sub", "/socket"] {
            XCTAssertEqual(site.cookies(path), "clearance=real; lax=1; plain=1", "\(path): each cookie once, not the stale twins")
        }
    }

    func testCookiesAFramedSiteSetsAreKeptAsItsOwn() async throws {
        let server = try await TinyHTTPServer { request in
            switch request.split(separator: " ").dropFirst().first ?? "" {
            case "/rotate":
                return ("200 OK", ["Content-Type: text/plain", "Set-Cookie: session=2; SameSite=Lax; Path=/", "Set-Cookie: fresh=1; SameSite=Lax; Expires=Wed, 21 Oct 2099 07:28:00 GMT; Path=/",
                                   "Set-Cookie: chip=1; SameSite=None; Path=/; Partitioned", "Set-Cookie: planted=1; Domain=example.com; Path=/"], Data("ok".utf8))
            default:
                return ("200 OK", ["Content-Type: text/html"], Data(#"<script>fetch('/rotate').finally(() => parent.postMessage('framed', '*'))</script>"#.utf8))
            }
        }
        let dir = tempDir.appendingPathComponent("Rotate")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        try #"{"manifest_version":3,"name":"Rotate","version":"1.0","permissions":["sidePanel"],"host_permissions":["<all_urls>"],"side_panel":{"default_path":"p.html"}}"#
            .write(to: dir.appendingPathComponent("manifest.json"), atomically: true, encoding: .utf8)
        try "addEventListener('message', (e) => { document.title = e.data; });".write(to: dir.appendingPathComponent("p.js"), atomically: true, encoding: .utf8)
        try #"<title>w</title><script src="p.js"></script><iframe src="http://127.0.0.1:\#(server.port)/page"></iframe>"#
            .write(to: dir.appendingPathComponent("p.html"), atomically: true, encoding: .utf8)
        let before = Set(registry.loadedExtensions.map(\.id))
        try await registry.load(from: dir)
        let id = try XCTUnwrap(registry.loadedExtensions.map(\.id).first { !before.contains($0) })
        var session = ProfileCookie(name: "session", value: "1", domain: "127.0.0.1", path: "/")
        (session.flags, session.sameSite) = (UInt32(STITCH_COOKIE_HOST_ONLY), UInt32(STITCH_SAME_SITE_LAX))
        let taken = await registry.stitchSession?()?.importCookies([session])
        XCTAssertEqual(taken, 1)

        window.sidePanel.open(id, tabSpecific: false, in: nil)
        let framed = await pollUntil { self.window.sidePanel.webView?.title == "framed" }
        XCTAssertTrue(framed)
        var cookies: [String] = []
        let kept = await pollUntil {
            cookies = await self.profileCookies("127.0.0.1").sorted()
            return cookies.contains("fresh=1")
        }
        XCTAssertTrue(kept)
        XCTAssertEqual(cookies, ["fresh=1", "session=2"], "the renewed and the new Lax cookie, as in Chrome; not the partitioned one")
        let planted = await profileCookies("example.com")
        XCTAssertEqual(planted, [], "a response sets no cookie of a domain its host is not under")
    }

    func testAFramedSitesCookiesReachOnlyAnExtensionMayAccessTheirHost() async throws {
        let site = try await CookieSite(proxied: true)
        let store = WKWebsiteDataStore(forIdentifier: registry.profileId)
        store.proxyConfigurations = [try XCTUnwrap(site.proxyConfiguration)]
        defer { store.proxyConfigurations = [] }
        let extensionId = try await installFramer("OneHost", hostPermissions: #"["http://framed.test/*"]"#, framing: site)
        var own = ProfileCookie(name: "own", value: "1", domain: "framed.test", path: "/"), other = own
        (other.name, other.domain) = ("other", "mail.framed.test")
        let taken = await registry.stitchSession?()?.importCookies([own, other])
        XCTAssertEqual(taken, 2)

        window.sidePanel.open(extensionId, tabSpecific: false, in: nil)
        let framed = await pollUntil { self.window.sidePanel.webView?.title == "framed" }
        XCTAssertTrue(framed)
        let copies = await store.httpCookieStore.allCookies().filter { $0.properties?[HTTPCookiePropertyKey("StoragePartition")] as? String == "chrome-extension://\(extensionId)" }
        XCTAssertEqual(copies.map(\.name), ["own"], "a host of the framed site the extension may not access lends it none of its cookies")
    }

    func testOnlyALoopbackFramedSiteSetsASecureCookieOverHTTP() async throws {
        let setting = ["secure=1; Secure; Path=/", "plain=1; Path=/"]
        let loopback = try await CookieSite(subCookies: setting), proxied = try await CookieSite(proxied: true, subCookies: setting)
        let store = WKWebsiteDataStore(forIdentifier: registry.profileId)
        store.proxyConfigurations = [try XCTUnwrap(proxied.proxyConfiguration)]
        defer { store.proxyConfigurations = [] }
        for (site, domain, expected) in [(loopback, "127.0.0.1", ["plain=1", "secure=1"]), (proxied, "framed.test", ["plain=1"])] {
            let extensionId = try await installFramer("Framer \(domain)", hostPermissions: #"["<all_urls>"]"#, framing: site)
            window.sidePanel.open(extensionId, tabSpecific: false, in: nil)
            var cookies: [String] = []
            let kept = await pollUntil {
                cookies = await self.profileCookies(domain).sorted()
                return cookies.contains("plain=1")
            }
            XCTAssertTrue(kept)
            XCTAssertEqual(cookies, expected, "an http response sets a Secure cookie only from a loopback host, as in Chrome")
            window.sidePanel.closePanel()
        }
    }

    func testCookiesAnEarlierLiloKeptInWebKitMoveToTheProfile() async throws {
        let store = WKWebsiteDataStore(forIdentifier: registry.profileId).httpCookieStore
        for (name, value) in [("login", "old"), ("other", "1")] {
            await store.setCookie(try XCTUnwrap(HTTPCookie(properties: [
                .name: name, .value: value, .domain: "kept.example.com", .path: "/", .expires: Date(timeIntervalSinceNow: 86_400),
                HTTPCookiePropertyKey("Created"): Date(timeIntervalSinceNow: -3_600).timeIntervalSinceReferenceDate
            ])))
        }
        var renewed = ProfileCookie(name: "login", value: "new", domain: "kept.example.com", path: "/")
        renewed.flags = UInt32(STITCH_COOKIE_HOST_ONLY)
        let taken = await registry.stitchSession?()?.importCookies([renewed])
        XCTAssertEqual(taken, 1)
        UserDefaults.lilo.removeObject(forKey: ExtensionFrameCookies.identifier(for: registry.profileId) + "-mirror-removed")

        registry.frameCookies.removeLeftovers()
        let gone = await pollUntil { await !store.allCookies().contains { $0.domain == "kept.example.com" } }
        XCTAssertTrue(gone, "WebKit's store keeps no copy nothing would update")
        let cookies = await profileCookies("kept.example.com").sorted()
        XCTAssertEqual(cookies, ["login=new", "other=1"], "the profile takes the logins, and keeps one renewed since")
    }

    func testCookiesAnEarlierLiloKeptInWebKitGoEvenWhenTheProfileHasNewerOnes() async throws {
        let store = WKWebsiteDataStore(forIdentifier: registry.profileId).httpCookieStore
        // A whole second, as WebKit keeps them; the profile renewed one half a second later, the other an hour later.
        let created = (Date().timeIntervalSince1970 - 7_200).rounded(.down)
        var renewed: [ProfileCookie] = []
        for (name, later) in [("login", 0.5), ("other", 3_600)] {
            await store.setCookie(try XCTUnwrap(HTTPCookie(properties: [
                .name: name, .value: "old", .domain: "kept.example.com", .path: "/", .expires: Date(timeIntervalSinceNow: 86_400),
                HTTPCookiePropertyKey("Created"): created - Date.timeIntervalBetween1970AndReferenceDate
            ])))
            var cookie = ProfileCookie(name: name, value: "new", domain: "kept.example.com", path: "/")
            (cookie.flags, cookie.created) = (UInt32(STITCH_COOKIE_HOST_ONLY), created + later)
            renewed.append(cookie)
        }
        let taken = await registry.stitchSession?()?.importCookies(renewed)
        XCTAssertEqual(taken, 2)
        UserDefaults.lilo.removeObject(forKey: ExtensionFrameCookies.identifier(for: registry.profileId) + "-mirror-removed")

        registry.frameCookies.removeLeftovers()
        let gone = await pollUntil { await !store.allCookies().contains { $0.domain == "kept.example.com" } }
        XCTAssertTrue(gone, "WebKit's store keeps no copy, though the profile took none of them")
        let cookies = await profileCookies("kept.example.com").sorted()
        XCTAssertEqual(cookies, ["login=new", "other=new"], "a cookie renewed since, even within the same second, is kept")
    }

    func testAnOffscreenDocumentsFrameGetsItsSiteCookies() async throws {
        let site = try await CookieSite()
        let extensionId = try await installFramer("Offscreen", hostPermissions: #"["<all_urls>"]"#, framing: site)
        try await visit("/set", on: site, setting: ["plain", "lax"])

        _ = await router.route(namespace: "offscreen", method: "createDocument", params: ["url": "framer.html"], extensionId: extensionId, fromWorker: true, registry: registry)
        let framed = await pollUntil { site.cookies("/sub") != nil }
        XCTAssertTrue(framed)
        XCTAssertEqual(site.cookies("/page"), "lax=1; plain=1")
        XCTAssertEqual(site.cookies("/sub"), "lax=1; plain=1")
    }

}
