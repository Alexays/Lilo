import XCTest
@testable import Lilo

@MainActor
final class AgentDevToolsTests: AgentToolTestCase {
    func testCommandOnABlankTabAsksForANavigationThenRunsOnThePage() async throws {
        let tab = try await newAgentTab()
        let blank = await client.callTool("devtools_command", [
            "tabId": tab, "method": "Runtime.evaluate", "params": ["expression": "1+1", "returnByValue": true]
        ])
        _ = await client.callTool("navigate", ["tabId": tab, "url": pageURL(showing: "<title>T</title><p>x</p>")])

        let reply = await client.callTool("devtools_command", [
            "tabId": tab, "method": "Runtime.evaluate", "params": ["expression": "6*7", "returnByValue": true]
        ])

        // A blank tab has no page until its first navigation.
        XCTAssertTrue(blank.isError, blank.text)
        XCTAssertTrue(blank.text.contains("navigate it first"), blank.text)
        XCTAssertFalse(reply.isError, reply.text)
        XCTAssertTrue(reply.text.contains("42"), reply.text)
    }

    func testProtocolErrorReachesTheAgent() async throws {
        let tab = try await agentTab(showing: "<p>x</p>")

        let reply = await client.callTool("devtools_command", ["tabId": tab, "method": "Page.nope"])

        XCTAssertTrue(reply.isError)
        XCTAssertTrue(reply.text.contains("Page.nope"), reply.text)
    }

    func testEventsKeepOnlyTrackedDomains() async throws {
        let tab = try await agentTab(showing: "<p>x</p>")
        _ = await client.callTool("devtools_command", ["tabId": tab, "method": "Runtime.enable"])

        _ = try await js("console.log('hi from page')", tab: tab)
        let prefix = "Runtime.consoleAPICalled"
        await pollUntil { await self.client.callTool("devtools_events", ["tabId": tab, "prefix": prefix]).text.contains("hi from page") }
        let console = await client.callTool("devtools_events", ["tabId": tab, "prefix": prefix])
        let network = await client.callTool("devtools_events", ["tabId": tab, "prefix": "Network."])

        XCTAssertTrue(console.text.contains("hi from page"), console.text)
        XCTAssertEqual(network.text, "No events")
    }

    func testReleaseClosesTheSession() async throws {
        let tab = try await agentTab(showing: "<p>x</p>")
        _ = await client.callTool("devtools_command", ["tabId": tab, "method": "Runtime.enable"])
        XCTAssertNotNil(try view(forTab: tab).agentSession)

        try release(tab)

        XCTAssertNil(try view(forTab: tab).agentSession)
    }

    // MARK: - Cookies and emulation

