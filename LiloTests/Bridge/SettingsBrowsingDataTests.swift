import WebKit
import XCTest
@testable import Lilo

/// The clear-data page measures what the window's profile stores, and measures it again once a clear is done.
@MainActor
final class SettingsBrowsingDataTests: XCTestCase {
    func testSizesCoverTheHistoryAndSiteStorageAndDropOnceCleared() async throws {
        let database = try TemporaryProfileDatabase()
        addTeardownBlock { database.tearDown() }
        let history = try database.history()
        history.scheduleRecordVisit(url: "https://a.test/", title: "A")
        history.flushPendingWrites()

        let id = UUID()
        let dataStore = WKEngineFactory().createDataStore(persistent: true, identifier: id.uuidString)
        addTeardownBlock { try? await WKWebsiteDataStore.remove(forIdentifier: id) }
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = dataStore.backingStore
        let webView = WKWebView(frame: .zero, configuration: configuration)
        webView.loadHTMLString("<p>a</p>", baseURL: URL(string: "https://a.test/"))
        _ = await pollUntil { webView.url?.host == "a.test" && !webView.isLoading }
        _ = try await webView.evaluateJavaScript("localStorage.setItem('k', 'x'.repeat(200000)); true")

        let settingsStore = database.settingsStore()
        let router = BridgeRouter()
        let recorder = BridgeEventRecorder(router)
        let sitePermissions = SitePermissionStore(dbPool: database.pool)
        let handler = SettingsBridgeHandler(
            settingsStore: settingsStore, sitePermissionStoreProvider: { sitePermissions },
            zoomStoreProvider: { nil }, historyStoreProvider: { history }, extensionRegistryProvider: { nil },
            dataStoreProvider: { dataStore }, context: nil, bridgeRouter: router
        )
        func send(_ action: String, _ payload: [String: Any] = [:]) async throws {
            _ = await handler.handle(message: try XCTUnwrap(BridgeMessage(dictionary: ["action": action, "payload": payload])))
        }
        // The handler holds the settings store weakly.
        defer { withExtendedLifetime(settingsStore) {} }
        func latestSizes() -> [String: Any]? { recorder.events.last { $0.name == "browsingDataSizesLoaded" }?.data }

        // WebKit writes local storage to disk on its own schedule.
        let measured = await pollUntil(timeout: 10) {
            try? await send("getBrowsingDataSizes")
            return (latestSizes()?["storage"] as? Int64 ?? 0) > 0
        }
        XCTAssertTrue(measured, "the site's local storage is measured")
        XCTAssertEqual(latestSizes()?["historyEntries"] as? Int, 1)
        XCTAssertGreaterThan(latestSizes()?["history"] as? Int64 ?? 0, 0)

        try await send("clearBrowsingData", ["kinds": ["history", "siteData"], "range": "all"])
        _ = await pollUntil(timeout: 5) { recorder.events.contains { $0.name == "settingsActionCompleted" } }

        XCTAssertEqual(latestSizes()?["historyEntries"] as? Int, 0)
        XCTAssertEqual(latestSizes()?["storage"] as? Int64, 0)
        XCTAssertEqual(latestSizes()?["cookies"] as? Int64, 0)
        let completed = try XCTUnwrap(recorder.events.last { $0.name == "settingsActionCompleted" }?.data)
        XCTAssertEqual(completed["action"] as? String, "clearBrowsingData")
        XCTAssertEqual(completed["level"] as? String, "info")
    }

    func testClearingFromAPrivateSpaceClearsTheProfile() async throws {
        let browserContext = try await TemporaryBrowserContext()
        defer { browserContext.tearDown() }
        let context = browserContext.context
        let profileId = try context.profileManager!.createProfile(name: "P").id
        let space = try context.spaceManager!.createSpace(name: "Private", profileId: profileId, isPrivate: true)
        let window = makeTestWindow(context, showing: space.id)
        defer { window.close() }
        let cookieStore = context.profileManager!.dataStore(for: profileId).backingStore.httpCookieStore
        await cookieStore.setCookie(try XCTUnwrap(HTTPCookie(properties: [
            .domain: "example.com", .path: "/", .name: "sid", .value: "1", .expires: Date(timeIntervalSinceNow: 3600)
        ])))

        window.setupBridgeLate()
        let handler = try XCTUnwrap(window.bridgeRouter.handlers["clearBrowsingData"])
        _ = await handler.handle(message: try XCTUnwrap(BridgeMessage(dictionary: [
            "action": "clearBrowsingData", "payload": ["kinds": ["cookies"], "range": "all"]
        ])))

        let remaining = await cookieStore.allCookies()
        XCTAssertEqual(remaining.map(\.name), [], "the profile's cookies outlive a clear made from its private space")
    }

    func testClearingHistoryForgetsTheProfilesRecentlyClosedPages() async throws {
        let browserContext = try await TemporaryBrowserContext()
        defer { browserContext.tearDown() }
        let context = browserContext.context
        let space = try context.spaceManager!.createSpace(name: "S", profileId: try context.profileManager!.createProfile(name: "P").id)
        let otherSpace = try context.spaceManager!.createSpace(name: "O", profileId: try context.profileManager!.createProfile(name: "O").id)
        let window = makeTestWindow(context, showing: space.id)
        window.setupBridgeLate()
        let core = try XCTUnwrap(context.browserState.core(space.id))
        let otherCore = try XCTUnwrap(context.browserState.core(otherSpace.id))
        for (core, spaceId, tab) in [
            (core, space.id, ["url": "https://cleared.example/"]),
            (core, space.id, ["kind": "terminal", "cwd": "/"]),
            (otherCore, otherSpace.id, ["url": "https://other-profile.example/"])
        ] {
            try core.tabs("closed.push", ["space": spaceId.uuidString, "tab": tab.merging(["id": UUID().uuidString]) { $1 }])
        }
        let handler = try XCTUnwrap(window.bridgeRouter.handlers["clearBrowsingData"] as? SettingsBridgeHandler)

        _ = await handler.handle(message: try XCTUnwrap(BridgeMessage(dictionary: [
            "action": "clearBrowsingData", "payload": ["kinds": ["history"], "range": "hour"]
        ])))

        XCTAssertEqual(core.closedEntries().map { $0.tabs.first?.kind }, [.terminal])
        XCTAssertEqual(otherCore.closedEntries().map { $0.tabs.first?.url?.absoluteString }, ["https://other-profile.example/"])
    }
}
