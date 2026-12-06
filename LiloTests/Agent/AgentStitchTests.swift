import os
import XCTest
@testable import Lilo

/// An agent's tab runs on Stitch when the user's tabs do, and the agent's tools drive it over the page's own DevTools
/// protocol: its script in an isolated world, its input as the user's, its console and network from the engine.
@MainActor
final class AgentStitchTests: AgentToolTestCase {
    private var server: TinyHTTPServer!
    private let pageLoads = OSAllocatedUnfairLock(initialState: 0)

    private static let page = """
        <title>Agent page</title>
        <input aria-label="Name"><button onclick="console.log('clicked', typeof agentMark); \
        fetch('/data').then(r => r.text()).then(t => document.title = 'got ' + t)">Go</button>
        <script>var pageSecret = 1</script><div style="height: 3000px"></div>
        """

    override func setUp() async throws {
        try await super.setUp()
        XCTAssertTrue(StitchSessionRef.isAvailable, "the build ships the hosted library and its helper")
        context.settingsStore?.set("stitchWebTabs", value: "true")
        let pageLoads = pageLoads
        server = try await TinyHTTPServer { request in
            if request.hasPrefix("GET / ") { pageLoads.withLock { $0 += 1 } }
            return request.hasPrefix("GET /data ")
                ? ("200 OK", ["Content-Type: text/plain"], Data("42".utf8))
                : ("200 OK", ["Content-Type: text/html"], Data(Self.page.utf8))
        }
    }

    override func tearDown() {
        server = nil
        super.tearDown()
    }

