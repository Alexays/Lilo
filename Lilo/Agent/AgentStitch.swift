import AppKit
import StitchC

/// An agent's session on a Stitch tab's page: the page's own inspector session, shared with DevTools, opened on the
/// agent's first use of the tab and closed with its page. Its scripts run in an isolated world of the page, which the
/// page's script never sees; the console and the network come from the session's events.
@MainActor
final class AgentStitchSession {
    /// The agent's call ids, far above the DevTools front end's, under V8's 32-bit limit.
    static let firstCall = 1 << 30
    /// The requests kept, the oldest dropped first.
    static let maxRequests = 1000
    let page: StitchHostedPage
    private var nextCall = firstCall
    private var waiting: [Int: CheckedContinuation<[String: Any], Error>] = [:]
    /// The execution context of the agent's world in the current document, made on first use.
    private var world: Int?
    private var isClosed = false
    /// A CPU profile records, from performance start to stop.
    var isProfiling = false
    private(set) var console: [(level: String, text: String)] = []
    private(set) var requests: [Request] = []
    private var requestIndex: [String: Int] = [:]
    private(set) var lastNetworkActivity = ContinuousClock.now

    struct Request {
        let id: String
        var method: String
        var url: String
        var type: String
        /// Seconds on the session's clock.
        var started: Double
        var status: Int?
        var mimeType: String?
        /// From the start, in milliseconds, as the network had the response's head.
        var headersMs: Double?
        var ended: Double?
        var size: Int?
        var failure: String?
    }

    var pendingRequests: Int { requests.lazy.filter { $0.ended == nil }.count }

    init(page: StitchHostedPage) throws {
        self.page = page
        try page.openInspector()
    }

    func close() {
        guard !isClosed else { return }
        isClosed = true
        page.closeInspector()
        let calls = waiting.values
        waiting = [:]
        for call in calls { call.resume(throwing: AgentToolError("The tab's page went away")) }
    }

    /// Sends a call of the Chrome DevTools Protocol and waits for its result, or its error as an AgentToolError.
    func call(_ method: String, _ params: [String: Any] = [:], timeout: Duration = .seconds(30)) async throws -> [String: Any] {
        guard !isClosed else { throw AgentToolError("The tab's page went away") }
        let id = nextCall
        nextCall += 1
        let message = AgentTools.json(["id": id, "method": method, "params": params])
        let timer = Task { [weak self] in
            try await Task.sleep(for: timeout)
            self?.waiting.removeValue(forKey: id)?.resume(throwing: AgentToolError("The page did not answer \(method) in time"))
        }
        defer { timer.cancel() }
        return try await withCheckedThrowingContinuation { continuation in
            waiting[id] = continuation
            do {
                try page.sendInspector(message)
            } catch {
                waiting.removeValue(forKey: id)?.resume(throwing: AgentToolError("The tab's page could not be reached: \(error)"))
            }
        }
    }

    /// Takes a message of the session: true for a reply to the agent, which is its own; an event is noted and false.
    func received(_ message: String) -> Bool {
        if message.hasPrefix("{\"id\":") {
            guard let reply = Self.parse(message), let id = reply["id"] as? Int, id >= Self.firstCall else { return false }
            let call = waiting.removeValue(forKey: id)
            if let error = reply["error"] as? [String: Any] {
                call?.resume(throwing: AgentToolError(error["message"] as? String ?? "The page refused the call"))
            } else {
                // Parsed here for the caller alone: nothing else holds it.
                nonisolated(unsafe) let result = reply["result"] as? [String: Any] ?? [:]
                unsafe call?.resume(returning: result)
            }
            return true
        }
        // The most frequent event, which only says the network is busy.
        if message.contains("\"method\":\"Network.dataReceived\"") {
            lastNetworkActivity = .now
            return false
        }
        guard let event = Self.parse(message), let method = event["method"] as? String, let params = event["params"] as? [String: Any] else {
            return false
        }
        switch method {
        case "Runtime.consoleAPICalled":
            let type = params["type"] as? String ?? "log"
            let text = (params["args"] as? [[String: Any]] ?? []).map(Self.text).joined(separator: " ")
            note(["error": "error", "assert": "error", "warning": "warning"][type] ?? type, text)
        case "Runtime.exceptionThrown":
            let details = params["exceptionDetails"] as? [String: Any] ?? [:]
            note("error", Self.describe(details))
        case "Log.entryAdded":
            let entry = params["entry"] as? [String: Any] ?? [:]
            note(entry["level"] as? String ?? "log", entry["text"] as? String ?? "")
        case "Runtime.executionContextsCleared":
            // A new document: the console is the current page's, and the world is made again in it.
            world = nil
            console = []
        case "Runtime.executionContextDestroyed":
            if params["executionContextId"] as? Int == world { world = nil }
        case "Network.requestWillBeSent":
            networkEvent(params)
        case "Network.responseReceived", "Network.loadingFinished", "Network.loadingFailed":
            guard let id = params["requestId"] as? String, let at = requestIndex[id] else { break }
            lastNetworkActivity = .now
            let time = params["timestamp"] as? Double
            if method == "Network.responseReceived" {
                let response = params["response"] as? [String: Any] ?? [:]
                requests[at].status = response["status"] as? Int
                requests[at].mimeType = (response["mimeType"] as? String).flatMap { $0.isEmpty ? nil : $0 }
                requests[at].headersMs = (response["timing"] as? [String: Any])?["receiveHeadersEnd"] as? Double
            } else {
                requests[at].ended = time ?? requests[at].started
                requests[at].size = params["encodedDataLength"] as? Int
                requests[at].failure = params["errorText"] as? String
            }
        default: break
        }
        return false
    }

    private func note(_ level: String, _ text: String) {
        if console.count >= 1000 { console.removeFirst(500) }
        console.append((level, text))
    }

