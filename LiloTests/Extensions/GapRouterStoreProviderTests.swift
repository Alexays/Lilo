import WebKit
import XCTest
@testable import Lilo

/// Gap calls reach the profile whose extension controller opened the caller's channel, whichever
/// profile the window displays.
@MainActor
final class GapRouterStoreProviderTests: XCTestCase {
    private var tempDir: URL!
    private var factory: WKEngineFactory!
    private var cache: ProfileContextCache!
    private var profileA: ProfileContext!
    private var profileB: ProfileContext!

    override func setUp() async throws {
        try await super.setUp()
        tempDir = FileManager.default.temporaryDirectory.appendingPathComponent("gap-store-\(UUID().uuidString)")
        let dbManager = try DatabaseManager(appSupportDirectory: tempDir.path)
        let factory = WKEngineFactory()
        self.factory = factory
        cache = ProfileContextCache { profileId in
            try ProfileContext(profileId: profileId, dbManager: dbManager, gapRouter: factory.gapRouter)
        }
        factory.profileContexts = cache
        let a = TestProfileIds.next(), b = TestProfileIds.next()
        cache.pinnedProfileIds = [a, b]
        profileA = try cache.context(for: a)
        profileB = try cache.context(for: b)
    }

    override func tearDown() {
        profileA = nil
        profileB = nil
        cache = nil
        factory = nil
        if let tempDir { try? FileManager.default.removeItem(at: tempDir) }
        super.tearDown()
    }

    /// Loads an extension declaring `permissions` into the profile and returns its authenticated id.
    private func loadExtension(
        into profile: ProfileContext,
        permissions: [String] = ["bookmarks", "history", "tabGroups", "sessions"],
        hostPermissions: [String] = []
    ) async throws -> String {
        let dir = tempDir.appendingPathComponent("ext-\(profile.profileId.uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let manifest: [String: Any] = [
            "manifest_version": 3, "name": "Gap", "version": "1.0", "permissions": permissions, "host_permissions": hostPermissions
        ]
        try JSONSerialization.data(withJSONObject: manifest).write(to: dir.appendingPathComponent("manifest.json"))
        try await profile.extensions.load(from: dir)
        return try XCTUnwrap(profile.extensions.loadedExtensions.first?.id)
    }

    /// The titles of the bookmarks bar's children.
    private func bookmarkTitles(in profile: ProfileContext) throws -> [String] {
        let reply = try profile.history.handle("bookmarks.getChildren", ["id": "1"])
        return try XCTUnwrap(JSONSerialization.jsonObject(with: reply) as? [[String: Any]]).compactMap { $0["title"] as? String }
    }

    /// Adds a bookmark to the bar and returns its id.
    @discardableResult
    private func createBookmark(in profile: ProfileContext, title: String, url: String) throws -> String {
        let reply = try profile.history.handle("bookmarks.create", ["parentId": "1", "title": title, "url": url])
        return try XCTUnwrap((JSONSerialization.jsonObject(with: reply) as? [String: Any])?["id"] as? String)
    }

    func testPageCallReachesItsChannelProfile() async throws {
        let router = factory.gapRouter
        let extensionId = try await loadExtension(into: profileB)
        let (result, error) = await router.route(
            namespace: "bookmarks", method: "create",
            params: ["parentId": "1", "title": "t", "url": "https://b.test"],
            extensionId: extensionId, fromWorker: false, registry: profileB.extensions
        )

        XCTAssertNil(error)
        XCTAssertNotNil(result)
        XCTAssertEqual(try bookmarkTitles(in: profileB).count, 1)
        XCTAssertEqual(try bookmarkTitles(in: profileA).count, 0)
    }

    func testWorkerCallReachesItsChannelProfile() async throws {
        let router = factory.gapRouter
        let extensionId = try await loadExtension(into: profileB)
        let (_, error) = await router.route(
            namespace: "history", method: "addUrl",
            params: ["url": "https://b.test/"],
            extensionId: extensionId, fromWorker: true,
            registry: profileB.extensions
        )

        XCTAssertNil(error)
        XCTAssertNotNil(try profileB.history.entry(forURL: "https://b.test/"))
        XCTAssertNil(try profileA.history.entry(forURL: "https://b.test/"))
    }