    func testAnAgentTabOnStitchIsDrivenThroughItsPagesOwnProtocol() async throws {
        let tab = try await newAgentTab()
        let navigated = await client.callTool("navigate", ["tabId": tab, "url": "http://127.0.0.1:\(server.port)/"])
        XCTAssertFalse(navigated.isError, navigated.text)
        XCTAssertTrue(navigated.text.contains("Agent page"), navigated.text)
        XCTAssertNotNil(navigated.text.range(of: #"Timings from the navigation's start: request \d+ ms, response \d+ ms"#, options: .regularExpression),
                        navigated.text)
        let id = try XCTUnwrap(control.tabNumbers.first { $0.value == tab }?.key)
        XCTAssertNotNil(context.stitchTabs.view(for: id), "the agent's tab runs on Stitch, as the user's")

        // The agent's world shares the document, never the page's globals, and the page never sees the agent's.
        let script = await client.callTool("javascript_tool", [
            "tabId": tab, "action": "javascript_exec", "text": "window.agentMark = 1; [typeof pageSecret, document.querySelectorAll('button').length]"
        ])
        XCTAssertEqual(script.text, "[\n  \"undefined\",\n  1\n]")

        let found = await client.callTool("find", ["tabId": tab, "query": "Go"]).text
        let button = try XCTUnwrap(found.range(of: #"ref_\d+"#, options: .regularExpression).map { String(found[$0]) }, found)
        let clicked = await client.callTool("computer", ["tabId": tab, "action": "left_click", "ref": button])
        XCTAssertFalse(clicked.isError, clicked.text)
        let fetched = await pollUntil {
            await self.client.callTool("javascript_tool", ["tabId": tab, "action": "javascript_exec", "text": "document.title"]).text == "\"got 42\""
        }
        XCTAssertTrue(fetched, "a trusted click runs the page's handler")

        let console = await client.callTool("read_console_messages", ["tabId": tab])
        XCTAssertTrue(console.text.contains("[log] clicked undefined"), console.text)
        let network = await client.callTool("read_network_requests", ["tabId": tab, "urlPattern": "/data"])
        XCTAssertNotNil(network.text.range(of: #"GET 200 http://127\.0\.0\.1:\d+/data \(.*response \d+ ms, \d+ ms\)"#, options: .regularExpression),
                        network.text)

        let field = await client.callTool("find", ["tabId": tab, "query": "Name"]).text
        let input = try XCTUnwrap(field.range(of: #"ref_\d+"#, options: .regularExpression).map { String(field[$0]) }, field)
        _ = await client.callTool("computer", ["tabId": tab, "action": "left_click", "ref": input])
        let typed = await client.callTool("computer", ["tabId": tab, "action": "type", "text": "hi"])
        XCTAssertFalse(typed.isError, typed.text)
        _ = await client.callTool("computer", ["tabId": tab, "action": "key", "text": "Backspace"])
        let value = await client.callTool("javascript_tool", ["tabId": tab, "action": "javascript_exec", "text": "document.querySelector('input').value"])
        XCTAssertEqual(value.text, "\"h\"")
        // A Command chord runs its Edit menu command through the key's own commands.
        _ = await client.callTool("computer", ["tabId": tab, "action": "key", "text": "cmd+a"])
        _ = await client.callTool("computer", ["tabId": tab, "action": "type", "text": "ok"])
        let replaced = await client.callTool("javascript_tool", ["tabId": tab, "action": "javascript_exec", "text": "document.querySelector('input').value"])
        XCTAssertEqual(replaced.text, "\"ok\"")

        // An input call answers once the page handled it: the wheel has scrolled by then.
        let scrolled = await client.callTool("computer", ["tabId": tab, "action": "scroll", "coordinate": [100, 100]])
        XCTAssertFalse(scrolled.isError, scrolled.text)
        let offset = await client.callTool("javascript_tool", ["tabId": tab, "action": "javascript_exec", "text": "scrollY > 0"])
        XCTAssertEqual(offset.text, "true", scrolled.text)

        // The engine draws the unshown tab for its screenshot, at one pixel per point.
        let shot = await client.callTool("computer", ["tabId": tab, "action": "screenshot"])
        let image = try XCTUnwrap(shot.images.first.flatMap(NSBitmapImageRep.init(data:)), shot.text)
        XCTAssertEqual(image.pixelsWide, Int(AgentStitch.viewport.width))
        XCTAssertEqual(image.pixelsHigh, Int(AgentStitch.viewport.height))

        // Closing it makes no WebKit page for it, which would load its URL again.
        let loads = pageLoads.withLock { $0 }
        let closed = await client.callTool("tabs_close_mcp", ["tabId": tab])
        XCTAssertEqual(closed.text, "Closed tab \(tab)")
        XCTAssertNil(context.stitchTabs.view(for: id))
        XCTAssertNil(context.browserState.engine(tabId: id, spaceId: space.id))
        try await Task.sleep(for: .milliseconds(300))
        XCTAssertEqual(pageLoads.withLock { $0 }, loads)
    }

    func testAnUnshownAgentTabRunsItsScriptWhileHidden() async throws {
        let tab = try await newAgentTab()
        _ = await client.callTool("navigate", ["tabId": tab, "url": "http://127.0.0.1:\(server.port)/"])
        let id = try XCTUnwrap(control.tabNumbers.first { $0.value == tab }?.key)
        let view = try XCTUnwrap(context.stitchTabs.view(for: id), "the agent's tab runs on Stitch")
        XCTAssertNil(unsafe view.window, "the agent's tab is in no window")

        // Hidden as a WebKit tab in no window, the page still runs its timers: one answers within the call.
        let timer = await client.callTool("javascript_tool", [
            "tabId": tab, "action": "javascript_exec",
            "text": "await new Promise(done => setTimeout(() => done(document.visibilityState), 50))", "timeout": 10
        ])
        XCTAssertEqual(timer.text, "\"hidden\"")
    }

    func testWaitForAndPerformanceRunOnTheStitchPage() async throws {
        let tab = try await newAgentTab()
        _ = await client.callTool("navigate", ["tabId": tab, "url": "http://127.0.0.1:\(server.port)/"])
        let id = try XCTUnwrap(control.tabNumbers.first { $0.value == tab }?.key)
        XCTAssertNotNil(context.stitchTabs.view(for: id), "the agent's tab runs on Stitch")
        let started = await client.callTool("performance", ["tabId": tab, "action": "start"])
        XCTAssertFalse(started.isError, started.text)
        _ = await client.callTool("javascript_tool", [
            "tabId": tab, "action": "javascript_exec",
            "text": "setTimeout(() => { const spin = performance.now() + 30; while (performance.now() < spin); " +
                "document.body.append(Object.assign(document.createElement('p'), { id: 'late', textContent: 'Later' })) }, 200)"
        ])
        // The unshown tab's timers run between calls while the profile records.
        let waited = await client.callTool("wait_for", ["tabId": tab, "selector": "#late", "timeout": 5])
        XCTAssertFalse(waited.isError, waited.text)
        let stopped = await client.callTool("performance", ["tabId": tab, "action": "stop"])
        XCTAssertTrue(stopped.text.hasPrefix("Saved the CPU profile to "), stopped.text)
        XCTAssertTrue(stopped.text.contains("self time by function"), stopped.text)

        let metrics = await client.callTool("performance", ["tabId": tab, "action": "metrics"])
        XCTAssertTrue(metrics.text.contains("\"javaScriptHeapMB\""), metrics.text)
        XCTAssertTrue(metrics.text.contains("\"domNodes\""), metrics.text)
        let missing = await client.callTool("wait_for", ["tabId": tab, "text": "Never there", "timeout": 0.3])
        XCTAssertTrue(missing.text.contains(#""Never there" does not show after 0.3 s"#), missing.text)
    }
}