    private func networkEvent(_ params: [String: Any]) {
        guard let id = params["requestId"] as? String, let request = params["request"] as? [String: Any] else { return }
        lastNetworkActivity = .now
        let url = request["url"] as? String ?? ""
        if let at = requestIndex[id] {
            requests[at].url = url
            return
        }
        if requests.count >= Self.maxRequests {
            requests.removeFirst(Self.maxRequests / 2)
            requestIndex = Dictionary(uniqueKeysWithValues: requests.enumerated().map { ($1.id, $0) })
        }
        requestIndex[id] = requests.count
        requests.append(Request(
            id: id, method: request["method"] as? String ?? "GET", url: url, type: params["type"] as? String ?? "",
            started: params["timestamp"] as? Double ?? 0
        ))
    }

    /// The agent's world in the current document, made on first use.
    func worldContext() async throws -> Int {
        if let world { return world }
        let reply = try await call("Page.createIsolatedWorld", ["frameId": "", "worldName": "lilo-agent"])
        guard let context = reply["executionContextId"] as? Int else { throw AgentToolError("The page could not make the agent's world") }
        world = context
        return context
    }

    /// `body` with the world's context, once more in a new world when the document it ran in went away meanwhile.
    func inWorld(_ body: (Int) async throws -> [String: Any]) async throws -> [String: Any] {
        do {
            return try await body(try await worldContext())
        } catch let error as AgentToolError where error.message.contains("context") {
            world = nil
            return try await body(try await worldContext())
        }
    }

    /// The value of `expression` in the agent's world, its promise awaited.
    func evaluate(_ expression: String, timeout: Duration = .seconds(30)) async throws -> Any? {
        let reply = try await inWorld { context in
            try await call("Runtime.evaluate", [
                "expression": expression, "contextId": context, "returnByValue": true, "awaitPromise": true
            ], timeout: timeout)
        }
        if let details = reply["exceptionDetails"] as? [String: Any] { throw AgentToolError(Self.describe(details)) }
        let value = (reply["result"] as? [String: Any])?["value"]
        return value is NSNull ? nil : value
    }

    /// Calls a function of AgentPage.js in the agent's world, injecting the script first into a document that lacks it.
    func page(_ method: String, _ arguments: [String: Any] = [:], timeout: Duration = .seconds(30)) async throws -> Any? {
        let call = "window.__liloAgent ? window.__liloAgent[\(AgentTools.json(method))](\(AgentTools.json(arguments))) : '__lilo_missing'"
        let value = try await evaluate(call, timeout: timeout)
        guard value as? String == "__lilo_missing" else { return value }
        _ = try await evaluate(AgentTools.pageScript)
        return try await evaluate(call, timeout: timeout)
    }

    private static func parse(_ message: String) -> [String: Any]? {
        (try? JSONSerialization.jsonObject(with: Data(message.utf8))) as? [String: Any]
    }

    /// A console argument as the console shows it.
    private static func text(_ argument: [String: Any]) -> String {
        if argument["type"] as? String == "string", let value = argument["value"] as? String { return value }
        if let value = argument["value"], !(value is NSNull) { return AgentTools.json(value) }
        return argument["description"] as? String ?? argument["unserializableValue"] as? String ?? argument["type"] as? String ?? ""
    }

    static func describe(_ details: [String: Any]) -> String {
        (details["exception"] as? [String: Any])?["description"] as? String ?? details["text"] as? String ?? "The script threw"
    }
}

/// The agent's tools on a tab that runs on Stitch, over the page's own DevTools protocol; a tab on WebKit keeps
/// `AgentTools`' path.
@MainActor
enum AgentStitch {
    /// An unshown tab's viewport, as a WebKit agent tab's.
    static let viewport = NSSize(width: 1280, height: 800)

    /// The tab's session, opened on first use and made again for a new page.
    static func session(_ view: StitchTabView) throws -> AgentStitchSession {
        guard let page = view.page else { throw AgentToolError("The tab has no page yet: navigate it first") }
        if let session = view.agentSession, session.page === page { return session }
        view.agentSession?.close()
        let session = try AgentStitchSession(page: page)
        view.agentSession = session
        // Sent at once, answered in order before any later call: the console's past comes with Runtime.enable.
        for method in ["Runtime.enable", "Network.enable", "Log.enable"] { Task { _ = try? await session.call(method) } }
        return session
    }

