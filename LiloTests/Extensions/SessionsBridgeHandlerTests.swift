import XCTest
@testable import Lilo

@MainActor
final class SessionsBridgeHandlerTests: XCTestCase {
    private func message(_ action: String, _ payload: [String: Any] = [:]) throws -> BridgeMessage {
        try XCTUnwrap(BridgeMessage(dictionary: ["action": action, "payload": payload]))
    }

    /// Closed pages of `urls` as lilo-core lists them, the first the newest.
    private func entries(_ urls: [String], title: String = "") -> [ClosedEntry] {
        urls.enumerated().compactMap { index, url in
            ClosedEntry(["id": urls.count - index, "closedAt": 1_700_000_000_000.0,
                         "tabs": [["spaceId": UUID().uuidString, "tab": ["id": UUID().uuidString, "url": url, "title": title]]]])
        }
    }

    private func sessionIds(_ result: Any?) -> [String] {
        (result as? [[String: Any]] ?? []).compactMap { ($0["tab"] as? [String: Any])?["sessionId"] as? String }
    }

    func test_getRecentlyClosed_maps_urls_to_sessions_newest_first() async throws {
        let entries = entries(["https://a.example/x", "https://b.example/y"])
        let handler = SessionsBridgeHandler(contextProvider: { _ in
            SessionsContext(recentlyClosed: entries, restore: { _ in })
        })

        let result = await handler.handle(try message("sessions.getRecentlyClosed"))
        let sessions = try XCTUnwrap(result as? [[String: Any]])
        XCTAssertEqual(sessions.count, 2)
        let firstTab = try XCTUnwrap(sessions.first?["tab"] as? [String: Any])
        XCTAssertEqual(firstTab["url"] as? String, "https://a.example/x")
        XCTAssertEqual(firstTab["sessionId"] as? String, String(entries[0].id))
        XCTAssertEqual(firstTab["title"] as? String, "a.example", "a page closed without a title is named by its host")
        XCTAssertEqual(sessions.first?["lastModified"] as? Int, Int(entries[0].closedAt.timeIntervalSince1970))
    }

    func test_getRecentlyClosed_names_a_page_by_its_title() async throws {
        let closed = entries(["https://a.example/x"], title: "Example page")
        let handler = SessionsBridgeHandler(contextProvider: { _ in
            SessionsContext(recentlyClosed: closed, restore: { _ in })
        })

        let result = await handler.handle(try message("sessions.getRecentlyClosed"))

        XCTAssertEqual(((result as? [[String: Any]])?.first?["tab"] as? [String: Any])?["title"] as? String, "Example page")
    }

    func test_getRecentlyClosed_honors_maxResults() async throws {
        let entries = entries((0..<5).map { "https://example.com/\($0)" })
        let handler = SessionsBridgeHandler(contextProvider: { _ in
            SessionsContext(recentlyClosed: entries, restore: { _ in })
        })
        let result = await handler.handle(try message("sessions.getRecentlyClosed", ["maxResults": 2]))
        XCTAssertEqual((result as? [[String: Any]])?.count, 2)
    }

    func test_restore_without_sessionId_reopens_the_newest() async throws {
        var restored: [Int] = []
        let entries = entries(["https://a.example/x"])
        let handler = SessionsBridgeHandler(contextProvider: { _ in
            SessionsContext(recentlyClosed: entries, restore: { restored.append($0) })
        })
        _ = await handler.handle(try message("sessions.restore"))
        XCTAssertEqual(restored, [0])
    }

    func test_restore_honors_sessionId() async throws {
        var restored: [Int] = []
        let entries = entries(["https://a.example/x", "https://b.example/y"])
        let handler = SessionsBridgeHandler(contextProvider: { _ in
            SessionsContext(recentlyClosed: entries, restore: { restored.append($0) })
        })

        let result = await handler.handle(try message("sessions.restore", ["sessionId": String(entries[1].id)]))
        let unknown = await handler.handle(try message("sessions.restore", ["sessionId": "7777"]))

        XCTAssertEqual(restored, [1])
        XCTAssertEqual(((result as? [String: Any])?["tab"] as? [String: Any])?["url"] as? String, "https://b.example/y")
        XCTAssertNotNil(unknown as? BridgeError)
    }

    func test_missing_context_returns_error() async throws {
        let handler = SessionsBridgeHandler(contextProvider: { _ in nil })
        let result = await handler.handle(try message("sessions.getRecentlyClosed"))
        XCTAssertNotNil(result as? BridgeError)
    }

    /// A page closed or reopened fires `sessions.onChanged` for the extensions of its space's profile only.
    func test_onChanged_fires_for_the_profile_of_a_closed_page() async throws {
        let browserContext = try await TemporaryBrowserContext()
        defer { browserContext.tearDown() }
        let context = browserContext.context
        let profileIds = try ["A", "B"].map { try context.profileManager!.createProfile(name: $0).id }
        context.profileContexts.pinnedProfileIds = Set(profileIds)
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("sessions-events-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        var listeners: [(registry: ProfileExtensionRegistry, extensionId: String)] = []
        for profileId in profileIds {
            let registry = try context.profileContexts.context(for: profileId).extensions
            let directory = folder.appendingPathComponent(profileId.uuidString, isDirectory: true)
            try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
            let manifest: [String: Any] = ["manifest_version": 3, "name": "Sessions", "version": "1.0", "permissions": ["sessions"]]
            try JSONSerialization.data(withJSONObject: manifest).write(to: directory.appendingPathComponent("manifest.json"))
            try await registry.load(from: directory)
            listeners.append((registry, try XCTUnwrap(registry.loadedExtensions.first?.id)))
        }
        func events(_ index: Int) -> [String] {
            listeners[index].registry.gapEvents.undelivered(to: listeners[index].extensionId)
                .filter { $0.namespace == "sessions" }.map(\.event)
        }
        let space = try context.spaceManager!.createSpace(name: "S", profileId: profileIds[0])

        let window = makeTestWindow(context, showing: space.id)
        _ = window.createTabStateFirst(url: URL(string: "https://example.com/a"))
        let page = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "https://example.com/b")))
        window.closeTabStateFirst(id: page.id, askingPage: false)
        window.restoreClosedTabStateFirst()

        XCTAssertEqual(events(0), ["onChanged", "onChanged"])
        XCTAssertEqual(events(1), [])
    }
}