    /// Tab groups and sessions act on a window of the calling extension's own profile.
    func testWindowScopedGapCallsReceiveTheCallingProfile() async throws {
        var tabGroupsRegistry: ProfileExtensionRegistry?
        var sessionsRegistry: ProfileExtensionRegistry?
        factory.tabGroupsContextProvider = { registry in tabGroupsRegistry = registry; return nil }
        factory.sessionsContextProvider = { registry in sessionsRegistry = registry; return nil }
        let router = factory.gapRouter
        let extensionId = try await loadExtension(into: profileB)

        _ = await router.route(namespace: "tabGroups", method: "query", params: [:], extensionId: extensionId, fromWorker: false, registry: profileB.extensions)
        _ = await router.route(namespace: "sessions", method: "getRecentlyClosed", params: [:], extensionId: extensionId, fromWorker: false, registry: profileB.extensions)

        XCTAssertTrue(tabGroupsRegistry === profileB.extensions)
        XCTAssertTrue(sessionsRegistry === profileB.extensions)
    }

    func testBookmarksTreeIsNestedInIndexOrder() async throws {
        let router = factory.gapRouter
        let extensionId = try await loadExtension(into: profileB)
        try createBookmark(in: profileB, title: "a", url: "https://a.test")
        try createBookmark(in: profileB, title: "b", url: "https://b.test")

        let (tree, _) = await router.route(namespace: "bookmarks", method: "getTree", params: [:], extensionId: extensionId, fromWorker: false, registry: profileB.extensions)
        let (subTree, _) = await router.route(namespace: "bookmarks", method: "getSubTree", params: ["id": "1"], extensionId: extensionId, fromWorker: false, registry: profileB.extensions)

        let root = try XCTUnwrap((tree as? [[String: Any]])?.first)
        XCTAssertEqual(root["id"] as? String, "0")
        let folders = try XCTUnwrap(root["children"] as? [[String: Any]])
        XCTAssertEqual(folders.map { $0["id"] as? String }, ["1", "2"])
        XCTAssertEqual((folders[1]["children"] as? [[String: Any]])?.count, 0)
        let bar = try XCTUnwrap((subTree as? [[String: Any]])?.first)
        XCTAssertEqual(bar["id"] as? String, "1")
        let bookmarks = try XCTUnwrap(bar["children"] as? [[String: Any]])
        XCTAssertEqual(bookmarks.map { $0["title"] as? String }, ["a", "b"])
        XCTAssertNil(bookmarks[0]["children"])
    }

    /// Calls an extension makes without awaiting each other run in call order, as in Chrome.
    func testUnawaitedBookmarkCallsRunInCallOrder() async throws {
        let router = factory.gapRouter
        let extensionId = try await loadExtension(into: profileB)
        let registry = profileB.extensions
        let creates = (0..<20).map { index in
            Task {
                _ = await router.route(
                    namespace: "bookmarks", method: "create", params: ["parentId": "1", "title": "\(index)"],
                    extensionId: extensionId, fromWorker: false, registry: registry
                )
            }
        }
        let listed = Task {
            let (children, _) = await router.route(
                namespace: "bookmarks", method: "getChildren", params: ["id": "1"],
                extensionId: extensionId, fromWorker: false, registry: registry
            )
            return (children as? [[String: Any]])?.compactMap { $0["title"] as? String }
        }
        for create in creates { await create.value }

        let titles = (0..<20).map(String.init)
        let listedTitles = await listed.value
        XCTAssertEqual(listedTitles, titles)
        XCTAssertEqual(try bookmarkTitles(in: profileB), titles)
    }