    static func call(
        _ name: String, arguments: [String: Any], tab: Tab, view: StitchTabView, manager: TabManager?, session: AgentSession, control: AgentControl
    ) async throws -> [AgentContent] {
        switch name {
        case "navigate":
            return try await navigate(arguments, tab: tab, view: view, manager: manager, session: session, control: control)
        case "computer":
            return try await computer(arguments, tab: tab, view: view, session: session, control: control)
        case "javascript_tool":
            let seconds = min(max((arguments["timeout"] as? NSNumber)?.doubleValue ?? 55, 1), 600)
            return [.text(try await runJavaScript(arguments["text"] as? String ?? "", in: try self.session(view), timeout: .seconds(seconds)))]
        case "read_console_messages":
            var messages = view.agentSession?.console ?? []
            if arguments["onlyErrors"] as? Bool == true { messages = messages.filter { $0.level == "error" } }
            if let pattern = arguments["pattern"] as? String, !pattern.isEmpty { messages = messages.filter { $0.text.localizedCaseInsensitiveContains(pattern) } }
            let limit = Int(min(max(AgentInteractionTools.number(arguments["limit"]) ?? 50, 0), 200))
            let lines = messages.suffix(limit).map { "[\($0.level)] \($0.text)" }
            return [.text(lines.isEmpty ? "No console messages" : lines.joined(separator: "\n"))]
        case "read_network_requests":
            return [.text(try await networkReport(arguments, session: try self.session(view)))]
        case "read_page":
            var options: [String: Any] = ["filter": arguments["filter"] as? String ?? "all"]
            options["refId"] = arguments["ref_id"]
            options["depth"] = arguments["depth"]
            options["maxChars"] = arguments["max_chars"]
            options["viewport"] = arguments["viewport"]
            return [.text(try await self.session(view).page("readPage", options) as? String ?? "")]
        case "find":
            let matches = try await self.session(view).page("find", ["query": arguments["query"] as? String ?? ""]) as? [String] ?? []
            return [.text(matches.isEmpty ? "No element matches \"\(arguments["query"] as? String ?? "")\"" : matches.joined(separator: "\n"))]
        case "get_page_text":
            return [.text(try await self.session(view).page("text", ["maxChars": arguments["max_chars"] ?? 50000]) as? String ?? "")]
        case "form_input":
            let stitch = try self.session(view)
            _ = try? await stitch.page("snapshot")
            var reply = try await stitch.page("setValue", ["ref": arguments["ref"] as? String ?? "", "value": arguments["value"] ?? ""]) as? String ?? ""
            reply += "\n" + ((try? await stitch.page("delta") as? String).flatMap { $0.isEmpty ? nil : $0 } ?? "No page changes")
            return [.text(reply)]
        case "wait_for":
            return [.text(try await waitFor(arguments, view: view))]
        case "performance":
            return try await performance(arguments, view: view)
        case "devtools_command":
            // The page's own Chrome DevTools Protocol, the subset Stitch serves.
            guard let method = arguments["method"] as? String, !method.isEmpty else {
                throw AgentToolError("method is required: on a tab that runs on Stitch, commands are the Chrome DevTools Protocol's")
            }
            return [.text(AgentTools.json(try await self.session(view).call(method, arguments["params"] as? [String: Any] ?? [:])))]
        case "resize_window":
            guard let width = AgentInteractionTools.number(arguments["width"]), let height = AgentInteractionTools.number(arguments["height"]),
                  (100...16384).contains(width), (100...16384).contains(height) else {
                throw AgentToolError("width and height go from 100 to 16384")
            }
            guard unsafe view.window == nil else { throw AgentToolError("The tab is shown in a window, whose size it takes") }
            view.setFrameSize(NSSize(width: width, height: height))
            return [.text("Resized the viewport to \(Int(width))x\(Int(height))")]
        default:
            throw AgentToolError("\(name) is not available on a tab that runs on Stitch yet")
        }
    }

    // MARK: Navigation

    private static func navigate(
        _ arguments: [String: Any], tab: Tab, view: StitchTabView, manager: TabManager?, session: AgentSession, control: AgentControl
    ) async throws -> [AgentContent] {
        let target = (arguments["url"] as? String ?? "").trimmingCharacters(in: .whitespaces)
        let before = view.url
        switch target {
        case "back": view.goBack()
        case "forward": view.goForward()
        case "reload": view.reload()
        default:
            let hasScheme = target.contains("://") || ["about:", "data:"].contains { target.hasPrefix($0) }
            let isLocal = ["localhost", "127.0.0.1", "[::1]"].contains { target.hasPrefix($0) }
            guard !target.isEmpty, let url = URL(string: hasScheme ? target : (isLocal ? "http://" : "https://") + target) else {
                throw AgentToolError("Invalid URL: \(target)")
            }
            // A site the user keeps on WebKit loads there, as their own tabs of it do.
            if control.context?.stitchTabs.prefersWebKit(url) == true {
                if let manager { manager.load(url, inTab: tab.id) } else { control.context?.stitchTabs.forget(tab.id) }
                let (_, engine) = try control.agentTab(arguments["tabId"], session: session)
                if manager == nil { engine.loadURL(url) }
                await AgentTools.waitForLoad(engine, capture: control.captures[tab.id])
                return [.text("Navigated to \(engine.currentURL?.absoluteString ?? "") - \(engine.currentTitle ?? "") (on WebKit, as the user keeps this site)")]
            }
            view.load(url)
        }
        // A new tab's page is made once its session has the profile's cookies.
        let start = ContinuousClock.now
        while view.page == nil, ContinuousClock.now - start < .seconds(10) { try await Task.sleep(for: .milliseconds(20)) }
        let stitch = try self.session(view)
        let settled = await waitForLoad(view, stitch)
        try Task.checkCancellation()
        var reply = "Navigated to \(view.url?.absoluteString ?? "") - \(view.title)"
        if !view.failure.isEmpty { reply += "\nThe load failed: \(view.failure)" }
        if !settled {
            reply += "\nNote: the page was still loading or changing 5 s after its load: wait_for what you need before acting on it"
        }
        if target != "reload", view.url == before, ["back", "forward"].contains(target) || URL(string: target) != before {
            reply += "\nWarning: the URL did not change, the tab still shows the page it showed before"
        }
        // The engine's own timings of the document's navigation, from its start.
        let timings = try? await stitch.evaluate("""
            (() => {
              const n = performance.getEntriesByType('navigation')[0], p = performance.getEntriesByName('first-contentful-paint')[0]
              return n ? [n.requestStart, n.responseStart, p ? p.startTime : 0, n.loadEventEnd] : null
            })()
            """) as? [NSNumber]
        if let timings, timings.count == 4 {
            // The request starts at the navigation's start when the browser made it: 0 is its time once a response came.
            let shown = zip(["request", "response", "first contentful paint", "load"], timings).enumerated().map { index, step in
                let value = step.1.doubleValue
                let timed = value > 0 || (index == 0 && timings[1].doubleValue > 0)
                return "\(step.0) \(timed ? "\(Int(value.rounded())) ms" : "-")"
            }
            reply += "\nTimings from the navigation's start: " + shown.joined(separator: ", ")
        }
        let body = try? await stitch.evaluate(
            "/json|^text\\/plain/.test(document.contentType) ? document.body?.innerText.slice(0, 50000) ?? null : null"
        ) as? String
        return [.text(body.map { reply + "\n\n" + $0 } ?? reply)]
    }