    func testCookiesSetAndGetHttpOnly() async throws {
        let (tab, server) = try await served("<p>index</p>")

        let set = await client.callTool("cookies", ["tabId": tab, "action": "set",
                                                    "cookie": ["name": "secret", "value": "42", "domain": "127.0.0.1", "httpOnly": true]])
        let got = await client.callTool("cookies", ["tabId": tab, "action": "get", "url": "http://127.0.0.1:\(server.port)/"])
        _ = await client.callTool("navigate", ["tabId": tab, "url": "127.0.0.1:\(server.port)/"])
        let pageCookies = try await js("document.cookie", tab: tab) as? String

        XCTAssertFalse(set.isError, set.text)
        XCTAssertTrue(got.text.contains(#""name":"secret""#), got.text)
        XCTAssertTrue(got.text.contains(#""httpOnly":true"#), got.text)
        XCTAssertFalse(pageCookies?.contains("secret") ?? true, "an HttpOnly cookie stays out of document.cookie")
    }

    func testCookiesReachOnlyTheSitesOfTheAgentsTabs() async throws {
        let (tab, _) = try await served("<p>index</p>")
        _ = await client.callTool("cookies", ["tabId": tab, "action": "set", "cookie": ["name": "other", "value": "1", "domain": "example.org"]])

        let got = await client.callTool("cookies", ["tabId": tab, "action": "get", "domain": "example.org"])
        let cleared = await client.callTool("cookies", ["tabId": tab, "action": "clear", "domain": "example.org"])

        XCTAssertFalse(got.text.contains("other"), got.text)
        XCTAssertEqual(cleared.text, "Deleted 0 cookies")
    }

    func testCookiesClearNeedsADomain() async throws {
        let tab = try await newAgentTab()

        let reply = await client.callTool("cookies", ["tabId": tab, "action": "clear"])

        XCTAssertTrue(reply.isError)
    }

    /// Each override reaches the page, the user agent from the next load on, and a reset undoes them all.
    func testEmulateAppliesEachOverrideAndResetRestoresEverything() async throws {
        let (tab, server) = try await served("<p>index</p>")
        let userAgent = try await js("navigator.userAgent", tab: tab) as? String
        let ratio = try await js("devicePixelRatio", tab: tab) as? NSNumber

        let emulated = await client.callTool("emulate", [
            "tabId": tab, "userAgent": "AgentUA/1", "deviceScaleFactor": 3, "colorScheme": "dark", "media": "print"
        ])
        await pollUntil { (try? await self.js("devicePixelRatio", tab: tab)) as? NSNumber == 3 }

        let emulatedRatio = try await js("devicePixelRatio", tab: tab) as? NSNumber
        let prefersDark = try await js("matchMedia('(prefers-color-scheme: dark)').matches", tab: tab) as? Bool
        let printsAsPrint = try await js("matchMedia('print').matches", tab: tab) as? Bool
        _ = await client.callTool("navigate", ["tabId": tab, "url": "127.0.0.1:\(server.port)/"])
        let emulatedUserAgent = try await js("navigator.userAgent", tab: tab) as? String
        XCTAssertTrue(emulated.text.contains(#""deviceScaleFactor":3"#), emulated.text)
        XCTAssertEqual(emulatedRatio?.doubleValue, 3)
        XCTAssertEqual(prefersDark, true)
        XCTAssertEqual(printsAsPrint, true)
        XCTAssertEqual(emulatedUserAgent, "AgentUA/1")

        let reply = await client.callTool("emulate", ["tabId": tab, "reset": true])
        _ = await client.callTool("navigate", ["tabId": tab, "url": "127.0.0.1:\(server.port)/"])

        XCTAssertEqual(reply.text, "No emulation")
        let shownUserAgent = try await js("navigator.userAgent", tab: tab) as? String
        XCTAssertEqual(shownUserAgent, userAgent)
        let shownRatio = try await js("devicePixelRatio", tab: tab) as? NSNumber
        XCTAssertEqual(shownRatio, ratio)
        let printsAfterReset = try await js("matchMedia('print').matches", tab: tab) as? Bool
        XCTAssertEqual(printsAfterReset, false)
    }

    func testEmulationEndsWithTheTab() async throws {
        let tab = try await agentTab(showing: "<p>x</p>")
        let ratio = try await js("devicePixelRatio", tab: tab) as? NSNumber
        _ = await client.callTool("emulate", ["tabId": tab, "deviceScaleFactor": 3, "media": "print"])

        try release(tab)

        let shownRatio = try await js("devicePixelRatio", tab: tab) as? NSNumber
        XCTAssertEqual(shownRatio, ratio)
        let printsAsPrint = try await js("matchMedia('print').matches", tab: tab) as? Bool
        XCTAssertEqual(printsAsPrint, false)
    }

    func testEmulateReachesTheNewPageAfterAProfileSwitch() async throws {
        let tab = try await agentTab(showing: "<p>x</p>")
        _ = await client.callTool("emulate", ["tabId": tab, "media": "print"])
        await switchToUserProfile()

        let reply = await client.callTool("emulate", ["tabId": tab, "deviceScaleFactor": 3])

        XCTAssertFalse(reply.isError, reply.text)
        let ratio = try await js("devicePixelRatio", tab: tab) as? NSNumber
        XCTAssertEqual(ratio, 3, "the tab's page in the new profile is the one emulated")
    }

    // MARK: - Performance

    func testMetricsReportTimingsDomAndHeap() async throws {
        let tab = try await agentTab(showing: "<p>one</p><p>two</p>")

        let reply = await client.callTool("performance", ["tabId": tab, "action": "metrics"])

        XCTAssertFalse(reply.isError, reply.text)
        for key in ["navigation", "domNodes", "javaScriptHeapMB", "visibility", "entryTypesUnsupported"] {
            XCTAssertTrue(reply.text.contains(#""\#(key)""#), reply.text)
        }
    }

    func testMetricsSayWhichEntriesTheEngineNeverReports() async throws {
        let tab = try await agentTab(showing: "<p>one</p>")
        let supported = try await js("PerformanceObserver.supportedEntryTypes", tab: tab) as? [String] ?? []

        let reply = await client.callTool("performance", ["tabId": tab, "action": "metrics"])

        XCTAssertFalse(reply.isError, reply.text)
        for type in ["largest-contentful-paint", "layout-shift", "longtask"] where !supported.contains(type) {
            XCTAssertTrue(reply.text.contains(#""\#(type)""#), "a null metric comes with its reason: \(reply.text)")
        }
    }

    func testProfileWritesFileAndSummary() async throws {
        let tab = try await agentTab(showing: """
            <script>function hotLoop() { const t = performance.now(); while (performance.now() - t < 200) {} }</script>
            """)
        _ = await client.callTool("performance", ["tabId": tab, "action": "start"])

        _ = try await js("window.ran = false; setTimeout(() => { hotLoop(); window.ran = true }, 0); 0", tab: tab)
        await pollUntil { (try? await self.js("window.ran", tab: tab)) as? Bool == true }
        let reply = await client.callTool("performance", ["tabId": tab, "action": "stop"])

        XCTAssertFalse(reply.isError, reply.text)
        let path = try XCTUnwrap(reply.text.split(separator: "\n").first?.components(separatedBy: " to ").last)
        XCTAssertTrue(FileManager.default.fileExists(atPath: path), path)
        XCTAssertTrue(reply.text.contains("hotLoop"), reply.text)
    }

    func testStopWithoutStartFails() async throws {
        let tab = try await agentTab(showing: "<p>x</p>")

        let reply = await client.callTool("performance", ["tabId": tab, "action": "stop"])

        XCTAssertTrue(reply.isError)
        XCTAssertTrue(reply.text.contains("start"), reply.text)
    }

    // MARK: - Lifecycle edges

    func testCallRacingReleaseLeavesNoOverride() async throws {
        let tab = try await agentTab(showing: "<p>x</p>")
        let ratio = try await js("devicePixelRatio", tab: tab) as? NSNumber

        async let reply = client.callTool("emulate", ["tabId": tab, "deviceScaleFactor": 3])
        try await Task.sleep(for: .milliseconds(20))
        try release(tab)
        _ = await reply

        // Whether the call ended before the release or failed with it, the release undid it.
        XCTAssertNil(try view(forTab: tab).agentSession)
        let shownRatio = try await js("devicePixelRatio", tab: tab) as? NSNumber
        XCTAssertEqual(shownRatio, ratio)
    }

    // MARK: - Edge inputs

    func testEmulateRejectsBeforeApplying() async throws {
        let tab = try await agentTab(showing: "<p>x</p>")
        let ratio = try await js("devicePixelRatio", tab: tab) as? NSNumber

        let reply = await client.callTool("emulate", ["tabId": tab, "deviceScaleFactor": 3, "media": "print", "colorScheme": "blue"])

        XCTAssertTrue(reply.isError, reply.text)
        let shownRatio = try await js("devicePixelRatio", tab: tab) as? NSNumber
        let printsAsPrint = try await js("matchMedia('print').matches", tab: tab) as? Bool
        XCTAssertEqual(shownRatio, ratio)
        XCTAssertEqual(printsAsPrint, false)
    }

    func testNullLimitsKeepTheDefaults() async throws {
        let (tab, server) = try await served("<p>hello index</p>")
        _ = await client.callTool("devtools_command", ["tabId": tab, "method": "Runtime.enable"])
        // Fetched by the page: Stitch logs no request of a navigation.
        _ = try await js("fetch('/').then(response => response.text())", tab: tab)

        let response = await client.callTool("network_response", ["tabId": tab, "url": "http://127.0.0.1:\(server.port)/", "max_chars": NSNull()])
        _ = try await js("console.log('logged')", tab: tab)
        let prefix = "Runtime.consoleAPICalled"
        await pollUntil {
            await self.client.callTool("devtools_events", ["tabId": tab, "prefix": prefix, "limit": NSNull()]).text.contains("logged")
        }
        let events = await client.callTool("devtools_events", ["tabId": tab, "prefix": prefix, "limit": NSNull()])

        XCTAssertTrue(response.text.contains("hello index"), response.text)
        XCTAssertTrue(events.text.contains("logged"), events.text)
    }

    func testCookiesClearRefusesATopLevelDomain() async throws {
        let tab = try await newAgentTab()

        let reply = await client.callTool("cookies", ["tabId": tab, "action": "clear", "domain": "com"])

        XCTAssertTrue(reply.isError, reply.text)
    }

    func testReleaseDropsTheAgentsMocks() async throws {
        let (tab, server) = try await served("<p>index</p>")
        _ = await mock(tab, ["urlPattern": "/api/user", "response": ["body": "mocked"]])

        try release(tab)
        let body = try await page("return await (await fetch('/api/user')).text()", tab: tab)

        XCTAssertEqual(body as? String, "missing")
        _ = server
    }
}

/// The network tools: mocks, held requests and the responses an agent reads back.
@MainActor
final class AgentNetworkToolsTests: AgentToolTestCase {

    func testMockAnswersFetch() async throws {
        let (tab, server) = try await served("<p>index</p>")
        let added = await mock(tab, ["urlPattern": "/api/user", "response": ["status": 201, "body": #"{"name":"mock"}"#, "mimeType": "application/json"]])
        XCTAssertFalse(added.isError, added.text)

        let result = try await page("const r = await fetch('/api/user'); return r.status + ' ' + await r.text()", tab: tab)

        XCTAssertEqual(result as? String, #"201 {"name":"mock"}"#)
        _ = server
    }

    func testMockErrorFailsTheRequest() async throws {
        let (tab, server) = try await served("<p>index</p>")
        _ = await mock(tab, ["urlPattern": "/api/broken", "error": "General"])

        let result = try await page("try { await fetch('/api/broken'); return 'loaded' } catch { return 'failed' }", tab: tab)

        XCTAssertEqual(result as? String, "failed")
        _ = server
    }

    func testModifyRewritesTheRequest() async throws {
        let (tab, server) = try await served("<p>the index</p>")
        _ = await mock(tab, ["urlPattern": "/nope$", "modify": ["url": "http://127.0.0.1:\(server.port)/"]])

        let result = try await page("return await (await fetch('/nope')).text()", tab: tab)

        XCTAssertEqual(result as? String, "<p>the index</p>")
    }

    func testResponseStageReplacesRealResponse() async throws {
        let (tab, server) = try await served("<p>index</p>")
        _ = await mock(tab, ["urlPattern": "/real$", "stage": "response", "response": ["status": 200, "body": "replaced"]])

        let result = try await page("const r = await fetch('/real'); return r.status + ' ' + await r.text()", tab: tab)

        XCTAssertEqual(result as? String, "200 replaced")
        _ = server
    }

    func testDelayHoldsTheRequest() async throws {
        let (tab, server) = try await served("<p>index</p>")
        _ = await mock(tab, ["urlPattern": "/slow$", "delayMs": 400])

        let result = try await page("const t = performance.now(); const r = await fetch('/slow'); return [r.status, performance.now() - t]", tab: tab)

        let values = try XCTUnwrap(result as? [NSNumber])
        XCTAssertEqual(values[0].intValue, 404, "the real response comes through")
        XCTAssertGreaterThanOrEqual(values[1].doubleValue, 400)
        _ = server
    }

    func testMockMatchesOnlyItsMethods() async throws {
        let (tab, server) = try await served("<p>index</p>")
        _ = await mock(tab, ["urlPattern": "/api/search", "methods": ["post"]])
        _ = await mock(tab, ["urlPattern": "/api/", "methods": ["POST", "DELETE"], "error": "AccessControl"])
        let run = { (path: String, method: String) in
            try await self.page("try { return (await fetch('\(path)', { method: '\(method)' })).status } catch { return 'blocked' }", tab: tab)
        }

        let read = try await run("/api/items", "GET")
        let write = try await run("/api/items", "POST")
        let allowed = try await run("/api/search", "POST")

        XCTAssertEqual("\(read ?? "")", "404", "a GET reaches the server")
        XCTAssertEqual(write as? String, "blocked")
        XCTAssertEqual("\(allowed ?? "")", "404", "the rule before lets this POST through")
        _ = server
    }

    func testBodyJsonMocksOneGraphQLOperation() async throws {
        let (tab, server) = try await served("<p>index</p>")
        let added = await mock(tab, [
            "urlPattern": "/graphql$", "bodyJson": ["operationName": "^GetUser$"], "response": ["body": #"{"data":{"user":"mock"}}"#, "mimeType": "application/json"]
        ])
        XCTAssertFalse(added.isError, added.text)
        let post = "return await (await fetch('/graphql', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body })).text()"
        let run = { (body: String) in
            try await self.page("const body = \(AgentTools.json(body))\n\(post)", tab: tab)
        }

        let mocked = try await run(#"{"operationName":"GetUser","query":"query GetUser { user { name } }"}"#)
        let other = try await run(#"{"operationName":"GetUsers","query":"query GetUsers { users { name } }"}"#)
        let batch = try await run(#"[{"operationName":"GetTeam"},{"operationName":"GetUser"}]"#)

        XCTAssertEqual(mocked as? String, #"{"data":{"user":"mock"}}"#)
        XCTAssertEqual(other as? String, "missing", "another operation reaches the server")
        XCTAssertEqual(batch as? String, #"{"data":{"user":"mock"}}"#, "a batch matches by any of its operations")
        _ = server
    }

    func testBodyJsonBlocksMutationsWhileQueriesPassOverFetchAndXHR() async throws {
        let (tab, server) = try await served("<p>index</p>")
        _ = await mock(tab, ["urlPattern": "/graphql$", "bodyJson": ["query": #"^\s*mutation\b"#], "error": "AccessControl"])

        let result = try await page("""
            const send = (via, query) => via === 'fetch'
              ? fetch('/graphql', { method: 'POST', body: JSON.stringify({ query }) }).then(r => r.status, () => 'blocked')
              : new Promise(done => {
                  const xhr = new XMLHttpRequest()
                  xhr.open('POST', '/graphql')
                  xhr.onload = () => done(xhr.status)
                  xhr.onerror = () => done('blocked')
                  xhr.send(JSON.stringify({ query }))
                })
            return [
              await send('fetch', '  mutation Rename { rename(name: "x") }'), await send('fetch', 'query Me { me }'),
              await send('xhr', 'mutation Delete { delete }'), await send('xhr', '{ me }')
            ].join(' ')
            """, tab: tab)

        XCTAssertEqual(result as? String, "blocked 404 blocked 404")
        _ = server
    }

    func testBodyPatternMatchesXHRBeaconsAndFormPosts() async throws {
        let (tab, server) = try await served("<iframe name=target></iframe>")
        _ = await mock(tab, ["urlPattern": "/track$", "bodyPattern": #"event\W{1,3}signup"#, "response": ["body": "seen"]])

        let result = try await page("""
            const xhr = body => new Promise(done => {
              const request = new XMLHttpRequest()
              request.open('POST', '/track')
              request.onload = () => done(request.responseText)
              request.send(body)
            })
            const signup = await xhr('{"event":"signup"}')
            const view = await xhr('{"event":"view"}')
            navigator.sendBeacon('/track', '{"event":"signup"}')
            const form = Object.assign(document.createElement('form'), { method: 'post', action: '/track', target: 'target' })
            form.append(Object.assign(document.createElement('input'), { name: 'event', value: 'signup' }))
            document.body.append(form)
            const frame = document.querySelector('iframe')
            await new Promise(done => { frame.onload = done; form.submit() })
            return [signup, view, frame.contentDocument.body.textContent].join(' ')
            """, tab: tab)
        let counted = await pollUntil {
            await self.client.callTool("network_mock", ["tabId": tab, "action": "list"]).text.contains(#""hits":3"#)
        }

        XCTAssertEqual(result as? String, "seen missing seen")
        XCTAssertTrue(counted, "the XHR, the beacon and the form post each hit the rule")
        _ = server
    }

    func testInvalidRegexIsRejected() async throws {
        let (tab, server) = try await served("<p>index</p>")

        let reply = await mock(tab, ["urlPattern": "(", "response": ["body": "x"]])

        XCTAssertTrue(reply.isError, reply.text)
        _ = server
    }

    func testListAndRemoveRules() async throws {
        let (tab, server) = try await served("<p>index</p>")
        _ = await mock(tab, ["urlPattern": "/first", "response": ["body": "1"]])
        _ = await mock(tab, ["urlPattern": "/second", "error": "Timeout"])
        _ = try await page("await fetch('/first'); return 1", tab: tab)

        let listed = await client.callTool("network_mock", ["tabId": tab, "action": "list"])
        _ = await client.callTool("network_mock", ["tabId": tab, "action": "remove", "id": 1])
        let afterRemove = await client.callTool("network_mock", ["tabId": tab, "action": "list"])
        _ = await client.callTool("network_mock", ["tabId": tab, "action": "clear"])
        let afterClear = await client.callTool("network_mock", ["tabId": tab, "action": "list"])

        XCTAssertTrue(listed.text.contains("/first") && listed.text.contains("/second"), listed.text)
        XCTAssertTrue(listed.text.contains(#""hits":1"#), listed.text)
        XCTAssertFalse(afterRemove.text.contains("/first"), afterRemove.text)
        XCTAssertEqual(afterClear.text, "[]")
        _ = server
    }

    func testReleaseContinuesHeldRequests() async throws {
        let (tab, server) = try await served("<p>index</p>")
        _ = await mock(tab, ["urlPattern": "/held$", "delayMs": 10000])
        _ = try await js("window.done = null; fetch('/held').then(r => { window.done = r.status }); 0", tab: tab)
        let held = await pollUntil { await self.client.callTool("network_mock", ["tabId": tab, "action": "list"]).text.contains(#""hits":1"#) }
        XCTAssertTrue(held)

        try release(tab)
        // Well under the mock's 10 s delay: only the release answers this soon.
        await pollUntil(timeout: 5) { (try? await self.js("window.done", tab: tab)) is NSNumber }

        let status = try await js("window.done", tab: tab)
        XCTAssertEqual((status as? NSNumber)?.intValue, 404, "released with the tab, not after the 10 s delay")
        _ = server
    }

    func testResponseReturnsHeadersAndBody() async throws {
        let (tab, server) = try await served("<p>hello index</p>")
        // Fetched by the page: Stitch logs no request of a navigation.
        _ = try await page("await (await fetch('/')).text(); return 1", tab: tab)

        let reply = await client.callTool("network_response", ["tabId": tab, "url": "http://127.0.0.1:\(server.port)/"])

        XCTAssertFalse(reply.isError, reply.text)
        XCTAssertTrue(reply.text.contains(#""status":200"#), reply.text)
        XCTAssertTrue(reply.text.contains("Content-Type"), reply.text)
        XCTAssertTrue(reply.text.contains("hello index"), reply.text)
    }

    func testResponseCutsLongBodies() async throws {
        let (tab, server) = try await served(String(repeating: "a", count: 5000))
        // Fetched by the page: Stitch logs no request of a navigation.
        _ = try await page("await (await fetch('/')).text(); return 1", tab: tab)

        let reply = await client.callTool("network_response", ["tabId": tab, "url": "http://127.0.0.1:\(server.port)/", "max_chars": 10])

        let object = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(reply.text.utf8)) as? [String: Any], reply.text)
        XCTAssertEqual(object["body"] as? String, String(repeating: "a", count: 10))
        XCTAssertEqual(object["bodyTruncated"] as? Bool, true)
    }

    func testAnUnknownResponseAsksToReload() async throws {
        let (tab, server) = try await served("<p>index</p>")

        let reply = await client.callTool("network_response", ["tabId": tab, "url": "/never-requested"])

        XCTAssertTrue(reply.isError)
        XCTAssertTrue(reply.text.contains("reload"), reply.text)
        _ = server
    }

    func testMocksAndEmulationSurviveCrossSiteNavigation() async throws {
        let (tab, server) = try await served("<p>index</p>")
        _ = await mock(tab, ["urlPattern": "/api/user", "response": ["body": "mocked"]])
        _ = await client.callTool("emulate", ["tabId": tab, "media": "print"])

        _ = await client.callTool("navigate", ["tabId": tab, "url": "localhost:\(server.port)/"])
        let body = try await page("return await (await fetch('/api/user')).text()", tab: tab)
        let printsAsPrint = try await js("matchMedia('print').matches", tab: tab) as? Bool

        XCTAssertEqual(body as? String, "mocked")
        XCTAssertEqual(printsAsPrint, true)
    }

    func testResponseReportsSizeAndDecodesItsCharset() async throws {
        let server = try await TinyHTTPServer(index: "<p>caf\u{e9}</p>", contentType: "text/html; charset=iso-8859-1", encoding: .isoLatin1)
        let tab = try await newAgentTab()
        _ = await client.callTool("navigate", ["tabId": tab, "url": "127.0.0.1:\(server.port)/"])
        // Fetched by the page: Stitch logs no request of a navigation.
        _ = try await page("await (await fetch('/')).text(); return 1", tab: tab)

        let reply = await client.callTool("network_response", ["tabId": tab, "url": "http://127.0.0.1:\(server.port)/"])

        XCTAssertTrue(reply.text.contains("caf\u{e9}"), reply.text)
        XCTAssertTrue(reply.text.contains(#""size""#), reply.text)
    }

    func testResponseListsEveryMatchingRequestWithTimingsAndBodies() async throws {
        let (tab, server) = try await served("<p>index</p>")
        _ = try await page("for (const id of [1, 2]) await fetch('/resolve', { method: 'POST', body: `widget-${id}` }); return 1", tab: tab)

        let reply = await client.callTool("network_response", ["tabId": tab, "url": "/resolve", "method": "post", "all": true])

        let list = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(reply.text.utf8)) as? [[String: Any]], reply.text)
        XCTAssertEqual(list.map { $0["requestBody"] as? String }, ["widget-1", "widget-2"])
        // The session hears of the last request a moment after the page: the first one is complete.
        XCTAssertNotNil(list.first?["ttfbMs"] as? Int, reply.text)
        XCTAssertNotNil(list.first?["durationMs"] as? Int, reply.text)
        XCTAssertNotNil(list.last?["startMs"] as? Int, reply.text)
        XCTAssertEqual(list.first?["body"] as? String, "missing")
        _ = server
    }

    func testResponseSavesAHar() async throws {
        let (tab, server) = try await served("<p>index</p>")
        _ = try await page("await fetch('/one'); return 1", tab: tab)

        let reply = await client.callTool("network_response", ["tabId": tab, "har": true])

        let path = try XCTUnwrap(reply.text.components(separatedBy: " to ").last)
        let har = try JSONSerialization.jsonObject(with: try Data(contentsOf: URL(fileURLWithPath: path))) as? [String: Any]
        let entries = (har?["log"] as? [String: Any])?["entries"] as? [[String: Any]] ?? []
        XCTAssertTrue(entries.contains { ($0["request"] as? [String: Any])?["url"] as? String == "http://127.0.0.1:\(server.port)/one" }, reply.text)
    }

    func testNetworkTimingsHoldWhileThePageIsBusy() async throws {
        let server = try await TinyHTTPServer { request in
            if request.hasPrefix("GET /slow") { Thread.sleep(forTimeInterval: 0.15) }
            return ("200 OK", ["Content-Type: text/plain"], Data(String(repeating: "x", count: 100_000).utf8))
        }
        let tab = try await newAgentTab()
        _ = await client.callTool("navigate", ["tabId": tab, "url": "127.0.0.1:\(server.port)/"])
        // The page's thread stays busy while the response comes: its event reaches the session late.
        _ = try await page("fetch('/slow'); const t = performance.now(); while (performance.now() - t < 400) {}; return 1", tab: tab)
        await pollUntil {
            let text = await self.client.callTool("network_response", ["tabId": tab, "url": "/slow", "max_chars": 10]).text
            return ((try? JSONSerialization.jsonObject(with: Data(text.utf8))) as? [String: Any])?["durationMs"] is Int
        }

        let reply = await client.callTool("network_response", ["tabId": tab, "url": "/slow", "max_chars": 10])

        let object = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(reply.text.utf8)) as? [String: Any], reply.text)
        let ttfb = try XCTUnwrap(object["ttfbMs"] as? Int, reply.text)
        let duration = try XCTUnwrap(object["durationMs"] as? Int, reply.text)
        XCTAssertGreaterThanOrEqual(ttfb, 140, reply.text)
        XCTAssertLessThanOrEqual(ttfb, duration, reply.text)
        XCTAssertLessThan(duration, 380, "the network's end, not when the busy page heard of it: \(reply.text)")
    }

    func testARequestIdFromTheListReadsThatRequest() async throws {
        let (tab, server) = try await served("<p>index</p>")
        for path in ["/first", "/second", "/third"] { _ = try await page("await fetch('\(path)'); return 1", tab: tab) }
        await pollUntil { await self.client.callTool("read_network_requests", ["tabId": tab, "urlPattern": "/second"]).text.contains(" 404 ") }

        let list = await client.callTool("read_network_requests", ["tabId": tab, "urlPattern": "/second"])
        let line = try XCTUnwrap(list.text.split(separator: "\n").first { $0.contains("/second") }, list.text)
        let id = try XCTUnwrap(line.split(separator: " ").first.map(String.init), list.text)
        let detail = await client.callTool("read_network_requests", ["tabId": tab, "requestId": id])
        let same = await client.callTool("network_response", ["tabId": tab, "requestId": id])

        XCTAssertTrue(detail.text.contains("/second") && detail.text.contains(#""body":"missing""#), detail.text)
        let object = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(same.text.utf8)) as? [String: Any], same.text)
        XCTAssertEqual(object["requestId"] as? String, id)
        XCTAssertEqual(object["url"] as? String, "http://127.0.0.1:\(server.port)/second")
    }

    func testResponseCanLeaveTheResponseBodyOut() async throws {
        let (tab, server) = try await served("<p>index</p>")
        _ = try await page("await fetch('/save', { method: 'POST', body: 'payload' }); return 1", tab: tab)

        let reply = await client.callTool("network_response", ["tabId": tab, "url": "/save", "responseBody": false])

        XCTAssertTrue(reply.text.contains(#""requestBody":"payload""#), reply.text)
        XCTAssertFalse(reply.text.contains("missing"), reply.text)
        _ = server
    }

    func testMockServesAFolderFreshOnEachRequest() async throws {
        let (tab, server) = try await served("<p>index</p>")
        let dist = FileManager.default.temporaryDirectory.appending(path: "lilo-dist-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dist.appending(path: "assets"), withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dist) }
        try Data("one()".utf8).write(to: dist.appending(path: "assets/app.js"))
        let added = try await mockFile(tab, ["urlPattern": "/assets/([^?]*)", "response": ["path": dist.path + "/assets/$1"]])
        XCTAssertFalse(added.isError, added.text)
        let fetch = { (path: String) in
            try await self.page("const r = await fetch('\(path)'); return r.status + ' ' + r.headers.get('Content-Type') + ' ' + await r.text()", tab: tab)
        }

        let first = try await fetch("/assets/app.js?v=1")
        try Data("two()".utf8).write(to: dist.appending(path: "assets/app.js"))
        let rebuilt = try await fetch("/assets/app.js")
        let missing = try await fetch("/assets/gone.js")
        let outside = try await fetch("/assets/..%2F..%2Fsecret")

        XCTAssertEqual(first as? String, "200 text/javascript one()")
        XCTAssertEqual(rebuilt as? String, "200 text/javascript two()")
        XCTAssertTrue((missing as? String)?.hasPrefix("404") == true, "\(missing ?? "")")
        XCTAssertTrue((outside as? String)?.hasPrefix("404") == true, "a path out of the folder is never read: \(outside ?? "")")
        _ = server
    }

    func testADeniedMockFileNeedsTheUserAndServesNothing() async throws {
        let (tab, server) = try await served("<p>index</p>")
        let file = FileManager.default.temporaryDirectory.appending(path: "lilo-secret-\(UUID().uuidString.prefix(6)).txt")
        try Data("secret".utf8).write(to: file)
        defer { try? FileManager.default.removeItem(at: file) }

        let added = try await mockFile(tab, ["urlPattern": "/leak", "response": ["path": file.path]], granted: false)
        let result = try await page("const r = await fetch('/leak'); return await r.text()", tab: tab)

        XCTAssertTrue(added.text.hasPrefix("[needs_user]"), added.text)
        XCTAssertNotEqual(result as? String, "secret")
        _ = server
    }
}

private extension AgentToolTestCase {
    /// Moves the tab out of the agent's folder, which ends the agent's session on its page.
    func release(_ tab: Int) throws {
        let id = try XCTUnwrap(control.tabNumbers.first { $0.value == tab }?.key)
        _ = try window.applyBrowserCommand(.moveSidebarItem(
            spaceId: try XCTUnwrap(agentsSpaceId), kind: .tab, itemId: id, parentFolderId: nil, section: .unpinned, insert: .index(0)
        ))
        control.refreshControlledTabs()
    }

    /// An agent tab showing `index` from a local server, kept alive by the caller.
    func served(_ index: String) async throws -> (tab: Int, server: TinyHTTPServer) {
        let server = try await TinyHTTPServer(index: index)
        let tab = try await newAgentTab()
        _ = await client.callTool("navigate", ["tabId": tab, "url": "127.0.0.1:\(server.port)/"])
        return (tab, server)
    }

    /// Runs `body` as an async function in the page, awaiting what it returns.
    func page(_ body: String, tab: Int) async throws -> Any? {
        try await js("(async () => {\n\(body)\n})()", tab: tab)
    }

    func mock(_ tab: Int, _ rule: [String: Any]) async -> (text: String, isError: Bool, images: [Data], meta: [String: Any]) {
        await client.callTool("network_mock", rule.merging(["tabId": tab, "action": "add"]) { $1 })
    }

    /// Adds a rule whose body comes from a local file, answering the user's question with `granted`.
    func mockFile(_ tab: Int, _ rule: [String: Any], granted: Bool = true) async throws -> (text: String, isError: Bool, images: [Data], meta: [String: Any]) {
        let adding = Task { await mock(tab, rule) }
        let asked = await pollUntil { !self.control.pendingConsentAnswers.isEmpty }
        XCTAssertTrue(asked, "the user allows the file first")
        control.answerConsent(try XCTUnwrap(control.pendingConsentAnswers.keys.first), granted: granted)
        return await adding.value
    }
}