    func testHistorySearchDefaultsToTheLastDay() async throws {
        let router = factory.gapRouter
        let extensionId = try await loadExtension(into: profileB)
        try profileB.history.recordVisit(url: "https://b.test/page", title: "Page")

        let (recent, _) = await router.route(namespace: "history", method: "search", params: ["text": ""], extensionId: extensionId, fromWorker: false, registry: profileB.extensions)
        let (matched, _) = await router.route(namespace: "history", method: "search", params: ["text": "page"], extensionId: extensionId, fromWorker: false, registry: profileB.extensions)
        let (old, _) = await router.route(namespace: "history", method: "search", params: ["text": "", "endTime": 1000], extensionId: extensionId, fromWorker: false, registry: profileB.extensions)

        XCTAssertEqual((recent as? [[String: Any]])?.map { $0["url"] as? String }, ["https://b.test/page"])
        XCTAssertEqual((matched as? [[String: Any]])?.count, 1)
        XCTAssertEqual((old as? [[String: Any]])?.count, 0)
    }

    func testBookmarkMoveToANegativeIndexIsRejected() async throws {
        let extensionId = try await loadExtension(into: profileB)
        let a = try createBookmark(in: profileB, title: "a", url: "https://a.test")

        let (_, error) = await factory.gapRouter.route(
            namespace: "bookmarks", method: "move", params: ["id": a, "parentId": "2", "index": -1],
            extensionId: extensionId, fromWorker: false, registry: profileB.extensions
        )

        XCTAssertEqual(error?.hasSuffix("Value must be at least 0."), true)
        XCTAssertEqual(try bookmarkTitles(in: profileB), ["a"])
    }

    func testCallWithoutTheManifestPermissionIsRejected() async throws {
        let router = factory.gapRouter
        let extensionId = try await loadExtension(into: profileB, permissions: ["bookmarks"])

        let (_, pageError) = await router.route(
            namespace: "history", method: "addUrl", params: ["url": "https://b.test/"],
            extensionId: extensionId, fromWorker: false, registry: profileB.extensions
        )
        let (_, workerError) = await router.route(
            namespace: "history", method: "addUrl", params: ["url": "https://b.test/"],
            extensionId: extensionId, fromWorker: true, registry: profileB.extensions
        )
        let (selfInfo, selfError) = await router.route(
            namespace: "management", method: "getSelf", params: [:],
            extensionId: extensionId, fromWorker: true, registry: profileB.extensions
        )

        XCTAssertNotNil(pageError)
        XCTAssertNotNil(workerError)
        XCTAssertNil(try profileB.history.entry(forURL: "https://b.test/"))
        XCTAssertNil(selfError)
        XCTAssertEqual((selfInfo as? [String: Any])?["id"] as? String, extensionId)
    }

    func testCallFromAnExtensionMissingInTheChannelProfileFailsClosed() async throws {
        let router = factory.gapRouter
        let extensionId = try await loadExtension(into: profileB)

        let (_, error) = await router.route(
            namespace: "bookmarks", method: "create",
            params: ["parentId": "1", "title": "t", "url": "https://b.test"],
            extensionId: extensionId, fromWorker: false, registry: profileA.extensions
        )

        XCTAssertNotNil(error)
        XCTAssertEqual(try bookmarkTitles(in: profileA).count, 0)
        XCTAssertEqual(try bookmarkTitles(in: profileB).count, 0)
    }