    /// Waits for the page to settle, as `AgentTools.waitForLoad` does on WebKit: the engine done loading, no request
    /// in flight and the DOM still for a moment. Up to 30 s for the loads and 5 s past the last one; false past that.
    @discardableResult
    static func waitForLoad(_ view: StitchTabView, _ stitch: AgentStitchSession) async -> Bool {
        let start = ContinuousClock.now
        let deadline = start + .seconds(30)
        while !view.isLoading, !Task.isCancelled, ContinuousClock.now - start < .milliseconds(500) { try? await Task.sleep(for: .milliseconds(20)) }
        var settleBy: ContinuousClock.Instant?
        while ContinuousClock.now < deadline, !Task.isCancelled {
            if view.isLoading {
                settleBy = nil
                try? await Task.sleep(for: .milliseconds(50))
                continue
            }
            let limit = settleBy ?? min(ContinuousClock.now + .seconds(5), deadline)
            settleBy = limit
            guard ContinuousClock.now < limit else { return false }
            if stitch.pendingRequests > 0 {
                try? await Task.sleep(for: .milliseconds(50))
                continue
            }
            let maxMs = Int((limit - ContinuousClock.now) / .milliseconds(1))
            let quietMs = AgentTools.settleQuiet.dom / .milliseconds(1)
            let quiet = try? await stitch.evaluate(
                "(async (quietMs, maxMs) => { \(AgentTools.domQuietScript) })(\(quietMs), \(maxMs))", timeout: .milliseconds(maxMs + 1000)
            ) as? Bool
            guard quiet == true, !view.isLoading, stitch.pendingRequests == 0 else { continue }
            let idle = ContinuousClock.now - stitch.lastNetworkActivity
            if idle >= AgentTools.settleQuiet.network { return true }
            try? await Task.sleep(for: AgentTools.settleQuiet.network - idle)
        }
        return false
    }

    /// As wait_for on WebKit: the page's own check for a text, selector or role, the tab's URL for a url.
    private static func waitFor(_ arguments: [String: Any], view: StitchTabView) async throws -> String {
        let given = { (key: String) in (arguments[key] as? String).flatMap { $0.isEmpty ? nil : $0 } }
        let text = given("text"), selector = given("selector"), role = given("role"), name = given("name"), url = given("url")
        let state = arguments["state"] as? String ?? "visible"
        guard [text, selector, role, url].compactMap({ $0 }).count == 1 else { throw AgentToolError("one of text, selector, role or url is required") }
        guard ["visible", "hidden", "enabled"].contains(state) else { throw AgentToolError("state is visible, hidden or enabled") }
        guard state != "enabled" || selector != nil || role != nil else { throw AgentToolError("enabled needs a selector or a role") }
        guard url == nil || state == "visible" else { throw AgentToolError("url takes no state") }
        guard name == nil || role != nil else { throw AgentToolError("name needs a role") }
        let seconds = min(max((arguments["timeout"] as? NSNumber)?.doubleValue ?? 10, 0), 50)
        if let url {
            let parts = url.components(separatedBy: "*").map { NSRegularExpression.escapedPattern(for: $0) }
            let pattern = parts.count > 1 ? "^" + parts.joined(separator: ".*") + "$" : parts[0]
            let start = ContinuousClock.now
            // The page's script dies with its document: the tab's URL is read, only while the call waits.
            while true {
                if let current = view.url?.absoluteString, current.range(of: pattern, options: .regularExpression) != nil {
                    return "The URL is \(current) after \(Int((ContinuousClock.now - start) / .milliseconds(1))) ms"
                }
                guard ContinuousClock.now - start < .seconds(seconds) else { break }
                try await Task.sleep(for: .milliseconds(50))
            }
            throw AgentToolError(unsafe "The URL is still \(view.url?.absoluteString ?? "") after \(String(format: "%g", seconds)) s")
        }
        var options: [String: Any] = ["state": state, "timeoutMs": seconds * 1000]
        options["text"] = text
        options["selector"] = selector
        options["role"] = role
        options["name"] = name
        if let seen = try await session(view).page("waitFor", options, timeout: .seconds(seconds + 5)) as? String { return seen }
        let what = selector ?? role.map { role in name.map { "\(role) \"\($0)\"" } ?? role } ?? "\"\(text ?? "")\""
        let goal = ["hidden": "still shows", "enabled": "is still missing or disabled"][state] ?? "does not show"
        throw AgentToolError(unsafe "\(what) \(goal) after \(String(format: "%g", seconds)) s")
    }

    // MARK: Performance

    /// metrics from the page's own entries and V8's heap; start and stop a CPU profile of the page's script, saved as a
    /// .cpuprofile file with its hottest functions. The unshown tab stays visible while it records.
    private static func performance(_ arguments: [String: Any], view: StitchTabView) async throws -> [AgentContent] {
        let stitch = try session(view)
        switch arguments["action"] as? String {
        case "metrics":
            var result = try await stitch.evaluate("(async () => { \(AgentDevTools.metricsScript) })()") as? [String: Any] ?? [:]
            result["entryTypesStitchLacks"] = result.removeValue(forKey: "entryTypesWebKitLacks")
            result["memoryCovers"] = nil
            let heap = try await stitch.call("Runtime.getHeapUsage")
            if let used = heap["usedSize"] as? Double, let total = heap["totalSize"] as? Double {
                result["javaScriptHeapMB"] = ["used": (used / 104_857.6).rounded() / 10, "total": (total / 104_857.6).rounded() / 10]
            }
            return [.text(AgentTools.json(result))]
        case "start":
            guard !stitch.isProfiling else { throw AgentToolError("A profile is already recording: stop it first") }
            _ = try await stitch.call("Profiler.enable")
            _ = try await stitch.call("Profiler.start")
            stitch.isProfiling = true
            view.agentCalls += 1
            return [.text("Recording the page's JavaScript: act, then stop")]
        case "stop":
            guard stitch.isProfiling else { throw AgentToolError("No profile is recording: start one first") }
            stitch.isProfiling = false
            view.agentCalls -= 1
            let profile = try await stitch.call("Profiler.stop", timeout: .seconds(60))["profile"] as? [String: Any] ?? [:]
            _ = try? await stitch.call("Profiler.disable")
            let file = try AgentDevTools.save(try JSONSerialization.data(withJSONObject: profile), prefix: "profile", extension: "cpuprofile")
            return [.text("Saved the CPU profile to \(file.path)\n" + profileSummary(profile))]
        default:
            throw AgentToolError("On a tab that runs on Stitch, performance takes metrics, start or stop")
        }
    }

