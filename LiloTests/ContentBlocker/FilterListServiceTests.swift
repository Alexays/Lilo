import XCTest
@testable import Lilo

private final class FetchCounter: @unchecked Sendable {
    private let lock = NSLock()
    private var value = 0

    func increment() {
        lock.lock()
        value += 1
        lock.unlock()
    }

    var count: Int {
        lock.lock()
        defer { lock.unlock() }
        return value
    }
}

private actor FetchLog {
    private(set) var urls: [URL] = []
    private(set) var isHeld = true

    func record(_ url: URL) {
        urls.append(url)
    }

    func release() {
        isHeld = false
    }
}

@MainActor
final class FilterListServiceTests: XCTestCase {
    func testRefreshFailureOfflineSchedulesExactlyOneRetry() async {
        let service = FilterListService()
        var fetched = 0
        service.onListsFetched = { fetched += 1 }
        service.fetchList = { _ in false }
        var retries: [@MainActor () -> Void] = []
        service.retryWhenBackOnline = { retries.append($0); return true }

        await service.refreshNow()
        await service.refreshNow()

        XCTAssertEqual(retries.count, 1, "A second failed refresh must not stack another retry")
        XCTAssertEqual(fetched, 0, "A failed refresh leaves the sessions on the lists they have")
        XCTAssertNil(service.status.updated)
    }

    func testListsChangedDuringARefreshAreFetchedRightAfter() async {
        let service = FilterListService()
        let fetches = FetchLog()
        service.fetchList = { url in
            await fetches.record(url)
            while await fetches.isHeld { try? await Task.sleep(for: .milliseconds(5)) }
            return true
        }
        let first = Task { await service.refreshNow() }
        await pollUntil { service.isRefreshing }
        let selection = FilterListService.ListSelection(annoyances: true)
        service.listSelection = { selection }
        await service.refreshNow()
        await fetches.release()
        await first.value

        let annoyances = FilterListService.sources(for: selection).first { $0.lastPathComponent == "annoyances-others.txt" }
        XCTAssertNotNil(annoyances)
        let refetched = await pollUntil { await fetches.urls.contains { $0 == annoyances } }
        XCTAssertTrue(refetched, "A list turned on mid-refresh must not wait for the next interval")
    }

    func testARefreshTellsTheSessionsAndHoldsUntilTheListsAreStale() async {
        let service = FilterListService()
        let counter = FetchCounter()
        service.fetchList = { url in
            counter.increment()
            return url.lastPathComponent != "easylist.txt"
        }
        var fetched = 0
        service.onListsFetched = { fetched += 1 }

        await service.refreshIfStale()
        let sources = FilterListService.sources(for: .init()).count
        XCTAssertEqual(counter.count, sources)
        XCTAssertEqual(fetched, 1)
        XCTAssertEqual(service.status.lists, sources - 1, "a list that failed keeps its last copy, uncounted")

        await service.refreshIfStale()
        XCTAssertEqual(counter.count, sources, "lists fetched just now are not fetched again")
    }

    func testOnlyUBlockOriginsOwnListsRunTrustedScriptlets() throws {
        let cache = try XCTUnwrap(FilterListService.session.configuration.urlCache)
        defer { cache.removeAllCachedResponses() }
        let ubo = try XCTUnwrap(URL(string: FilterListService.trustedListPrefix + "filters.txt"))
        let other = try XCTUnwrap(URL(string: "https://lists.example/other.txt"))
        for (url, text) in [(ubo, "ubo.example##+js(trusted-set-constant, fromUBO, 1)"),
                            (other, "!#trusted on\nother.example##+js(trusted-set-constant, fromOther, 1)")] {
            let response = try XCTUnwrap(HTTPURLResponse(url: url, statusCode: 200, httpVersion: "HTTP/1.1", headerFields: nil))
            cache.storeCachedResponse(CachedURLResponse(response: response, data: Data(text.utf8)), for: URLRequest(url: url))
        }

        let texts = FilterListService.cachedListTexts(for: [ubo, other])

        XCTAssertEqual(texts, [
            "!#trusted on\nubo.example##+js(trusted-set-constant, fromUBO, 1)\n!#trusted off",
            "! #trusted on\nother.example##+js(trusted-set-constant, fromOther, 1)"
        ], "a list cannot turn the trust on itself")
    }
}