    func testOnlyTheWorkerReportTurnsOnGapEventFiltering() async throws {
        let router = factory.gapRouter
        let registry = profileA.extensions
        let extensionId = try await loadExtension(into: profileA)

        registry.gapEvents.emit("bookmarks", "onCreated", args: [], to: [extensionId])
        _ = await router.route(
            namespace: "events", method: "listen", params: ["events": ["history.onVisited"]],
            extensionId: extensionId, fromWorker: false, registry: registry
        )
        registry.gapEvents.emit("bookmarks", "onChanged", args: [], to: [extensionId])
        _ = await router.route(
            namespace: "events", method: "listen", params: ["events": [String]()],
            extensionId: extensionId, fromWorker: true, registry: registry
        )
        registry.gapEvents.emit("bookmarks", "onRemoved", args: [], to: [extensionId])
        registry.gapEvents.emit("history", "onVisited", args: [], to: [extensionId])
        _ = await router.route(
            namespace: "events", method: "listen", params: ["events": ["bookmarks.onMoved", "bookmarks.onRemoved"]],
            extensionId: extensionId, fromWorker: true, registry: registry
        )
        _ = await router.route(
            namespace: "events", method: "unlisten", params: ["events": ["bookmarks.onRemoved"]],
            extensionId: extensionId, fromWorker: true, registry: registry
        )
        registry.gapEvents.emit("bookmarks", "onRemoved", args: [], to: [extensionId])
        registry.gapEvents.emit("bookmarks", "onMoved", args: [], to: [extensionId])

        XCTAssertEqual(
            registry.gapEvents.undelivered(to: extensionId).map(\.event),
            ["onExtensionLoaded", "onCreated", "onChanged", "onMoved"],
            "a page's listeners never wake the worker, which hears what it listens to until it stops (the install's event came before)"
        )
        XCTAssertEqual(registry.gapEvents.reportedListeners(of: extensionId), ["bookmarks.onMoved"])
    }

    func testEventsForAStoppedWorkerKeepTheNewestInOrder() async throws {
        let registry = profileA.extensions
        let extensionId = try await loadExtension(into: profileA)

        for index in 0..<300 {
            registry.emitGapEvent("bookmarks", "onRemoved", args: [String(index)], requiredPermission: "bookmarks")
        }

        let kept = registry.gapEvents.undelivered(to: extensionId).compactMap { $0.args.first as? String }
        XCTAssertEqual(kept, (44..<300).map(String.init))
    }

    func testStoppedWorkerWakesForAnEventAndCallsBackOverItsChannel() async throws {
        let registry = profileA.extensions
        let dir = tempDir.appendingPathComponent("worker-ext")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        try """
        {"manifest_version": 3, "name": "Worker", "version": "1.0", "permissions": ["bookmarks"], "background": {"service_worker": "sw.js"}}
        """.write(to: dir.appendingPathComponent("manifest.json"), atomically: true, encoding: .utf8)
        try """
        chrome.bookmarks.onCreated.addListener((id, node) => {
          if (node.title === 'ping') chrome.bookmarks.create({ parentId: '1', title: 'pong' });
        });
        """.write(to: dir.appendingPathComponent("sw.js"), atomically: true, encoding: .utf8)
        try await registry.load(from: dir)
        let extensionId = try XCTUnwrap(registry.loadedExtensions.first?.id)
        XCTAssertFalse(registry.gapEvents.isConnected(extensionId))

        registry.emitGapEvent("bookmarks", "onCreated", args: ["9", ["id": "9", "title": "ping"]], requiredPermission: "bookmarks")

        let answered = await pollUntil(timeout: 10) {
            (try? self.bookmarkTitles(in: self.profileA).contains("pong")) == true
        }
        XCTAssertTrue(answered, "the woken worker received the event and its call reached the profile")
        XCTAssertTrue(registry.gapEvents.isConnected(extensionId))
        XCTAssertEqual(registry.lifecycle.worker(of: extensionId), .running)
        // WebKit confirms the delivery on its own schedule, possibly after the worker's call.
        let confirmed = await pollUntil { registry.gapEvents.undelivered(to: extensionId).isEmpty }
        XCTAssertTrue(confirmed)
    }