    /// The profile's 20 functions of most self time, and its time by script.
    static func profileSummary(_ profile: [String: Any]) -> String {
        let nodes = profile["nodes"] as? [[String: Any]] ?? []
        let samples = profile["samples"] as? [Int] ?? []
        let deltas = profile["timeDeltas"] as? [Int] ?? []
        var selfMicros: [Int: Int] = [:]
        // A sample's time is the gap to the next one.
        for (index, node) in samples.enumerated() where index + 1 < deltas.count { selfMicros[node, default: 0] += deltas[index + 1] }
        var byFunction: [String: Int] = [:], byScript: [String: Int] = [:]
        for node in nodes {
            guard let id = node["id"] as? Int, let micros = selfMicros[id], let frame = node["callFrame"] as? [String: Any] else { continue }
            let function = (frame["functionName"] as? String).flatMap { $0.isEmpty ? nil : $0 } ?? "(anonymous)"
            let script = (frame["url"] as? String).flatMap { $0.isEmpty ? nil : $0 } ?? "(no script)"
            let line = (frame["lineNumber"] as? Int ?? -1) + 1
            byFunction[line > 0 ? "\(function) \(script):\(line)" : "\(function) \(script)", default: 0] += micros
            byScript[script, default: 0] += micros
        }
        let total = selfMicros.values.reduce(0, +)
        let ms = { (micros: Int) in unsafe String(format: "%.1f ms", Double(micros) / 1000) }
        var lines = ["Sampled \(ms(total)), self time by function:"]
        lines += byFunction.sorted { $0.value > $1.value }.prefix(20).map { "  \(ms($0.value))  \($0.key)" }
        lines.append("By script:")
        lines += byScript.sorted { $0.value > $1.value }.prefix(10).map { "  \(ms($0.value))  \($0.key)" }
        return lines.joined(separator: "\n")
    }

    // MARK: Script

    /// Runs `code` as the console does (top-level await, the last expression's value) in the agent's world.
    static func runJavaScript(_ code: String, in stitch: AgentStitchSession, timeout: Duration) async throws -> String {
        let reply = try await stitch.inWorld { context in
            try await stitch.call("Runtime.evaluate", [
                "expression": code, "contextId": context, "replMode": true, "awaitPromise": true, "objectGroup": "lilo-agent"
            ], timeout: timeout)
        }
        defer { Task { _ = try? await stitch.call("Runtime.releaseObjectGroup", ["objectGroup": "lilo-agent"]) } }
        if let details = reply["exceptionDetails"] as? [String: Any] { throw AgentToolError(AgentStitchSession.describe(details)) }
        let result = reply["result"] as? [String: Any] ?? [:]
        if let objectId = result["objectId"] as? String {
            let shown = try await stitch.call("Runtime.callFunctionOn", [
                "objectId": objectId, "returnByValue": true, "functionDeclaration": """
                    function () {
                      if (this instanceof Node) return this.outerHTML?.slice(0, 5000) ?? String(this)
                      if (typeof this === 'function') return this.toString()
                      try { return JSON.stringify(this, null, 2) ?? String(this) } catch { return String(this) }
                    }
                    """
            ])
            return (shown["result"] as? [String: Any])?["value"] as? String ?? "undefined"
        }
        if let unserializable = result["unserializableValue"] as? String { return unserializable }
        guard let value = result["value"] else { return "undefined" }
        return AgentTools.json(value)
    }

    // MARK: Network

    private static func networkReport(_ arguments: [String: Any], session stitch: AgentStitchSession) async throws -> String {
        let pattern = arguments["urlPattern"] as? String ?? ""
        let excluded = arguments["exclude"] as? [String] ?? []
        let requests = stitch.requests.filter { request in
            (pattern.isEmpty || request.url.contains(pattern)) && !excluded.contains { !$0.isEmpty && request.url.contains($0) }
        }
        let duration = { (request: AgentStitchSession.Request) in request.ended.map { Int((($0 - request.started) * 1000).rounded()) } }
        if let raw = arguments["requestId"], !(raw is NSNull) {
            guard let request = requests.first(where: { $0.id == "\(raw)" }) else { return "No request \(raw)" }
            var detail: [String: Any] = [
                "requestId": request.id, "method": request.method, "url": request.url, "type": request.type,
                "status": request.status ?? NSNull(), "mimeType": request.mimeType ?? NSNull(), "size": request.size ?? NSNull(),
                "headersMs": request.headersMs.map { Int($0.rounded()) } ?? NSNull(), "durationMs": duration(request) ?? NSNull(),
                "failure": request.failure ?? NSNull()
            ]
            if request.ended != nil, request.failure == nil,
               let body = try? await stitch.call("Network.getResponseBody", ["requestId": request.id]) {
                let text = body["body"] as? String ?? ""
                detail["body"] = String(text.prefix(20000))
                detail["base64Encoded"] = body["base64Encoded"] as? Bool ?? false
            }
            return AgentTools.json(detail)
        }
        let limit = Int(min(max(AgentInteractionTools.number(arguments["limit"]) ?? 50, 0), Double(AgentStitchSession.maxRequests)))
        let now = Date().timeIntervalSince1970
        let lines = requests.suffix(limit).map { request in
            let status = request.failure != nil ? "failed" : request.status.map(String.init) ?? "pending"
            var details = [request.type, request.mimeType ?? "", request.size.map { "\($0) B" } ?? ""].filter { !$0.isEmpty }
            if let headers = request.headersMs { details.append("response \(Int(headers.rounded())) ms") }
            if let failure = request.failure { details.append(failure) }
            details.append(duration(request).map { "\($0) ms" } ?? "\(Int(((now - request.started) * 1000).rounded())) ms so far")
            return "\(request.id) \(request.method) \(status) \(request.url) (\(details.joined(separator: ", ")))"
        }
        return lines.isEmpty ? "No requests captured" : lines.joined(separator: "\n")
    }

