import AppKit
import WebKit
import os
import XCTest
@testable import Lilo

/// An extension page loads in its extension's configuration however its tab reaches it: tab
/// creation, `tabs.create`, reactivation after a discard, its extension loading late, the address
/// bar or `tabs.update`.
@MainActor
final class ExtensionPageTabTests: XCTestCase {
    private var browserContext: TemporaryBrowserContext!
    private var tempDir: URL!

    override func setUp() async throws {
        try await super.setUp()
        browserContext = try await TemporaryBrowserContext()
        tempDir = FileManager.default.temporaryDirectory.appendingPathComponent("extension-page-tab-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
    }

    override func tearDown() {
        browserContext.tearDown()
        browserContext = nil
        try? FileManager.default.removeItem(at: tempDir)
        super.tearDown()
    }

    /// A window showing an extension's page in its active tab, plus a blank tab to leave it for.
    private func openExtensionPage(permissions: [String] = [], hostPermissions: [String] = []) async throws -> (window: MainWindowController, registry: ProfileExtensionRegistry, extensionId: String, pageURL: URL, tabId: UUID, otherId: UUID) {
        let context = browserContext.context
        let profileId = try context.profileManager!.createProfile(name: "P").id
        let space = try context.spaceManager!.createSpace(name: "S", profileId: profileId)
        // Installed before a window shows the profile: its restore sweeps folders no record names.
        let registry = try context.profileContexts.context(for: profileId).extensions
        let extDir = try createMinimalExtension(named: "vault", in: tempDir)
        let manifest: [String: Any] = ["manifest_version": 3, "name": "Test", "version": "1.0", "permissions": permissions, "host_permissions": hostPermissions]
        try JSONSerialization.data(withJSONObject: manifest).write(to: extDir.appendingPathComponent("manifest.json"))
        try "<title>Vault</title>".write(to: extDir.appendingPathComponent("page.html"), atomically: true, encoding: .utf8)
        try await registry.load(from: extDir)
        let extensionId = try XCTUnwrap(registry.loadedExtensions.first?.id)
        let pageURL = try XCTUnwrap(URL(string: "chrome-extension://\(extensionId)/page.html"))

        let window = makeTestWindow(context, showing: space.id)

        window.createTabStateFirst(url: pageURL)
        let tabId = try XCTUnwrap(window.tabManager.activeTabId)
        let loaded = await pollUntil { window.tabManager.engineTab(for: tabId)?.currentTitle == "Vault" }
        XCTAssertTrue(loaded, "the extension page loads when first opened")
        let other = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "about:blank")))
        context.browserState.displayedTabIds = [other.id]
        return (window, registry, extensionId, pageURL, tabId, other.id)
    }

    func testExtensionPageGetsTheFeatureFlagsTabsGet() async throws {
        let engineFactory = browserContext.context.engineFactory
        engineFactory.setFullRefreshRate(false)
        defer { engineFactory.setFullRefreshRate(true) }
        let (window, _, _, _, tabId, _) = try await openExtensionPage()
        let page = try XCTUnwrap(window.tabManager.engineTab(for: tabId)?.view as? WKWebView)
        let idle = try await page.evaluateJavaScript("typeof requestIdleCallback") as? String
        XCTAssertEqual(idle, "function", "Lilo's defaults reach extension pages")

        let features = (WKPreferences.self as AnyObject).perform(NSSelectorFromString("_experimentalFeatures"))?.takeUnretainedValue() as? [NSObject]
        let near60FPS = try XCTUnwrap(features?.first { $0.value(forKey: "key") as? String == WKFeatureFlags.near60FPSKey })
        let preferences = page.configuration.preferences
        let isEnabled = NSSelectorFromString("_isEnabledForFeature:")
        typealias IsEnabled = @convention(c) (NSObject, Selector, AnyObject) -> ObjCBool
        XCTAssertTrue(unsafeBitCast(preferences.method(for: isEnabled), to: IsEnabled.self)(preferences, isEnabled, near60FPS).boolValue,
                      "the refresh rate setting reaches extension pages")
    }

    func testDiscardedExtensionPageReloadsWhenReactivated() async throws {
        let (window, _, _, pageURL, tabId, _) = try await openExtensionPage()
        window.tabManager.discardEngines([tabId])
        XCTAssertNil(window.tabManager.engineTab(for: tabId))

        window.activateTabStateFirst(id: tabId)

        let reloaded = await pollUntil { window.tabManager.engineTab(for: tabId)?.currentTitle == "Vault" }
        XCTAssertTrue(reloaded, "a discarded extension page reloads in its extension's configuration")
        XCTAssertEqual(window.tabManager.engineTab(for: tabId)?.currentURL, pageURL, "the extension host is its id")
    }

    func testExtensionPageShownBeforeItsExtensionLoadsReloadsOnceItDoes() async throws {
        let (window, registry, extensionId, _, tabId, _) = try await openExtensionPage()
        await registry.disable(extensionId: extensionId)
        window.tabManager.discardEngines([tabId])
        window.activateTabStateFirst(id: tabId)
        XCTAssertNotNil(window.tabManager.engineTab(for: tabId), "the tab gets an engine before its extension is back")

        try await registry.enable(extensionId: extensionId)

        let reloaded = await pollUntil { window.tabManager.engineTab(for: tabId)?.currentTitle == "Vault" }
        XCTAssertTrue(reloaded, "the page reloads once its extension loads")
    }

    func testTypingAnExtensionPageURLLoadsIt() async throws {
        let (window, _, _, pageURL, _, _) = try await openExtensionPage()
        let handler = TabBridgeHandler(tabManager: window.tabManager, windowController: window, stateCommandHandler: window.applyBrowserCommand)
        let message = try XCTUnwrap(BridgeMessage(dictionary: ["action": "navigate", "payload": ["url": pageURL.absoluteString]]))

        _ = await handler.handle(message: message)

        let tabId = try XCTUnwrap(window.tabManager.activeTabId)
        let loaded = await pollUntil { window.tabManager.engineTab(for: tabId)?.currentTitle == "Vault" }
        XCTAssertTrue(loaded, "a typed extension page URL loads")
    }

    func testExtensionNavigatingAWebTabToItsPageLoadsIt() async throws {
        let (window, registry, extensionId, pageURL, _, otherId) = try await openExtensionPage()
        let adapter = try XCTUnwrap(window.tabManager.tabAdapter(for: otherId))
        let context = try XCTUnwrap(registry.context(for: extensionId))

        adapter.loadURL(pageURL, for: context) { _ in }

        let loaded = await pollUntil { window.tabManager.engineTab(for: otherId)?.currentTitle == "Vault" }
        XCTAssertTrue(loaded, "tabs.update to an extension page loads it in the web tab")
    }

    func testTabsCreateFromAnExtensionPageLoadsItsPage() async throws {
        let (window, _, _, pageURL, tabId, _) = try await openExtensionPage()
        let page = try XCTUnwrap(window.tabManager.engineTab(for: tabId)?.view as? WKWebView)
        let tabsBefore = Set(window.tabManager.openTabs.map(\.id))

        _ = try? await page.callAsyncJavaScript("await chrome.tabs.create({ url: 'page.html' })", contentWorld: .page)

        let opened = await pollUntil {
            window.tabManager.openTabs.contains { !tabsBefore.contains($0.id) && window.tabManager.engineTab(for: $0.id)?.currentTitle == "Vault" }
        }
        XCTAssertTrue(opened, "chrome.tabs.create opens the extension page in its extension's configuration")
        XCTAssertTrue(window.tabManager.openTabs.contains { $0.url == pageURL && !tabsBefore.contains($0.id) })
    }

    func testAnExtensionActivatesThenClosesATab() async throws {
        let (window, registry, extensionId, _, tabId, otherId) = try await openExtensionPage()
        let context = try XCTUnwrap(registry.context(for: extensionId))
        let adapter = try XCTUnwrap(window.tabManager.tabAdapter(for: tabId))
        XCTAssertEqual(window.tabManager.activeTabId, otherId)

        var activateError: Error?
        adapter.activate(for: context) { activateError = $0 }
        XCTAssertNil(activateError)
        XCTAssertEqual(window.tabManager.activeTabId, tabId)

        var closeError: Error?
        adapter.close(for: context) { closeError = $0 }
        XCTAssertNil(closeError)
        let closed = await pollUntil { window.tabManager.tab(for: tabId) == nil }
        XCTAssertTrue(closed, "tabs.remove closes the tab in the window that holds it")
    }

    func testAnExtensionRemovingAPinnedTabTakesItOutOfTheSidebar() async throws {
        let (window, registry, extensionId, _, _, otherId) = try await openExtensionPage()
        let context = try XCTUnwrap(registry.context(for: extensionId))
        let spaceId = try XCTUnwrap(window.tabManager.currentSpaceId)
        try window.applyBrowserCommand(.setPinned(spaceId: spaceId, tabId: otherId, isPinned: true))
        let adapter = try XCTUnwrap(window.tabManager.tabAdapter(for: otherId))

        var closeError: Error?
        adapter.close(for: context) { closeError = $0 }
        XCTAssertNil(closeError)
        let removed = await pollUntil { window.tabManager.tab(for: otherId) == nil }
        XCTAssertTrue(removed, "tabs.remove on a pinned tab leaves no pinned placeholder behind")
    }

    func testAWindowsCreatePopupIsListedAmongTheExtensionViews() async throws {
        let (_, registry, extensionId, pageURL, _, _) = try await openExtensionPage()
        let context = try XCTUnwrap(registry.context(for: extensionId))
        let panel = try XCTUnwrap(registry.delegate.presentExtensionPanel(
            url: pageURL, type: .popup, isPrivate: false, for: context, controller: registry.controller, size: NSSize(width: 360, height: 600)
        ))
        defer { panel.nsWindow?.close() }
        let router = browserContext.context.engineFactory.gapRouter

        let shown = await pollUntil { (registry.delegate.extensionViews(of: context).first?.url) == pageURL }
        let (views, error) = await router.route(
            namespace: "runtime", method: "extensionViews", params: [:], extensionId: extensionId, fromWorker: true, registry: registry
        )

        XCTAssertTrue(shown)
        XCTAssertNil(error)
        XCTAssertEqual(views as? [[String: String]], [["contextType": "TAB", "url": pageURL.absoluteString]])
    }

    func testClientPagesNameThePageInATabAndTheOneInAWindowTheExtensionOpenedOnceEach() async throws {
        let (_, registry, extensionId, pageURL, _, _) = try await openExtensionPage()
        let context = try XCTUnwrap(registry.context(for: extensionId))
        let panel = try XCTUnwrap(registry.delegate.presentExtensionPanel(
            url: pageURL, type: .popup, isPrivate: false, for: context, controller: registry.controller, size: NSSize(width: 360, height: 600)
        ))
        defer { panel.nsWindow?.close() }
        let router = browserContext.context.engineFactory.gapRouter

        let shown = await pollUntil { (registry.delegate.extensionViews(of: context).first?.url) == pageURL }
        let (pages, error) = await router.route(
            namespace: "runtime", method: "clientPages", params: [:], extensionId: extensionId, fromWorker: true, registry: registry
        )

        XCTAssertTrue(shown)
        XCTAssertNil(error)
        XCTAssertEqual(pages as? [String], [pageURL.absoluteString, pageURL.absoluteString], "the window's page, then the tab's")
    }

    /// Saladict's startup measure: a normal window and a panel, created then removed, are windows of their own.
    func testANormalWindowsCreateOpensItsOwnWindowAndRemovingItLeavesTheUsersOne() async throws {
        let (window, _, _, _, tabId, _) = try await openExtensionPage()
        let page = try XCTUnwrap(window.tabManager.engineTab(for: tabId)?.view as? WKWebView)
        let spaceId = try XCTUnwrap(window.tabManager.currentSpaceId)
        let tabsBefore = window.tabManager.openTabs.map(\.id)
        let browserWindows = browserContext.context.windows.windows.count
        let windowsBefore = Set(NSApp.windows.map(ObjectIdentifier.init))

        let created = try await page.callAsyncJavaScript("""
            const current = await chrome.windows.getCurrent();
            const t = await chrome.windows.create({ state: 'maximized' });
            const n = await chrome.windows.create({ state: 'maximized', type: 'panel' });
            await chrome.windows.update(current.id, { focused: true });
            const [got, gotPanel] = await Promise.all([chrome.windows.get(t.id, { populate: true }), chrome.windows.get(n.id)]);
            await chrome.windows.remove(t.id);
            await chrome.windows.remove(n.id);
            const after = (await chrome.windows.getAll()).map(({ id }) => id);
            return JSON.stringify({ ids: [current.id, t.id, n.id, got.id, gotPanel.id], type: got.type, tabs: got.tabs.length, after });
            """, contentWorld: .page) as? String
        let reply = try XCTUnwrap(created.flatMap { try JSONSerialization.jsonObject(with: Data($0.utf8)) as? [String: Any] })
        let ids = try XCTUnwrap(reply["ids"] as? [Int])

        XCTAssertEqual(Set(ids.prefix(3)).count, 3, "each created window has a new id")
        XCTAssertEqual(Array(ids.suffix(2)), [ids[1], ids[2]])
        XCTAssertEqual(reply["type"] as? String, "normal")
        XCTAssertEqual(reply["tabs"] as? Int, 1, "the window holds the one tab it opened")
        XCTAssertEqual(reply["after"] as? [Int], [ids[0]], "only the user's window is left")
        XCTAssertEqual(browserContext.context.windows.windows.count, browserWindows)
        XCTAssertTrue(browserContext.context.windows.windows.contains { $0 === window }, "the user's window stays open")
        XCTAssertEqual(window.tabManager.currentSpaceId, spaceId)
        XCTAssertEqual(window.tabManager.openTabs.map(\.id), tabsBefore, "the user's tabs are untouched")
        // Only the windows this test opened: an earlier test class in the same process may leave its own.
        let panelsClosed = await pollUntil {
            !NSApp.windows.contains { !windowsBefore.contains(ObjectIdentifier($0)) && $0.isVisible && $0.contentView is WKWebView }
        }
        XCTAssertTrue(panelsClosed, "the created windows are gone")
    }

    /// With "Prefer a single window" on, a normal window opens as tabs of the current one, and removing it closes those tabs only.
    func testASingleWindowWindowsCreateRemovesOnlyTheTabsItOpened() async throws {
        let (window, _, _, _, tabId, _) = try await openExtensionPage()
        window.context.settingsStore!.set("singleWindow", value: "true")
        let page = try XCTUnwrap(window.tabManager.engineTab(for: tabId)?.view as? WKWebView)
        let tabsBefore = window.tabManager.openTabs.map(\.id)

        let created = try await page.callAsyncJavaScript("""
            const current = await chrome.windows.getCurrent();
            const t = await chrome.windows.create({});
            await chrome.windows.remove(t.id);
            const again = await chrome.windows.remove(t.id).then(() => 'removed', () => 'failed');
            return JSON.stringify([current.id === t.id, again]);
            """, contentWorld: .page) as? String

        XCTAssertEqual(created, "[true,\"failed\"]", "a second remove has no tab left to close, and never closes the window")
        let closed = await pollUntil { window.tabManager.openTabs.map(\.id) == tabsBefore }
        XCTAssertTrue(closed, "the tab the window opened closes, the user's stay")
        XCTAssertTrue(browserContext.context.windows.windows.contains { $0 === window }, "the user's window stays open")
    }

    func testAWindowsCreatePopupLoadsAWebPageInItsTab() async throws {
        let server = try await TinyHTTPServer(index: "<title>Sign in</title>")
        let pageURL = "http://127.0.0.1:\(server.port)/"
        let (window, _, _, _, tabId, _) = try await openExtensionPage(permissions: ["tabs"], hostPermissions: ["<all_urls>"])
        let page = try XCTUnwrap(window.tabManager.engineTab(for: tabId)?.view as? WKWebView)
        let before = Set(NSApp.windows.map(ObjectIdentifier.init))

        let created = try await page.callAsyncJavaScript("""
            const { id } = await chrome.windows.create({ type: 'popup', focused: true, url, width: 626, height: 702 });
            await chrome.windows.update(id, { top: 40, left: 60 });
            await chrome.windows.update(id, { focused: true });
            const { type } = await chrome.windows.get(id);
            const blank = await chrome.windows.create({ type: 'popup', focused: false });
            return JSON.stringify({ id, type, blank: [blank.type, blank.tabs.length] });
            """, arguments: ["url": pageURL], contentWorld: .page) as? String
        let popups = NSApp.windows.filter { !before.contains(ObjectIdentifier($0)) && $0.contentView is StitchTabView }
        defer { popups.forEach { $0.close() } }
        let reply = try XCTUnwrap(created.flatMap { try JSONSerialization.jsonObject(with: Data($0.utf8)) as? [String: Any] })
        let id = try XCTUnwrap(reply["id"] as? Int)

        XCTAssertEqual(reply["type"] as? String, "popup")
        XCTAssertEqual(reply["blank"] as? [AnyHashable], ["popup", 1], "a popup without a url holds a blank tab")
        XCTAssertEqual(popups.count, 2)
        let loaded = await pollUntil { popups.contains { ($0.contentView as? StitchTabView)?.title == "Sign in" } }
        XCTAssertTrue(loaded, "the popup window loads the page it was created with, on Stitch")
        let tabURL = try await page.callAsyncJavaScript(
            "return (await chrome.windows.get(id, { populate: true })).tabs.map((tab) => tab.url)",
            arguments: ["id": id], contentWorld: .page
        ) as? [String]
        XCTAssertEqual(tabURL, [pageURL])
    }

    /// A space whose browser window shows another one is still a window of its own: `tabs.create` into it opens there.
    func testTabsCreateOpensInTheRequestedWindowOfASpaceBehind() async throws {
        let (window, _, _, pageURL, tabId, _) = try await openExtensionPage()
        let page = try XCTUnwrap(window.tabManager.engineTab(for: tabId)?.view as? WKWebView)
        let shownId = try XCTUnwrap(window.tabManager.currentSpaceId)
        let behind = try browserContext.context.spaceManager!.createSpace(name: "T", profileId: try XCTUnwrap(window.profileContext?.profileId))
        window.switchToSpace(behind.id)
        window.switchToSpace(shownId)

        _ = try await page.callAsyncJavaScript("""
            const own = (await chrome.tabs.getCurrent()).windowId;
            const other = (await chrome.windows.getAll()).find(({ id }) => id !== own);
            await chrome.tabs.create({ windowId: other.id, url: 'page.html#behind', active: false });
            """, contentWorld: .page)

        let created = URL(string: pageURL.absoluteString + "#behind")
        XCTAssertTrue(window.tabManager.tabs(forSpace: behind.id).contains { $0.url == created }, "the tab opens in the window asked for")
        XCTAssertFalse(window.tabManager.tabs(forSpace: shownId).contains { $0.url == created })
        XCTAssertEqual(window.tabManager.currentSpaceId, shownId, "a tab opened in the background leaves the shown space on screen")
    }

    /// A space's browser window may since show a private space: an extension not allowed there never opens a tab in it.
    func testTabsCreateNeverOpensInAPrivateSpaceForAnExtensionNotAllowedThere() async throws {
        let (window, _, _, pageURL, tabId, _) = try await openExtensionPage()
        let page = try XCTUnwrap(window.tabManager.engineTab(for: tabId)?.view as? WKWebView)
        let spaceId = try XCTUnwrap(window.tabManager.currentSpaceId)
        window.newPrivateSpace(nil)
        let privateId = try XCTUnwrap(window.tabManager.currentSpaceId)

        _ = try await page.callAsyncJavaScript("await chrome.tabs.create({ url: 'page.html#opened' })", contentWorld: .page)

        let created = URL(string: pageURL.absoluteString + "#opened")
        XCTAssertFalse(window.tabManager.tabs(forSpace: privateId).contains { $0.url == created }, "no tab in the private space")
        XCTAssertTrue(window.tabManager.tabs(forSpace: spaceId).contains { $0.url == created }, "the tab opens in the page's space")
        XCTAssertEqual(window.tabManager.currentSpaceId, privateId, "the user stays in the private space")
    }

    /// As in Chrome, a new tab shows a newtab override's page, but stays blank in a private space.
    func testANewTabOverrideStaysOutOfPrivateSpaces() async throws {
        let context = browserContext.context
        let profileId = try context.profileManager!.createProfile(name: "P").id
        let space = try context.spaceManager!.createSpace(name: "S", profileId: profileId)
        let registry = try context.profileContexts.context(for: profileId).extensions
        let extDir = try createMinimalExtension(named: "newtab", in: tempDir)
        let manifest: [String: Any] = ["manifest_version": 3, "name": "Test", "version": "1.0", "chrome_url_overrides": ["newtab": "page.html"]]
        try JSONSerialization.data(withJSONObject: manifest).write(to: extDir.appendingPathComponent("manifest.json"))
        try "<title>New</title>".write(to: extDir.appendingPathComponent("page.html"), atomically: true, encoding: .utf8)
        try await registry.load(from: extDir)
        let window = makeTestWindow(context, showing: space.id)

        window.newTab(nil)
        XCTAssertEqual(window.tabManager.activeTab?.url?.scheme, "chrome-extension")

        window.newPrivateSpace(nil)
        window.newTab(nil)
        let tab = try XCTUnwrap(window.tabManager.activeTab)
        XCTAssertNil(tab.url, "a private space's new tab stays blank")
    }

    /// `windows.create` loads a web page in the profile's store, whatever space is shown, unless it asks for `incognito`, which
    /// only an extension allowed in private spaces gets: a private window, reported as one.
    func testAWindowsCreatePopupIsPrivateOnlyWhenItAsksToBe() async throws {
        let server = try await TinyHTTPServer(index: "<title>Sign in</title>")
        let (window, registry, extensionId, _, tabId, _) = try await openExtensionPage(permissions: ["tabs"], hostPermissions: ["<all_urls>"])
        let page = try XCTUnwrap(window.tabManager.engineTab(for: tabId)?.view as? WKWebView)
        let other = makeTestWindow(browserContext.context, showing: try XCTUnwrap(window.tabManager.currentSpaceId))
        other.newPrivateSpace(nil)
        let before = Set(NSApp.windows.map(ObjectIdentifier.init))
        defer { NSApp.windows.filter { !before.contains(ObjectIdentifier($0)) && $0.contentView is StitchTabView }.forEach { $0.close() } }
        let create = { (incognito: Bool) async throws -> (incognito: Bool?, privateStore: Bool?) in
            let reply = try await page.callAsyncJavaScript(
                "return await chrome.windows.create({ type: 'popup', url, incognito }).then((w) => w.incognito, (e) => 'fails ' + e.message)",
                arguments: ["url": "http://127.0.0.1:\(server.port)/", "incognito": incognito], contentWorld: .page
            )
            let panel = registry.delegate.popupWindowAdapters.last?.activeTab?.page
            return (reply as? Bool, panel.map { $0.session.identifier.hasPrefix("ephemeral:") })
        }

        let normal = try await create(false)
        let refused = try await create(true)
        await registry.access.setPrivateAccess(extensionId: extensionId, allowed: true)
        let incognito = try await create(true)

        XCTAssertEqual(normal.incognito, false)
        XCTAssertEqual(normal.privateStore, false, "a normal window never takes the private space's store")
        XCTAssertNil(refused.incognito, "an extension not allowed in private spaces gets no private window")
        XCTAssertEqual(incognito.incognito, true)
        XCTAssertEqual(incognito.privateStore, true, "a private window keeps nothing")
    }

    func testTabsDiscardDropsABackgroundTabButNeverTheOneOnScreen() async throws {
        let (window, registry, extensionId, _, tabId, otherId) = try await openExtensionPage()
        window.setupExtensions()
        let router = browserContext.context.engineFactory.gapRouter
        func discard(_ id: UUID) async throws -> String? {
            let adapter = try XCTUnwrap(window.tabManager.tabAdapter(for: id))
            let position = try XCTUnwrap(registry.tabPosition(of: adapter, extensionId: extensionId))
            return await router.route(
                namespace: "tabs", method: "discard", params: ["tabs": [position]], extensionId: extensionId, fromWorker: true, registry: registry
            ).error
        }

        let backgroundError = try await discard(tabId)
        let onScreenError = try await discard(otherId)

        XCTAssertNil(backgroundError, "no permission is needed, as in Chrome")
        XCTAssertNil(window.tabManager.engineTab(for: tabId))
        XCTAssertNotNil(window.tabManager.tab(for: tabId), "the tab stays, without its page")
        XCTAssertNotNil(onScreenError)
        XCTAssertNotNil(window.tabManager.stitchTabs.view(for: otherId))
    }

    func testATabTheExtensionMayNotAccessHasNoURLOrTitle() async throws {
        let (window, _, _, pageURL, tabId, _) = try await openExtensionPage()
        window.setupExtensions()
        let page = try XCTUnwrap(window.tabManager.engineTab(for: tabId)?.view as? WKWebView)

        let listed = try await page.callAsyncJavaScript("""
            const queried = await chrome.tabs.query({});
            const { tabs } = await chrome.windows.getCurrent({ populate: true });
            return JSON.stringify([...queried, ...tabs].map(({ url, title }) => ({ url, title })));
            """, contentWorld: .page) as? String

        // Eye Dropper's popup parses the url of the active tab unless it is missing.
        let own = "{\"url\":\"\(pageURL.absoluteString)\",\"title\":\"Vault\"}"
        XCTAssertEqual(listed, "[\(own),{},\(own),{}]", "as in Chrome, the blank tab has neither")
    }

    /// A window of a new profile with an extension made of `files` loaded and its worker running.
    private func loadClosingExtension(_ files: [String: String]) async throws -> (window: MainWindowController, registry: ProfileExtensionRegistry, id: String) {
        let context = browserContext.context
        let profileId = try context.profileManager!.createProfile(name: "P").id
        let space = try context.spaceManager!.createSpace(name: "S", profileId: profileId)
        let registry = try context.profileContexts.context(for: profileId).extensions
        let extDir = tempDir.appendingPathComponent("closing")
        try FileManager.default.createDirectory(at: extDir, withIntermediateDirectories: true)
        for (name, content) in files {
            try content.write(to: extDir.appendingPathComponent(name), atomically: true, encoding: .utf8)
        }
        try await registry.load(from: extDir)
        let id = try XCTUnwrap(registry.loadedExtensions.first?.id)
        let window = makeTestWindow(context, showing: space.id)
        window.createTabStateFirst(url: URL(string: "about:blank"))
        let loaded = await registry.backgrounds.load(id)
        XCTAssertTrue(loaded)
        return (window, registry, id)
    }

    /// An action popup has no current tab, as in Chrome, where WebKit answers the active tab: Proton Pass then sized
    /// its popup to the viewport, and it collapsed. The popup's own page in a tab is that tab.
    func testAnActionPopupHasNoCurrentTabAndKeepsItsSize() async throws {
        let (window, registry) = try browserContext.makeExtensionWindow()
        let extDir = tempDir.appendingPathComponent("sized")
        try FileManager.default.createDirectory(at: extDir, withIntermediateDirectories: true)
        for (name, content) in [
            "manifest.json": #"{"manifest_version": 3, "name": "Sized", "version": "1.0", "description": "d", "action": {"default_popup": "popup.html"}}"#,
            "popup.html": "<style>html, body { margin: 0; width: var(--width, 420px); height: var(--height, 300px); }</style><script src='popup.js'></script>",
            // As Proton Pass: a page shown in a tab fills it.
            "popup.js": """
                Promise.all([browser.tabs.getCurrent(), chrome.tabs.getCurrent()]).then(([viaBrowser, viaChrome]) => {
                  if (viaBrowser) for (const name of ['--width', '--height']) document.documentElement.style.setProperty(name, '100%');
                  document.title = [viaBrowser, viaChrome].map((tab) => (tab ? 'tab' : 'none')).join(' ');
                });
                """
        ] {
            try content.write(to: extDir.appendingPathComponent(name), atomically: true, encoding: .utf8)
        }
        try await registry.load(from: extDir)
        let id = try XCTUnwrap(registry.loadedExtensions.first?.id)
        let context = try XCTUnwrap(registry.context(for: id))
        let page = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "about:blank")))
        window.activateTabStateFirst(id: page.id)
        let adapter = window.tabManager.tabAdapter(for: page.id)
        // A popover shows only from a window on screen.
        window.window?.orderFront(nil)
        defer { window.window?.orderOut(nil) }

        let button = NSMenuItem()
        button.representedObject = id
        window.openExtensionFromMenu(button)
        let shown = await pollUntil { context.action(for: adapter)?.popupWebView?.title == "none none" }
        let popover = context.action(for: adapter)?.popupPopover
        defer { popover?.close() }
        let sized = await pollUntil(timeout: 5) { popover?.contentSize == NSSize(width: 420, height: 300) }

        XCTAssertTrue(shown, "the popup reads no current tab")
        XCTAssertTrue(sized, "the popup keeps its size: \(String(describing: popover?.contentSize))")
        let asTab = try XCTUnwrap(window.createTabStateFirst(url: context.baseURL.appendingPathComponent("popup.html")))
        let read = await pollUntil { window.tabManager.engineTab(for: asTab.id)?.currentTitle == "tab tab" }
        XCTAssertTrue(read, "the popup's page in a tab reads that tab")
    }

    /// A credentialed fetch or XMLHttpRequest to a host the extension may access carries the site's SameSite=Lax and
    /// Strict cookies, as in Chrome, where WebKit leaves them out of an extension's request (ChatGPT's side panel read signed out).
    func testCredentialedFetchesCarryTheSiteCookiesAsInChrome() async throws {
        let server = try await TinyHTTPServer { request in
            if request.hasPrefix("GET /set ") {
                // The site's own fetch titles the page with the cookies it sent.
                let html = "<title>set</title><script>fetch('/echo', { cache: 'no-store' }).then((r) => r.text()).then((t) => { document.title = t })</script>"
                return ("200 OK", ["Content-Type: text/html", "Set-Cookie: plain=1; Path=/", "Set-Cookie: lax=1; Path=/; SameSite=Lax", "Set-Cookie: strict=1; Path=/; SameSite=Strict"], Data(html.utf8))
            }
            let cookie = request.split(separator: "\r\n").first { $0.lowercased().hasPrefix("cookie:") }.map(String.init) ?? "no cookie"
            return ("200 OK", ["Content-Type: text/plain"], Data(cookie.utf8))
        }
        let (window, registry) = try browserContext.makeExtensionWindow()
        let extDir = tempDir.appendingPathComponent("cookies")
        try FileManager.default.createDirectory(at: extDir, withIntermediateDirectories: true)
        for (name, content) in [
            "manifest.json": #"{"manifest_version": 3, "name": "Cookies", "version": "1.0", "description": "d", "action": {}, "host_permissions": ["http://127.0.0.1/*"], "background": {"service_worker": "worker.js"}}"#,
            "worker.js": "chrome.runtime.onMessage.addListener((url, _, reply) => { fetch(url, { credentials: 'include', cache: 'no-store' }).then((r) => r.text()).then(reply, (e) => reply('fails ' + e)); return true; });",
            "page.html": "<title>page</title>"
        ] {
            try content.write(to: extDir.appendingPathComponent(name), atomically: true, encoding: .utf8)
        }
        try await registry.load(from: extDir)
        let id = try XCTUnwrap(registry.loadedExtensions.first?.id)
        let context = try XCTUnwrap(registry.context(for: id))
        _ = await registry.backgrounds.load(id)
        let site = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "http://127.0.0.1:\(server.port)/set")))
        var fromSite: String?
        let fetched = await pollUntil {
            fromSite = window.tabManager.tab(for: site.id)?.title
            return fromSite?.hasPrefix("Cookie: ") == true || fromSite == "no cookie"
        }
        XCTAssertTrue(fetched, "the site fetches: \(fromSite ?? "nil")")
        // The site's tab runs on Stitch, whose cookies reach WebKit's store, which the extension's pages and worker use.
        let store = WKWebsiteDataStore(forIdentifier: registry.profileId).httpCookieStore
        let mirrored = await pollUntil { Set(["plain", "lax", "strict"]).isSubset(of: Set(await store.allCookies().map(\.name))) }
        XCTAssertTrue(mirrored, "the site's cookies reach WebKit's store")
        let pageTab = try XCTUnwrap(window.createTabStateFirst(url: context.baseURL.appendingPathComponent("page.html")))
        _ = await pollUntil { window.tabManager.engineTab(for: pageTab.id)?.currentTitle == "page" }
        let page = try XCTUnwrap(window.tabManager.engineTab(for: pageTab.id)?.view as? WKWebView)
        let echo = "http://127.0.0.1:\(server.port)/echo"
        let fromPage = try await page.callAsyncJavaScript("return await fetch(url, { credentials: 'include', cache: 'no-store' }).then((r) => r.text(), (e) => 'fails ' + e)", arguments: ["url": echo], in: nil, contentWorld: .page)
        let fromWorker = try await page.callAsyncJavaScript("return await chrome.runtime.sendMessage(url)", arguments: ["url": echo], in: nil, contentWorld: .page)
        let fromXHR = try await page.callAsyncJavaScript("""
            return await new Promise((resolve) => {
              const xhr = new XMLHttpRequest();
              xhr.open('GET', url);
              xhr.withCredentials = true;
              xhr.onload = () => resolve(xhr.responseText);
              xhr.onerror = () => resolve('fails');
              xhr.send();
            })
            """, arguments: ["url": echo], in: nil, contentWorld: .page)
        let cookies = { (echoed: Any?) in Set(((echoed as? String) ?? "").replacingOccurrences(of: "Cookie: ", with: "").components(separatedBy: "; ")) }
        XCTAssertEqual(cookies(fromSite), ["lax=1", "plain=1", "strict=1"])
        XCTAssertEqual(cookies(fromPage), ["lax=1", "plain=1", "strict=1"], "an extension page's fetch")
        XCTAssertEqual(cookies(fromWorker), ["lax=1", "plain=1", "strict=1"], "the worker's fetch")
        XCTAssertEqual(cookies(fromXHR), ["lax=1", "plain=1", "strict=1"], "an extension page's XMLHttpRequest with withCredentials")
    }

    /// A credentialed fetch is the profile's own request to the host: a cookie it gets is the profile's, seen by its pages,
    /// and a fetch without `credentials: "include"` sends none. Any body and redirect "error" go the same way, as a CORS
    /// request of the extension's origin.
    func testACredentialedFetchSendsAndStoresTheProfilesCookies() async throws {
        let asked = OSAllocatedUnfairLock(initialState: [String]())
        let fields = OSAllocatedUnfairLock(initialState: [String]())
        let server = try await TinyHTTPServer { request in
            let lines = request.split(separator: "\r\n")
            let cookie = lines.first { $0.lowercased().hasPrefix("cookie:") }.map(String.init) ?? "no cookie"
            asked.withLock { $0.append("\(request.split(separator: " ").prefix(2).joined(separator: " ")) \(cookie)") }
            if request.hasPrefix("POST /echo ") {
                fields.withLock { $0 = lines.filter { ["origin:", "sec-fetch-mode:"].contains(where: $0.lowercased().hasPrefix) }.map { $0.lowercased() } }
            }
            if request.hasPrefix("GET /hop ") { return ("307 Temporary Redirect", ["Location: /echo"], Data()) }
            if request.hasPrefix("GET /set ") { return ("200 OK", ["Content-Type: text/html", "Set-Cookie: lax=1; Path=/; SameSite=Lax"], Data("<title>set</title>".utf8)) }
            if request.hasPrefix("GET /store ") { return ("200 OK", ["Content-Type: text/plain", "Set-Cookie: fetched=1; Path=/; SameSite=Lax"], Data("stored".utf8)) }
            if request.hasPrefix("GET /show ") { return ("200 OK", ["Content-Type: text/html"], Data("<script>document.title = 'cookies ' + document.cookie</script>".utf8)) }
            let length = request.split(separator: "\r\n").first { $0.lowercased().hasPrefix("content-length:") }.map { " \($0.dropFirst(15).trimmingCharacters(in: .whitespaces))" } ?? ""
            return ("200 OK", ["Content-Type: text/plain"], Data("\(cookie)\(length)".utf8))
        }
        let (window, registry) = try browserContext.makeExtensionWindow()
        let extDir = tempDir.appendingPathComponent("profile-cookies")
        try FileManager.default.createDirectory(at: extDir, withIntermediateDirectories: true)
        for (name, content) in [
            "manifest.json": #"{"manifest_version": 3, "name": "Cookies", "version": "1.0", "description": "d", "host_permissions": ["http://127.0.0.1/*"]}"#,
            "page.html": "<title>page</title>"
        ] {
            try content.write(to: extDir.appendingPathComponent(name), atomically: true, encoding: .utf8)
        }
        try await registry.load(from: extDir)
        let context = try XCTUnwrap(registry.loadedExtensions.first.flatMap { registry.context(for: $0.id) })
        let origin = "http://127.0.0.1:\(server.port)"
        let site = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "\(origin)/set")))
        let visited = await pollUntil { window.tabManager.tab(for: site.id)?.title == "set" }
        XCTAssertTrue(visited)
        let pageTab = try XCTUnwrap(window.createTabStateFirst(url: context.baseURL.appendingPathComponent("page.html")))
        _ = await pollUntil { window.tabManager.engineTab(for: pageTab.id)?.currentTitle == "page" }
        let page = try XCTUnwrap(window.tabManager.engineTab(for: pageTab.id)?.view as? WKWebView)
        let fetch = { (path: String, credentials: String) async throws -> String? in
            try await page.callAsyncJavaScript(
                "return await fetch(url, { credentials, cache: 'no-store' }).then((r) => r.text(), (e) => 'fails ' + e)",
                arguments: ["url": "\(origin)\(path)", "credentials": credentials], in: nil, contentWorld: .page) as? String
        }
        let cookies = { (echoed: String?) in Set((echoed ?? "").replacingOccurrences(of: "Cookie: ", with: "").components(separatedBy: "; ")) }

        let included = try await fetch("/echo", "include")
        XCTAssertEqual(included, "Cookie: lax=1")
        let omitted = try await fetch("/echo", "omit")
        let sameOrigin = try await fetch("/echo", "same-origin")
        XCTAssertEqual([omitted, sameOrigin], ["no cookie", "no cookie"], "without include, an extension's fetch to another site sends no cookie")

        let run = { (script: String) async throws -> String? in
            try await page.callAsyncJavaScript(script, arguments: ["origin": origin], in: nil, contentWorld: .page) as? String
        }
        asked.withLock { $0.removeAll() }
        let binary = try await run("return await fetch(origin + '/echo', { method: 'POST', body: new Uint8Array([97, 255, 98]), credentials: 'include' }).then((r) => r.text())")
        let error = try await run("return await fetch(origin + '/hop', { credentials: 'include', redirect: 'error' }).then(() => 'answered', (e) => e.name)")
        XCTAssertEqual(binary, "Cookie: lax=1 3", "a body not UTF-8 goes as it is, its 3 bytes")
        XCTAssertEqual(error, "TypeError")
        XCTAssertEqual(asked.withLock { $0 }.filter { $0.contains(" /echo ") || $0.contains(" /hop ") }, ["POST /echo Cookie: lax=1", "GET /hop Cookie: lax=1"], "the redirect target is not asked")
        XCTAssertEqual(fields.withLock { $0 }.sorted(), ["origin: chrome-extension://\(try XCTUnwrap(registry.loadedExtensions.first?.id).lowercased())", "sec-fetch-mode: cors"])

        let stored = try await fetch("/store", "include")
        XCTAssertEqual(stored, "stored")
        let show = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "\(origin)/show")))
        var shown: String?
        let seen = await pollUntil {
            shown = window.tabManager.tab(for: show.id)?.title
            return shown?.hasPrefix("cookies ") == true
        }
        XCTAssertTrue(seen)
        XCTAssertTrue(cookies(shown?.replacingOccurrences(of: "cookies ", with: "")).contains("fetched=1"), "the profile's pages see the cookie the fetch got: \(shown ?? "nil")")
    }

    /// A credentialed fetch's body far larger than the 1 MiB its reader may leave unread arrives whole: the response pauses
    /// while the reader lags, it never fails.
    func testACredentialedFetchReadsABodyLargerThanItsReadWindow() async throws {
        let size = 20 << 20
        let server = try await TinyHTTPServer { _ in ("200 OK", ["Content-Type: application/octet-stream"], Data(repeating: 0x61, count: size)) }
        let (window, registry) = try browserContext.makeExtensionWindow()
        let extDir = tempDir.appendingPathComponent("large-body")
        try FileManager.default.createDirectory(at: extDir, withIntermediateDirectories: true)
        for (name, content) in [
            "manifest.json": #"{"manifest_version": 3, "name": "Large", "version": "1.0", "description": "d", "host_permissions": ["http://127.0.0.1/*"]}"#,
            "page.html": "<title>page</title>"
        ] {
            try content.write(to: extDir.appendingPathComponent(name), atomically: true, encoding: .utf8)
        }
        try await registry.load(from: extDir)
        let context = try XCTUnwrap(registry.loadedExtensions.first.flatMap { registry.context(for: $0.id) })
        let pageTab = try XCTUnwrap(window.createTabStateFirst(url: context.baseURL.appendingPathComponent("page.html")))
        _ = await pollUntil { window.tabManager.engineTab(for: pageTab.id)?.currentTitle == "page" }
        let page = try XCTUnwrap(window.tabManager.engineTab(for: pageTab.id)?.view as? WKWebView)

        let read = try await page.callAsyncJavaScript(
            "return await fetch(url, { credentials: 'include', cache: 'no-store' }).then((r) => r.arrayBuffer()).then((b) => b.byteLength, (e) => 'fails ' + e)",
            arguments: ["url": "http://127.0.0.1:\(server.port)/large"], in: nil, contentWorld: .page)

        XCTAssertEqual(read as? Int, size)
    }

    /// A credentialed PUT redirected to a host the extension cannot access is preflighted there, without that site's cookies
    /// (WebKit's own fetch sends them), and fails with its preflight, never sent: Chrome's CORS check of each hop.
    func testACredentialedFetchCarriesNoCookieThroughARedirectToAHostWithoutAccess() async throws {
        let seen = OSAllocatedUnfairLock(initialState: [String]())
        let server = try await TinyHTTPServer { request in
            let lines = request.split(separator: "\r\n")
            let host = lines.first { $0.lowercased().hasPrefix("host:") }.map { $0.dropFirst(5).trimmingCharacters(in: .whitespaces) } ?? ""
            let cookie = lines.contains { $0.lowercased().hasPrefix("cookie:") }
            seen.withLock { $0.append("\(lines.first?.split(separator: " ").first ?? "") \(host.split(separator: ":").first ?? "")\(cookie ? " cookie" : "")") }
            if request.hasPrefix("GET /set ") { return ("200 OK", ["Content-Type: text/html", "Set-Cookie: session=1; Path=/", "Set-Cookie: lax=1; Path=/; SameSite=Lax"], Data("<title>set</title>".utf8)) }
            if request.contains(" /hop ") { return ("307 Temporary Redirect", ["Location: http://localhost:\(host.split(separator: ":").last ?? "")/echo"], Data()) }
            return ("200 OK", ["Content-Type: text/plain"], Data("done".utf8))
        }
        let (window, registry) = try browserContext.makeExtensionWindow()
        let extDir = tempDir.appendingPathComponent("redirect-without-access")
        try FileManager.default.createDirectory(at: extDir, withIntermediateDirectories: true)
        for (name, content) in [
            "manifest.json": #"{"manifest_version": 3, "name": "Hop", "version": "1.0", "description": "d", "host_permissions": ["http://127.0.0.1/*"]}"#,
            "page.html": "<title>page</title>"
        ] {
            try content.write(to: extDir.appendingPathComponent(name), atomically: true, encoding: .utf8)
        }
        try await registry.load(from: extDir)
        let context = try XCTUnwrap(registry.loadedExtensions.first.flatMap { registry.context(for: $0.id) })
        let site = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "http://localhost:\(server.port)/set")))
        let visited = await pollUntil { window.tabManager.tab(for: site.id)?.title == "set" }
        XCTAssertTrue(visited)
        let pageTab = try XCTUnwrap(window.createTabStateFirst(url: context.baseURL.appendingPathComponent("page.html")))
        _ = await pollUntil { window.tabManager.engineTab(for: pageTab.id)?.currentTitle == "page" }
        let page = try XCTUnwrap(window.tabManager.engineTab(for: pageTab.id)?.view as? WKWebView)

        let result = try await page.callAsyncJavaScript(
            "return await fetch(url, { method: 'PUT', body: 'x', credentials: 'include', cache: 'no-store' }).then((r) => r.text(), (e) => 'fails ' + e)",
            arguments: ["url": "http://127.0.0.1:\(server.port)/hop"], in: nil, contentWorld: .page)

        let atLocalhost = seen.withLock { $0 }.filter { $0.contains(" localhost") && !$0.hasPrefix("GET localhost") }
        XCTAssertTrue((result as? String)?.hasPrefix("fails") == true, "\(result ?? "nil")")
        XCTAssertFalse(atLocalhost.isEmpty, "the redirect was followed")
        XCTAssertFalse(atLocalhost.contains { $0.hasSuffix("cookie") }, "no cookie reaches the host without access: \(atLocalhost)")
        XCTAssertEqual(atLocalhost, ["OPTIONS localhost"], "only the preflight reaches it")
    }

    /// A credentialed fetch keeps Authorization across a same-origin redirect and drops it at a hop to another origin, as fetch does.
    func testCredentialedFetchesDropAuthorizationAtACrossOriginRedirect() async throws {
        let server = try await TinyHTTPServer { request in
            let lines = request.split(separator: "\r\n")
            let port = lines.first { $0.lowercased().hasPrefix("host:") }?.split(separator: ":").last ?? ""
            if request.hasPrefix("GET /away ") { return ("302 Found", ["Location: http://127.0.0.1:\(port)/echo"], Data()) }
            if request.hasPrefix("GET /near ") { return ("302 Found", ["Location: /echo"], Data()) }
            let authorization = lines.first { $0.lowercased().hasPrefix("authorization:") }.map(String.init) ?? "none"
            return ("200 OK", ["Content-Type: text/plain"], Data(authorization.utf8))
        }
        let (window, registry) = try browserContext.makeExtensionWindow()
        let extDir = tempDir.appendingPathComponent("authorization")
        try FileManager.default.createDirectory(at: extDir, withIntermediateDirectories: true)
        for (name, content) in [
            "manifest.json": #"{"manifest_version": 3, "name": "Auth", "version": "1.0", "description": "d", "host_permissions": ["http://127.0.0.1/*", "http://localhost/*"]}"#,
            "page.html": "<title>page</title>"
        ] {
            try content.write(to: extDir.appendingPathComponent(name), atomically: true, encoding: .utf8)
        }
        try await registry.load(from: extDir)
        let id = try XCTUnwrap(registry.loadedExtensions.first?.id)
        let context = try XCTUnwrap(registry.context(for: id))
        let pageTab = try XCTUnwrap(window.createTabStateFirst(url: context.baseURL.appendingPathComponent("page.html")))
        _ = await pollUntil { window.tabManager.engineTab(for: pageTab.id)?.currentTitle == "page" }
        let page = try XCTUnwrap(window.tabManager.engineTab(for: pageTab.id)?.view as? WKWebView)
        let fetch = "return await fetch(url, { credentials: 'include', cache: 'no-store', headers: { Authorization: 'Bearer t' } }).then((r) => r.text(), (e) => 'fails ' + e)"

        let near = try await page.callAsyncJavaScript(fetch, arguments: ["url": "http://localhost:\(server.port)/near"], in: nil, contentWorld: .page)
        let away = try await page.callAsyncJavaScript(fetch, arguments: ["url": "http://localhost:\(server.port)/away"], in: nil, contentWorld: .page)

        XCTAssertEqual((near as? String)?.lowercased(), "authorization: bearer t")
        XCTAssertEqual(away as? String, "none")
    }

    /// A window always has an active tab, as in Chrome: Dashlane's popup read `[0].url` of `tabs.query({active, currentWindow})`
    /// and showed an empty vault when the window showed no web page. A terminal on screen has a stand-in tab, a new tab with `tabs`.
    func testAnActionPopupFindsTheActiveTabOfAWindowShowingATerminal() async throws {
        let (window, registry) = try browserContext.makeExtensionWindow()
        let extDir = tempDir.appendingPathComponent("active")
        try FileManager.default.createDirectory(at: extDir, withIntermediateDirectories: true)
        for (name, content) in [
            "manifest.json": #"{"manifest_version": 3, "name": "Active", "version": "1.0", "description": "d", "permissions": ["tabs"], "action": {"default_popup": "popup.html"}}"#,
            "popup.html": "<script src='popup.js'></script>",
            "popup.js": """
                const shown = (tabs) => tabs.map((tab) => `${tab.active} ${tab.url ?? 'none'}`).join();
                Promise.all([chrome.tabs.query({ active: true, currentWindow: true }), chrome.tabs.query({ active: true, lastFocusedWindow: true })])
                  .then(([current, focused]) => { document.title = `${shown(current)} / ${shown(focused)}`; });
                """
        ] {
            try content.write(to: extDir.appendingPathComponent(name), atomically: true, encoding: .utf8)
        }
        try await registry.load(from: extDir)
        let id = try XCTUnwrap(registry.loadedExtensions.first?.id)
        let context = try XCTUnwrap(registry.context(for: id))
        let page = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "about:blank")))
        window.activateTabStateFirst(id: page.id)
        _ = try XCTUnwrap(window.createTerminalTab(activate: true))
        let standIn = try XCTUnwrap(window.tabManager.windowAdapter?.activeTab)
        XCTAssertNil(standIn.engineTab, "the terminal, not the web tab left behind, is the active tab")
        window.window?.orderFront(nil)
        defer { window.window?.orderOut(nil) }

        let button = NSMenuItem()
        button.representedObject = id
        window.openExtensionFromMenu(button)
        var title: String?
        let shown = await pollUntil {
            title = context.action(for: standIn)?.popupWebView?.title
            return title?.isEmpty == false
        }
        context.action(for: standIn)?.popupPopover?.close()

        XCTAssertTrue(shown, "the popup opens")
        XCTAssertEqual(title, "true chrome://newtab/ / true chrome://newtab/")
    }

    /// Chrome runs nothing of a page after its window.close(): neither an API callback or promise it
    /// asked for next (Google Dictionary) nor the port disconnect the close itself causes (DuckDuckGo).
    func testAnExtensionPageRunsNothingAfterItsWindowClose() async throws {
        let (window, registry, id) = try await loadClosingExtension([
            "manifest.json": #"{"manifest_version": 3, "name": "Closing", "version": "1.0", "description": "Closes its page", "permissions": ["storage"], "background": {"service_worker": "worker.js"}}"#,
            "worker.js": "chrome.runtime.onConnect.addListener(port => port.postMessage('close'));",
            "page.html": "<title>Closing</title><script src='page.js'></script>",
            "page.js": """
                const port = chrome.runtime.connect();
                port.onDisconnect.addListener(() => { throw new Error('onDisconnect ran after window.close()'); });
                port.onMessage.addListener(() => {
                    window.close();
                    chrome.storage.local.get('options', () => { throw new Error('a callback ran after window.close()'); });
                    chrome.storage.local.get('options').then(() => { throw new Error('a promise ran after window.close()'); });
                });
                """
        ])
        let context = try XCTUnwrap(registry.context(for: id))

        let tab = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "chrome-extension://\(id)/page.html")))

        let closed = await pollUntil { window.tabManager.tab(for: tab.id) == nil }
        XCTAssertTrue(closed, "window.close() closes the page's tab")
        try await Task.sleep(for: .milliseconds(500))
        XCTAssertEqual(context.errors.map(\.localizedDescription), [])
    }

    /// Messages posted on a port before it connects arrive once each, a repeated one included, where
    /// WebKit delivers them twice (WEBKIT-GAPS.md, gap 43).
    func testPortMessagesSentBeforeTheConnectionArriveOnce() async throws {
        let (window, registry, id) = try await loadClosingExtension([
            "manifest.json": #"{"manifest_version": 3, "name": "Ports", "version": "1.0", "action": {"default_title": "waiting"}, "background": {"service_worker": "worker.js"}}"#,
            "worker.js": """
                let received = 0;
                chrome.runtime.onConnect.addListener((port) => {
                    port.onMessage.addListener(() => { received++; });
                    port.postMessage('state');
                });
                chrome.runtime.onMessage.addListener((count) => { chrome.action.setTitle({ title: `${received} ${count}` }); });
                """,
            "page.html": "<script src='page.js'></script>",
            "page.js": """
                let answers = 0;
                const port = chrome.runtime.connect();
                port.onMessage.addListener(() => { answers++; });
                port.postMessage('state?');
                port.postMessage('state?');
                setTimeout(() => chrome.runtime.sendMessage(answers), 500);
                """
        ])
        let context = try XCTUnwrap(registry.context(for: id))

        window.createTabStateFirst(url: URL(string: "chrome-extension://\(id)/page.html"))

        await pollUntil { context.action(for: nil)?.label != "waiting" }
        XCTAssertEqual(context.action(for: nil)?.label, "2 1", "the worker gets both requests once, the page one answer")
    }

    /// A worker listening to onConnect connects back to the page that connected to it, in a tab of another process, as
    /// Postman Interceptor does: WebKit would disconnect that port on the worker's own process's answer (WEBKIT-GAPS.md, gap 60).
    func testAWorkerListeningToOnConnectConnectsBackToAPageInATab() async throws {
        let (window, registry, id) = try await loadClosingExtension([
            "manifest.json": #"{"manifest_version": 3, "name": "Ports", "version": "1.0", "action": {"default_title": "waiting"}, "background": {"service_worker": "worker.js"}}"#,
            "worker.js": """
                chrome.runtime.onConnect.addListener(() => {
                    const back = chrome.runtime.connect({ name: 'back' });
                    back.onDisconnect.addListener(() => chrome.action.setTitle({ title: 'disconnected' }));
                    back.postMessage('heard');
                });
                chrome.runtime.onMessage.addListener((message) => { chrome.action.setTitle({ title: message }); });
                """,
            "page.html": "<script src='page.js'></script>",
            // Busy past the connection back, so the worker's own process answers first.
            "page.js": """
                chrome.runtime.connect({ name: 'popup' });
                chrome.runtime.onConnect.addListener((port) => port.onMessage.addListener((message) => chrome.runtime.sendMessage(message)));
                for (const end = Date.now() + 1000; Date.now() < end;) {}
                """
        ])
        let context = try XCTUnwrap(registry.context(for: id))

        let tab = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "chrome-extension://\(id)/page.html")))

        await pollUntil { context.action(for: nil)?.label != "waiting" }
        try await Task.sleep(for: .milliseconds(300))
        let page = window.tabManager.engineTab(for: tab.id)?.view as? WKWebView
        let background = context.value(forKey: "_backgroundWebView") as? WKWebView
        XCTAssertNotEqual(page?.value(forKey: "_webProcessIdentifier") as? Int, background?.value(forKey: "_webProcessIdentifier") as? Int)
        XCTAssertEqual(context.action(for: nil)?.label, "heard", "the page gets the worker's message on the port it opened back")
    }

    /// WebKit's own executeScript, under way on a tab that closes itself, ends without taking the app
    /// down: Lilo closes such a page and never suspends it (WEBKIT-GAPS.md, gap 5).
    func testExecuteScriptOnATabThatClosesItselfEnds() async throws {
        let server = try await TinyHTTPServer(index: "<title>Closing</title><script>setTimeout(() => window.close(), 300)</script>")
        let (window, registry, id) = try await loadClosingExtension([
            "manifest.json": #"{"manifest_version": 3, "name": "Scripting", "version": "1.0", "description": "Scripts a closing tab", "permissions": ["scripting", "tabs"], "host_permissions": ["http://127.0.0.1/*"], "action": {"default_title": "waiting"}, "background": {"service_worker": "worker.js"}}"#,
            "worker.js": """
                const scripted = new Set();
                chrome.tabs.onUpdated.addListener((tabId, info, tab) => {
                    if (!tab.url?.startsWith('http://127.0.0.1') || scripted.has(tabId)) return;
                    scripted.add(tabId);
                    const run = () => chrome.scripting.executeScript({ target: { tabId }, func: () => document.title })
                        .then(run, () => chrome.action.setTitle({ title: 'ended' }));
                    run();
                });
                """
        ])
        let context = try XCTUnwrap(registry.context(for: id))

        let tab = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "http://127.0.0.1:\(server.port)/")))

        let closed = await pollUntil { window.tabManager.tab(for: tab.id) == nil }
        XCTAssertTrue(closed, "window.close() closes the tab")
        let ended = await pollUntil { context.action(for: nil)?.label == "ended" }
        XCTAssertTrue(ended, "executeScript on the closed tab rejects")
    }
}