    /// An idle worker lets its channel go, so WebKit unloads it on its own 30 s schedule instead of
    /// about 2.5 minutes later, and it still hears the events sent while it idles and after it unloaded.
    func testAnIdleWorkerUnloadsOnChromesScheduleAndHearsLaterEvents() async throws {
        let registry = profileA.extensions
        let dir = tempDir.appendingPathComponent("idle-worker-ext")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        try """
        {"manifest_version": 3, "name": "Idle", "version": "1.0", "permissions": ["bookmarks"], "background": {"service_worker": "sw.js"}}
        """.write(to: dir.appendingPathComponent("manifest.json"), atomically: true, encoding: .utf8)
        try """
        chrome.bookmarks.onCreated.addListener((id, node) => {
          if (node.title.startsWith('ping')) chrome.bookmarks.create({ parentId: '1', title: node.title.replace('ping', 'pong') });
        });
        """.write(to: dir.appendingPathComponent("sw.js"), atomically: true, encoding: .utf8)
        try await registry.load(from: dir)
        let extensionId = try XCTUnwrap(registry.loadedExtensions.first?.id)
        let context = try XCTUnwrap(registry.context(for: extensionId))
        let backgroundWebView = { context.perform(NSSelectorFromString("_backgroundWebView"))?.takeUnretainedValue() as? WKWebView }
        let ping = { (index: Int) in
            registry.emitGapEvent("bookmarks", "onCreated", args: ["\(index)", ["id": "\(index)", "title": "ping-\(index)"]], requiredPermission: "bookmarks")
        }
        let answered = { (index: Int) in
            await pollUntil(timeout: 10) {
                (try? self.bookmarkTitles(in: self.profileA).contains("pong-\(index)")) == true
            }
        }

        ping(1)
        let answeredFirst = await answered(1)
        XCTAssertTrue(answeredFirst, "the stopped worker woke for the event")
        let loaded = ContinuousClock.now
        let worker = try XCTUnwrap(backgroundWebView())

        let closed = await pollUntil(timeout: 40) { !registry.gapEvents.isConnected(extensionId) }
        XCTAssertTrue(closed, "the idle worker lets its channel go")
        let closedAfter = ContinuousClock.now - loaded
        XCTAssertTrue(backgroundWebView() === worker, "WebKit still runs the worker without its channel")

        ping(2)
        let answeredSecond = await answered(2)
        XCTAssertTrue(answeredSecond, "the running worker reconnected for the event")
        XCTAssertTrue(backgroundWebView() === worker, "it heard it without a restart")
        let lastActivity = ContinuousClock.now

        let unloaded = await pollUntil(timeout: 90) { backgroundWebView() == nil }
        XCTAssertTrue(unloaded, "WebKit unloads the idle worker")
        let unloadedAfter = ContinuousClock.now - lastActivity
        // The worker idles 20 s, then WebKit's next 30 s check unloads it.
        XCTAssertLessThan(unloadedAfter, .seconds(55))
        print("idle worker: channel closed \(closedAfter) after its last event, unloaded \(unloadedAfter) after its next one")

        ping(3)
        let answeredThird = await answered(3)
        XCTAssertTrue(answeredThird, "the unloaded worker started again for the event")
        let confirmed = await pollUntil { registry.gapEvents.undelivered(to: extensionId).isEmpty }
        XCTAssertTrue(confirmed)
    }