    // MARK: Computer

    private static func computer(
        _ arguments: [String: Any], tab: Tab, view: StitchTabView, session: AgentSession, control: AgentControl
    ) async throws -> [AgentContent] {
        let action = arguments["action"] as? String ?? ""
        var modifiers: NSEvent.ModifierFlags = []
        if let names = arguments["modifiers"] as? String, !names.isEmpty {
            guard let flags = AgentInput.modifierFlags(names.split(separator: "+")) else { throw AgentToolError("Unknown modifiers: \(names)") }
            modifiers = flags
        }
        let stitch = try self.session(view)
        let text = arguments["text"] as? String ?? ""
        if action == "type" || action == "insert_text", !(try await stitch.page("focusedField") is String) {
            throw AgentToolError("""
                No text field has focus: the text would go to the page, where letters can trigger its shortcuts. Click the \
                field first, then type; for keys meant for the page itself, use key.
                """)
        }
        let pressesEnter = action == "key" && text.split(separator: " ").contains { chord in
            chord.split(separator: "+").contains { ["return", "enter", "kp_enter"].contains($0.lowercased()) }
        } || action == "type" && text.contains(where: \.isNewline)
        var allowed = false
        let site = view.url?.host() ?? ""
        if control.asksBeforeActions(on: site) {
            var target: [String: Any]?
            if pressesEnter {
                target = ["enter": true]
            } else if ["left_click", "double_click", "triple_click"].contains(action) {
                if let ref = arguments["ref"] as? String {
                    target = ["ref": ref]
                } else if let point = AgentInteractionTools.coordinate(arguments["coordinate"]) {
                    let zoom = try await zoom(view, stitch)
                    target = ["x": point.x / zoom, "y": point.y / zoom]
                }
            }
            if let target, let (label, sensitive) = AgentControl.classified(try await stitch.page("consequential", target)) {
                allowed = try await control.approve(
                    pressesEnter ? "enter" : "click", label: label, sensitive: sensitive, site: site, title: view.title, tabId: tab.id, session: session
                )
            }
        }
        if action == "screenshot" || action == "zoom" { try await AgentDevTools.refuseTextLeaks(tabId: tab.id, control: control) }
        if pressesEnter || ["left_click", "double_click", "triple_click"].contains(action) { AgentCallSent.current?.write = true }
        let requestsBefore = Set(stitch.requests.map(\.id))
        let reportsDelta = AgentInteractionTools.deltaActions.contains(action)
        let urlBefore = view.url
        if reportsDelta { _ = try? await stitch.page("snapshot") }
        var reply: String
        switch action {
        case "left_click", "right_click", "double_click", "triple_click":
            let point = try await point(of: arguments, view: view, stitch)
            let hit = await hitAt(point, view: view, stitch)
            let clicks = ["double_click": 2, "triple_click": 3][action] ?? 1
            click(view, at: point, right: action == "right_click", clicks: clicks, modifiers: modifiers)
            reply = "\(action == "right_click" ? "Right-clicked" : "Clicked") \(hit)at (\(Int(point.x)), \(Int(point.y)))"
        case "hover":
            let point = try await point(of: arguments, view: view, stitch)
            unsafe send(view, pointer(STITCH_INPUT_KIND_POINTER_MOVE, point, modifiers: modifiers))
            reply = "Hovered \(await hitAt(point, view: view, stitch))at (\(Int(point.x)), \(Int(point.y)))"
        case "type":
            for character in text { typeKey(view, String(character), modifiers: []) }
            reply = "Typed"
        case "insert_text":
            var input = unsafe StitchInput()
            unsafe (input.kind, input.time_ns) = (STITCH_INPUT_KIND_TEXT, StitchScriptPage.now)
            unsafe send(view, input, text: text)
            reply = "Inserted"
        case "key":
            guard !text.isEmpty else { throw AgentToolError("text holds the keys to press") }
            for _ in 0..<Int(min(max(AgentInteractionTools.number(arguments["repeat"]) ?? 1, 1), 100)) {
                for token in text.split(separator: " ") {
                    guard let press = AgentInput.parseChord(String(token)) else { throw AgentToolError("Unknown key: \(token)") }
                    pressKey(view, press)
                }
            }
            reply = "Pressed \(text)"
        case "wait":
            try await Task.sleep(for: .seconds(min(max(AgentInteractionTools.number(arguments["duration"]) ?? 1, 0), 10)))
            reply = "Waited"
        case "scroll":
            let point = (try? await self.point(of: arguments, view: view, stitch)) ?? CGPoint(x: view.bounds.midX, y: view.bounds.midY)
            let distance = CGFloat(min(max(AgentInteractionTools.number(arguments["scroll_amount"]) ?? 3, -100), 100) * 100)
            let (dx, dy): (CGFloat, CGFloat) = switch arguments["scroll_direction"] as? String ?? "down" {
            case "up": (0, -distance)
            case "left": (-distance, 0)
            case "right": (distance, 0)
            default: (0, distance)
            }
            var input = unsafe pointer(STITCH_INPUT_KIND_WHEEL, point, modifiers: modifiers)
            // Device pixels, as the DOM's deltaMode 0.
            let scale = Float(unsafe view.window?.backingScaleFactor ?? 2)
            unsafe (input.dx, input.dy) = (Float(dx) * scale, Float(dy) * scale)
            unsafe send(view, input)
            try? await Task.sleep(for: .milliseconds(150))
            let zoom = try await zoom(view, stitch)
            reply = "Scrolled \(arguments["scroll_direction"] as? String ?? "down"), now at "
                + (try await stitch.page("scrollState", ["x": point.x / zoom, "y": point.y / zoom]) as? String ?? "")
        case "left_click_drag":
            guard let start = AgentInteractionTools.coordinate(arguments["start_coordinate"]) else { throw AgentToolError("start_coordinate is required") }
            let end = try await point(of: arguments, view: view, stitch)
            unsafe send(view, pointer(STITCH_INPUT_KIND_POINTER_MOVE, start, modifiers: modifiers))
            unsafe send(view, press(STITCH_INPUT_KIND_POINTER_DOWN, start, button: 0, buttons: 1, clicks: 1, modifiers: modifiers))
            for step in 1...10 {
                let t = CGFloat(step) / 10
                var move = unsafe pointer(STITCH_INPUT_KIND_POINTER_MOVE, CGPoint(x: start.x + (end.x - start.x) * t, y: start.y + (end.y - start.y) * t), modifiers: modifiers)
                unsafe move.buttons = 1
                unsafe send(view, move)
                try? await Task.sleep(for: .milliseconds(16))
            }
            unsafe send(view, press(STITCH_INPUT_KIND_POINTER_UP, end, button: 0, buttons: 0, clicks: 1, modifiers: modifiers))
            reply = "Dragged from (\(Int(start.x)), \(Int(start.y))) to (\(Int(end.x)), \(Int(end.y)))"
        case "scroll_to":
            _ = try await point(of: arguments, view: view, stitch)
            reply = "Scrolled \(arguments["ref"] as? String ?? "") into view"
        case "screenshot":
            return try await screenshot(arguments, view: view)
        case "zoom":
            guard let region = arguments["region"] as? [NSNumber], region.count == 4 else { throw AgentToolError("region is (x0, y0, x1, y1)") }
            let values = region.map { CGFloat($0.doubleValue) }
            let scale = unsafe view.window?.backingScaleFactor ?? 2
            let rect = CGRect(x: values[0] * scale, y: values[1] * scale, width: (values[2] - values[0]) * scale, height: (values[3] - values[1]) * scale)
            guard rect.width > 0, rect.height > 0, let shot = await view.snapshot(scale: scale), let cropped = shot.cropping(to: rect),
                  let base64 = await Task.detached(operation: { AgentInteractionTools.png(cropped)?.base64EncodedString() }).value else {
                throw AgentToolError("Could not capture that region")
            }
            return [.image(base64)]
        default:
            throw AgentToolError("Unknown action: \(action)")
        }
        // A click or Enter that leaves the page: the next read must find the new one, not the old.
        if ["left_click", "double_click", "triple_click", "key"].contains(action) {
            let start = ContinuousClock.now
            while !view.isLoading, ContinuousClock.now - start < .milliseconds(100) { try? await Task.sleep(for: .milliseconds(20)) }
            if view.isLoading { await waitForLoad(view, stitch) }
            let running = { stitch.requests.filter { !requestsBefore.contains($0.id) && $0.ended == nil } }
            while !running().isEmpty, ContinuousClock.now - start < AgentInteractionTools.requestWait { try? await Task.sleep(for: .milliseconds(50)) }
            let left = running()
            if !left.isEmpty {
                let shown = left.prefix(3).map { "\($0.method) \($0.url.prefix(120))" }.joined(separator: ", ")
                reply += ". \(left.count) request\(left.count == 1 ? "" : "s") it started still running (\(shown)): leaving or reloading the page now may cancel them"
            }
        }
        if reportsDelta {
            var parts: [String] = []
            if view.url != urlBefore, let url = view.url { parts.append("The page is now at \(url.absoluteString)") }
            if let delta = try? await stitch.page("delta") as? String, !delta.isEmpty { parts.append(delta) }
            reply += "\n" + (parts.isEmpty ? "No page changes" : parts.joined(separator: "\n"))
        }
        if allowed { reply += " (the user allowed it in Lilo)" }
        return [.text(reply)]
    }

    /// The viewport at one pixel per point, or at the screen's scale with fullResolution, drawn by the engine whether
    /// the tab is shown or not.
    private static func screenshot(_ arguments: [String: Any], view: StitchTabView) async throws -> [AgentContent] {
        if arguments["fullPage"] as? Bool == true || arguments["ref"] != nil || arguments["selector"] != nil {
            throw AgentToolError("fullPage and element screenshots are not available on a tab that runs on Stitch yet: take the viewport")
        }
        let savePath = (arguments["savePath"] as? String).flatMap { $0.isEmpty ? nil : $0 }
        if let savePath, !savePath.hasPrefix("/") || (savePath as NSString).pathExtension.lowercased() != "png" {
            throw AgentToolError("savePath is an absolute path ending in .png")
        }
        let backing = unsafe view.window?.backingScaleFactor ?? 2
        let scale = arguments["fullResolution"] as? Bool == true ? backing : 1
        guard let image = await view.snapshot(scale: scale),
              let png = await Task.detached(operation: { AgentInteractionTools.png(image) }).value else {
            throw AgentToolError("The tab could not be captured")
        }
        guard let savePath else { return [.image(png.base64EncodedString())] }
        let file = URL(fileURLWithPath: savePath)
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try png.write(to: file)
        return [.text("Saved a \(image.width)x\(image.height) screenshot to \(savePath)")]
    }

    /// Points of the view per CSS pixel of the page.
    private static func zoom(_ view: StitchTabView, _ stitch: AgentStitchSession) async throws -> CGFloat {
        let width = try await stitch.evaluate("innerWidth") as? Double ?? 0
        return width > 0 ? view.bounds.width / width : 1
    }

    /// `coordinate`, or the center of `ref` once scrolled into view, in points of the view.
    private static func point(of arguments: [String: Any], view: StitchTabView, _ stitch: AgentStitchSession) async throws -> CGPoint {
        if let ref = arguments["ref"] as? String {
            guard let box = try await stitch.page("rect", ["ref": ref]) as? [String: Any],
                  let x = AgentInteractionTools.number(box["x"]), let y = AgentInteractionTools.number(box["y"]) else { throw AgentToolError("No element \(ref)") }
            let zoom = try await zoom(view, stitch)
            return CGPoint(x: x * zoom, y: y * zoom)
        }
        guard let point = AgentInteractionTools.coordinate(arguments["coordinate"]) else { throw AgentToolError("coordinate or ref is required") }
        return point
    }