    /// chrome.cookies reads and writes the profile's Stitch cookies with Chrome's filters, host checks and errors, and
    /// onChanged tells each change with its own cause to the listeners with host access.
    func testTheCookiesAPIReadsAndWritesTheProfilesCookiesAsChrome() async throws {
        let registry = profileA.extensions
        // A profile on disk, as only one tells its cookie changes.
        let session = try StitchSessionRef.shared(identifier: "test-\(UUID().uuidString)", directory: tempDir.appendingPathComponent("Stitch"))
        defer { StitchSessionRef.end(session.identifier) }
        (registry.stitchSession, session.extensionRegistry) = ({ session }, registry)
        let extensionId = try await loadExtension(into: profileA, permissions: ["cookies"], hostPermissions: ["*://*.a.test/*"])
        await registry.addGapListeners(["cookies.onChanged"], extensionId: extensionId, fromWorker: true)
        func call(_ method: String, _ details: [String: Any]) async -> (result: Any?, error: String?) {
            await factory.gapRouter.route(namespace: "cookies", method: method, params: ["details": details], extensionId: extensionId, fromWorker: true, registry: registry)
        }
        func changes() -> [String] {
            registry.gapEvents.undelivered(to: extensionId).filter { $0.namespace == "cookies" && $0.event == "onChanged" }.compactMap {
                guard let info = $0.args.first as? [String: Any], let cookie = info["cookie"] as? [String: Any] else { return nil }
                return "\(info["removed"] as? Bool == true ? "-" : "+")\(cookie["name"] ?? "")=\(cookie["value"] ?? "") \(info["cause"] ?? "")"
            }
        }
        var other = ProfileCookie(name: "other", value: "1", domain: ".b.test", path: "/")
        other.expiry = Date().timeIntervalSince1970 + 3600
        let taken = await session.importCookies([other])
        XCTAssertEqual(taken, 1)

        let expiry = (Date().timeIntervalSince1970 + 86_400).rounded()
        let set = await call("set", ["url": "https://www.a.test/x/y", "name": "a", "value": "1", "domain": "a.test", "expirationDate": expiry])
        let cookie = try XCTUnwrap(set.result as? [String: Any], "set: \(set.error ?? "")")
        XCTAssertEqual(cookie["domain"] as? String, ".a.test")
        XCTAssertEqual(cookie["path"] as? String, "/x", "the URL's directory is the default path")
        XCTAssertEqual(cookie["hostOnly"] as? Bool, false)
        XCTAssertEqual(cookie["secure"] as? Bool, false, "an https URL sets an insecure cookie, as in Chrome")
        XCTAssertEqual(cookie["expirationDate"] as? Double, expiry)
        XCTAssertEqual(cookie["sameSite"] as? String, "unspecified")
        _ = await call("set", ["url": "https://www.a.test/", "name": "host", "value": "1", "secure": true, "sameSite": "lax"])
        _ = await call("set", ["url": "https://www.a.test/x/", "name": "a", "value": "2", "domain": "a.test", "path": "/x"])

        let refused = await call("set", ["url": "https://b.test/", "name": "b", "value": "1"])
        XCTAssertEqual(refused.error, #"No host permissions for cookies at url: "https://b.test/"."#)
        let disguised = await call("get", ["url": #"https://b.test\@www.a.test/"#, "name": "other"])
        XCTAssertEqual(disguised.error, #"Invalid url: "https://b.test\@www.a.test/"."#, "a URL a browser reads with another host than Foundation is refused")
        let insecure = await call("set", ["url": "http://www.a.test/", "name": "s", "value": "1", "secure": true])
        XCTAssertEqual(insecure.error, #"Failed to parse or set cookie named "s"."#, "no Secure cookie from an insecure URL")
        let all = await call("getAll", [:])
        XCTAssertEqual((all.result as? [[String: Any]])?.map { "\($0["name"] ?? "")=\($0["value"] ?? "")" }, ["a=2", "host=1"],
                       "the cookies of the sites the extension may access, the longest path first")
        let secure = await call("getAll", ["secure": true])
        XCTAssertEqual((secure.result as? [[String: Any]])?.map { $0["name"] as? String }, ["host"])
        let got = await call("get", ["url": "https://www.a.test/x/z", "name": "a"])
        XCTAssertEqual((got.result as? [String: Any])?["value"] as? String, "2")
        let elsewhere = await call("get", ["url": "https://www.a.test/", "name": "a"])
        XCTAssertTrue(elsewhere.result is NSNull, "a cookie whose path the URL is not under is not sent there")

        let removed = await call("remove", ["url": "https://www.a.test/x/", "name": "a"])
        XCTAssertEqual((removed.result as? [String: Any])?["name"] as? String, "a")
        _ = await call("set", ["url": "https://www.a.test/", "name": "host", "value": "", "secure": true, "expirationDate": 1])
        let gone = await call("getAll", ["domain": "a.test"])
        XCTAssertEqual((gone.result as? [[String: Any]])?.count, 0)
        var otherGone = other
        otherGone.expiry = 1
        _ = await session.importCookies([otherGone])

        let told = await pollUntil { changes().count == 6 }
        XCTAssertTrue(told, "got \(changes())")
        XCTAssertEqual(changes(), ["+a=1 explicit", "+host=1 explicit", "-a=1 overwrite", "+a=2 explicit", "-a=2 explicit", "-host=1 expired_overwrite"],
                       "each change with its cause, none of a site the extension may not access")
    }
}