    private static func hitAt(_ point: CGPoint, view: StitchTabView, _ stitch: AgentStitchSession) async -> String {
        guard let zoom = try? await zoom(view, stitch) else { return "" }
        return ((try? await stitch.page("hitAt", ["x": point.x / zoom, "y": point.y / zoom])) as? String).map { $0 + " " } ?? ""
    }

    // MARK: Input, as the user's: trusted, with their activation

    private static func send(_ view: StitchTabView, _ input: StitchInput, key: String = "", code: String = "", commands: String = "", text: String = "") {
        do { try unsafe view.page?.input(input, key: key, code: code, commands: commands, text: text) } catch {}
    }

    private static func pointer(_ kind: UInt32, _ point: CGPoint, modifiers: NSEvent.ModifierFlags) -> StitchInput {
        var input = unsafe StitchInput()
        unsafe (input.kind, input.time_ns, input.x, input.y) = (kind, StitchScriptPage.now, Float(point.x), Float(point.y))
        unsafe input.modifiers = ChromeView.modifierBits(modifiers)
        return unsafe input
    }

    private static func press(
        _ kind: UInt32, _ point: CGPoint, button: UInt32, buttons: UInt32, clicks: Int, modifiers: NSEvent.ModifierFlags
    ) -> StitchInput {
        var input = unsafe pointer(kind, point, modifiers: modifiers)
        unsafe (input.button, input.buttons, input.click_count) = (button, buttons, UInt32(clicks))
        return unsafe input
    }

    private static func click(_ view: StitchTabView, at point: CGPoint, right: Bool, clicks: Int, modifiers: NSEvent.ModifierFlags) {
        let (button, buttons): (UInt32, UInt32) = right ? (2, 2) : (0, 1)
        unsafe send(view, pointer(STITCH_INPUT_KIND_POINTER_MOVE, point, modifiers: modifiers))
        for count in 1...clicks {
            unsafe send(view, press(STITCH_INPUT_KIND_POINTER_DOWN, point, button: button, buttons: buttons, clicks: count, modifiers: modifiers))
            unsafe send(view, press(STITCH_INPUT_KIND_POINTER_UP, point, button: button, buttons: 0, clicks: count, modifiers: modifiers))
        }
    }

    /// The editor commands macOS's key bindings give the keys that type nothing, by key code, as the page's key down
    /// carries them from a real key.
    private static let commands: [UInt16: (plain: String, shift: String)] = [
        51: ("deleteBackward", "deleteBackward"), 117: ("deleteForward", "deleteForward"), 53: ("cancelOperation", "cancelOperation"),
        123: ("moveLeft", "moveLeftAndModifySelection"), 124: ("moveRight", "moveRightAndModifySelection"),
        125: ("moveDown", "moveDownAndModifySelection"), 126: ("moveUp", "moveUpAndModifySelection"),
        115: ("scrollToBeginningOfDocument", "moveToBeginningOfDocumentAndModifySelection"),
        119: ("scrollToEndOfDocument", "moveToEndOfDocumentAndModifySelection"), 116: ("scrollPageUp", "pageUpAndModifySelection"),
        121: ("scrollPageDown", "pageDownAndModifySelection")
    ]

    /// The Edit menu's commands a Command key chord runs, as the menu's key equivalents do.
    private static let editCommands: [String: UInt32] = [
        "a": STITCH_EDIT_COMMAND_SELECT_ALL, "c": STITCH_EDIT_COMMAND_COPY, "x": STITCH_EDIT_COMMAND_CUT, "v": STITCH_EDIT_COMMAND_PASTE,
        "z": STITCH_EDIT_COMMAND_UNDO, "shift+z": STITCH_EDIT_COMMAND_REDO
    ]

    private static func pressKey(_ view: StitchTabView, _ press: AgentInput.KeyPress) {
        let modifiers = press.modifiers
        let shortcut = modifiers.subtracting(.shift) == .command
            ? editCommands[modifiers.contains(.shift) ? "shift+" + press.ignoringModifiers : press.ignoringModifiers] : nil
        let types = !modifiers.contains(.command) && !modifiers.contains(.control) && ChromeView.keyNames[press.keyCode] == nil
        let key = ChromeView.keyNames[press.keyCode] ?? (types ? press.characters : press.ignoringModifiers)
        let code = ChromeView.codes[press.keyCode] ?? ""
        let bits = ChromeView.modifierBits(modifiers)
        let command = commands[press.keyCode].map { modifiers.contains(.shift) ? $0.shift : $0.plain } ?? ""
        var down = unsafe StitchInput()
        unsafe (down.kind, down.time_ns, down.modifiers) = (STITCH_INPUT_KIND_KEY_DOWN, StitchScriptPage.now, bits)
        unsafe send(view, down, key: key, code: code, commands: command)
        if types {
            var typed = unsafe StitchInput()
            unsafe (typed.kind, typed.time_ns, typed.modifiers) = (STITCH_INPUT_KIND_TEXT, StitchScriptPage.now, bits)
            unsafe send(view, typed, text: press.characters)
        }
        if let shortcut {
            var edit = unsafe StitchInput()
            unsafe (edit.kind, edit.time_ns, edit.command) = (STITCH_INPUT_KIND_EDIT, StitchScriptPage.now, shortcut)
            unsafe send(view, edit)
        }
        var up = unsafe StitchInput()
        unsafe (up.kind, up.time_ns, up.modifiers) = (STITCH_INPUT_KIND_KEY_UP, StitchScriptPage.now, bits)
        unsafe send(view, up, key: key, code: code)
    }

    /// A character typed as a key press: a line break presses Return.
    private static func typeKey(_ view: StitchTabView, _ character: String, modifiers: NSEvent.ModifierFlags) {
        if character == "\n" || character == "\r" {
            if let press = AgentInput.parseChord("Return") { pressKey(view, press) }
            return
        }
        let keyCode = AgentInput.keyCode(character.lowercased())
        pressKey(view, AgentInput.KeyPress(characters: character, ignoringModifiers: character.lowercased(), keyCode: keyCode, modifiers: modifiers))
    }
}
