import Foundation

/// Devtools beyond Claude in Chrome's set, over the tab's page's own Chrome DevTools Protocol.
@MainActor
enum AgentDevTools {
    static let definitions: [[String: Any]] = [
        AgentTools.tool("devtools_command", """
            Send a command of the Chrome DevTools Protocol to a tab's page. Returns the result as JSON. Events of the \
            domains you send commands to are kept for devtools_events. \
            The user's approval covers clicks, Enter and fetch, not these commands: never use them to do what the \
            user denied or has not allowed yet.
            """, [
                "method": AgentTools.prop("string", "Domain.command, for example Runtime.evaluate or DOM.getDocument."),
                "params": ["type": "object", "description": "The command's parameters."],
                "tabId": AgentTools.prop("number", "The tab.")
            ], required: ["method", "tabId"]),
        AgentTools.tool("devtools_events", """
            Read the Chrome DevTools Protocol events of a tab, oldest first, as JSON lines. Only events of \
            domains you sent a command to with devtools_command are kept (send Domain.enable first).
            """, [
                "prefix": AgentTools.prop("string", "Only events whose name starts with this, like Network. or Runtime.consoleAPICalled."),
                "limit": AgentTools.prop("number", "Most recent events to return, 50 by default."),
                "clear": AgentTools.prop("boolean", "Empty the buffer after reading."),
                "tabId": AgentTools.prop("number", "The tab.")
            ], required: ["tabId"]),
        AgentTools.tool("network_mock", """
            Intercept a tab's requests whose URL matches a regex: answer with a mock response, fail them, \
            rewrite them, or only delay them (delayMs, to simulate latency). The first matching rule wins; \
            rules last until removed or until the tab leaves your folder. Actions: add, remove, list (each \
            rule with its hits and lastError), clear. A rule with no outcome lets its requests through: added \
            first, it exempts them from the rules after it. Read-only browsing: allow the reads you need, like \
            {urlPattern: "/api/search", methods: ["POST"]}, then fail the rest of the writes with \
            {urlPattern: "^https://api\\.example\\.com/", methods: ["POST", "PUT", "PATCH", "DELETE"], error: "AccessControl"}. \
            bodyPattern and bodyJson match the request body as text.
            """, [
                "action": ["type": "string", "enum": ["add", "remove", "list", "clear"]],
                "id": AgentTools.prop("number", "The rule to remove."),
                "urlPattern": AgentTools.prop("string", "A JavaScript regex tested against the full URL."),
                "methods": ["type": "array", "items": ["type": "string"], "description": "Only requests of these HTTP methods, like [\"POST\"]."],
                "bodyPattern": AgentTools.prop("string", "Only requests whose body, as text, matches this JavaScript regex."),
                "bodyJson": ["type": "object", "description": """
                    Only requests whose JSON body has all these top-level fields. A string is a regex over the field's value: \
                    {operationName: "^GetUser$"} for one GraphQL operation, {query: "^\\s*mutation\\b"} for every mutation. \
                    Other values must be equal. A batch (a JSON array) matches when one of its items does.
                    """],
                "stage": ["type": "string", "enum": ["request", "response"],
                          "description": "request (default): before it is sent. response: replace the real response."],
                "response": ["type": "object", "description": """
                    The mock: status (200), statusText, headers, mimeType (text/plain, or the file's), and one of body \
                    (text), bodyBase64, or path: an absolute local path, read on each request. $1 and up in path take \
                    urlPattern's groups, to serve a folder: /assets/([^?]*) with /abs/dist/assets/$1. A missing file answers 404. \
                    The user allows the file, or the folder, first.
                    """],
                "error": ["type": "string", "enum": ["General", "AccessControl", "Cancellation", "Timeout"],
                          "description": "Fail the request instead."],
                "modify": ["type": "object", "description": "Send the request changed instead: url, method, headers, postData."],
                "delayMs": AgentTools.prop("number", "Wait this long before applying the outcome."),
                "tabId": AgentTools.prop("number", "The tab.")
            ], required: ["action", "tabId"]),
        AgentTools.tool("network_response", """
            Requests of a tab in full: method, status, headers, request body, timings, sizes and \
            response body. ttfbMs runs from the request's start to its first response byte and durationMs to its \
            last, both as the network saw them; startMs is when it started after the first listed. One request by \
            default, the most recent matching or requestId; all lists every matching one, oldest first; har saves \
            them as a HAR file. Only requests made after the agent's first call on the tab are known: reload to \
            capture them.
            """, [
                "url": AgentTools.prop("string", "The URL, or part of it; for one request, the most recent with exactly this URL wins, else the most recent containing it."),
                "requestId": AgentTools.prop("string", "One request by its id, from read_network_requests or all, as a string: \"0.16620\"."),
                "responseBody": AgentTools.prop("boolean", "false leaves the response body out, for a request body alone."),
                "method": AgentTools.prop("string", "Only requests of this method, like POST."),
                "all": AgentTools.prop("boolean", "Every matching request (the last 200), not just the most recent."),
                "har": AgentTools.prop("boolean", "Save every matching request, bodies whole, as a HAR file and return its path."),
                "max_chars": AgentTools.prop("number", """
                    Maximum characters of each body (default 5000 for one request, 2000 with all).
                    """),
                "tabId": AgentTools.prop("number", "The tab.")
            ], required: ["tabId"]),
        AgentTools.tool("cookies", """
            Read and change the cookies of a tab's profile, HttpOnly ones included. get, delete and clear reach \
            only the cookies sent to the sites your tabs show. Actions: get (filter by url or domain), set, \
            delete (name and domain), clear (every cookie of a domain; a domain is required).
            """, [
                "action": ["type": "string", "enum": ["get", "set", "delete", "clear"]],
                "url": AgentTools.prop("string", "get: the cookies a request to this URL would send."),
                "domain": AgentTools.prop("string", "get, delete, clear: this domain and its subdomains."),
                "name": AgentTools.prop("string", "delete: the cookie's name."),
                "cookie": ["type": "object", "description": """
                    set: name, value, domain, path (/), expires (unix seconds, a session cookie without), \
                    httpOnly, secure, sameSite (Lax, Strict or None).
                    """],
                "tabId": AgentTools.prop("number", "The tab.")
            ], required: ["action", "tabId"]),
        AgentTools.tool("emulate", """
            Make a tab look like another environment. Only the fields you pass change, null resets one, \
            reset: true resets all; everything resets when the tab leaves your folder. Returns what is set. \
            The viewport size is resize_window. network_mock with delayMs adds latency to the requests it matches.
            """, [
                "userAgent": ["type": ["string", "null"], "description": "The User-Agent header and navigator.userAgent, from the next load."],
                "deviceScaleFactor": ["type": ["number", "null"], "description": "devicePixelRatio, like 2 or 3."],
                "colorScheme": ["type": ["string", "null"], "enum": ["light", "dark", NSNull()] as [Any],
                                "description": "prefers-color-scheme: the light or dark theme of a site that follows the system."],
                "reducedMotion": ["type": ["string", "null"], "enum": ["reduce", "no-preference", NSNull()] as [Any], "description": "prefers-reduced-motion."],
                "contrast": ["type": ["string", "null"], "enum": ["more", "no-preference", NSNull()] as [Any],
                             "description": "prefers-contrast: more for a high contrast theme, with either colorScheme."],
                "media": ["type": ["string", "null"], "enum": ["print", "screen", NSNull()] as [Any], "description": "The CSS media type."],
                "reset": AgentTools.prop("boolean", "Undo every emulation of the tab."),
                "tabId": AgentTools.prop("number", "The tab.")
            ], required: ["tabId"]),
        AgentTools.tool("performance", """
            Measure a tab. Your tabs render and run timers at full rate, even unseen. metrics: load and paint \
            timings, LCP, CLS and long tasks (null where the engine lacks the entry type), DOM size and visibility. \
            start, then act, then stop: a CPU profile of the page's JavaScript saved as a JSON file, with a summary \
            of the functions that took the time.
            """, [
                "action": ["type": "string", "enum": ["metrics", "start", "stop"]],
                "tabId": AgentTools.prop("number", "The tab.")
            ], required: ["action", "tabId"])
    ]

    static func call(
        _ name: String, arguments: [String: Any], tab: Tab, view: StitchTabView, session: AgentSession, control: AgentControl
    ) async throws -> [AgentContent]? {
        switch name {
        case "devtools_events":
            let stitch = try AgentStitch.session(view)
            let prefix = arguments["prefix"] as? String ?? ""
            let limit = Int(min(max(AgentInteractionTools.number(arguments["limit"]) ?? 50, 0), 1000))
            let lines = stitch.events.filter { $0.hasPrefix("{\"method\":\"" + prefix) }.suffix(limit)
            if arguments["clear"] as? Bool == true { stitch.events = [] }
            return [.text(lines.isEmpty ? "No events" : lines.joined(separator: "\n"))]
        case "network_response":
            return [.text(try await networkResponse(arguments, stitch: try AgentStitch.session(view)))]
        case "network_mock":
            return [.text(try await networkMock(arguments, tab: tab, view: view, session: session, control: control))]
        case "cookies":
            let (space, _) = try control.agentSpace(for: session)
            let tabs = session.folders.values.flatMap { control.tabs(inFolder: $0, spaceId: space.id) } + control.isolatedTabs(of: session)
            var hosts = Set(tabs.compactMap { $0.url?.host() })
            if let host = view.url?.host() { hosts.insert(host) }
            return [.text(try await cookies(arguments, stitch: try AgentStitch.session(view), hosts: hosts))]
        case "emulate":
            return [.text(try await emulate(arguments, stitch: try AgentStitch.session(view)))]
        default:
            return nil
        }
    }

    static let metricsScript = """
        // An engine ignores a type it lacks instead of failing: it would read as none happened.
        const supported = PerformanceObserver.supportedEntryTypes ?? []
        const observed = type => !supported.includes(type) ? Promise.resolve(null) : new Promise(resolve => {
          try {
            const entries = []
            const observer = new PerformanceObserver(list => entries.push(...list.getEntries()))
            observer.observe({ type, buffered: true })
            setTimeout(() => { observer.disconnect(); resolve(entries) }, 50)
          } catch { resolve(null) }
        })
        const types = ['largest-contentful-paint', 'layout-shift', 'longtask']
        const [lcp, shifts, longTasks] = await Promise.all(types.map(observed))
        const navigation = performance.getEntriesByType('navigation')[0]
        return {
          navigation: navigation ? {
            responseStartMs: Math.round(navigation.responseStart), domContentLoadedMs: Math.round(navigation.domContentLoadedEventEnd),
            loadMs: Math.round(navigation.loadEventEnd), transferBytes: navigation.transferSize
          } : null,
          paintMs: Object.fromEntries(performance.getEntriesByType('paint').map(e => [e.name, Math.round(e.startTime)])),
          largestContentfulPaintMs: lcp?.length ? Math.round(lcp.at(-1).startTime) : null,
          cumulativeLayoutShift: shifts ? Math.round(shifts.filter(e => !e.hadRecentInput).reduce((sum, e) => sum + e.value, 0) * 1000) / 1000 : null,
          longTasks: longTasks ? { count: longTasks.length, totalMs: Math.round(longTasks.reduce((sum, e) => sum + e.duration, 0)) } : null,
          // A bare null reads as a failed measure: the reply says which entries the engine never reports.
          entryTypesUnsupported: types.filter(type => !supported.includes(type)),
          domNodes: document.getElementsByTagName('*').length,
          visibility: document.visibilityState,
          resources: performance.getEntriesByType('resource').length,
          // The browser keeps 250 by default: a full buffer undercounts.
          resourceTimingFull: performance.getEntriesByType('resource').length >= 250
        }
        """

    nonisolated static func save(_ contents: Data, prefix: String, extension: String = "json") throws -> URL {
        let folder = FileManager.default.temporaryDirectory.appending(path: "lilo-agent")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        // The agent reads each file as soon as it is named: a day later it is only disk.
        let stale = Date().addingTimeInterval(-86_400)
        for file in (try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: [.contentModificationDateKey])) ?? []
        where ((try? file.resourceValues(forKeys: [.contentModificationDateKey]))?.contentModificationDate ?? .distantFuture) < stale {
            try? FileManager.default.removeItem(at: file)
        }
        let url = folder.appending(path: "\(prefix)-\(Int(Date().timeIntervalSince1970 * 1000)).\(`extension`)")
        try contents.write(to: url)
        return url
    }

    /// `hosts`: the sites the agent's tabs show; get, delete and clear reach only the cookies sent to them.
    private static func cookies(_ arguments: [String: Any], stitch: AgentStitchSession, hosts: Set<String>) async throws -> String {
        // A cookie's domain covers its subdomains; a leading dot changes nothing.
        let bare = { (domain: String) in domain.hasPrefix(".") ? String(domain.dropFirst()) : domain }
        func covers(_ domain: String, _ host: String) -> Bool { host == domain || host.hasSuffix("." + domain) }
        let domain = (arguments["domain"] as? String).map(bare)
        let all = { () async throws -> [[String: Any]] in
            (try await stitch.call("Network.getAllCookies")["cookies"] as? [[String: Any]] ?? []).filter { cookie in
                hosts.contains { covers(bare(cookie["domain"] as? String ?? ""), $0) }
            }
        }
        switch arguments["action"] as? String {
        case "get":
            let host = (arguments["url"] as? String).flatMap { URL(string: $0)?.host() }
            let cookies = try await all().filter { cookie in
                let cookieDomain = bare(cookie["domain"] as? String ?? "")
                if let host, !covers(cookieDomain, host) { return false }
                if let domain, !covers(domain, cookieDomain) { return false }
                return true
            }
            return AgentTools.json(cookies.map { cookie in
                let expires = (cookie["expires"] as? NSNumber)?.doubleValue ?? -1
                return [
                    "name": cookie["name"] ?? "", "value": cookie["value"] ?? "", "domain": cookie["domain"] ?? "", "path": cookie["path"] ?? "/",
                    "expires": cookie["session"] as? Bool == true || expires < 0 ? NSNull() : Int(expires) as Any,
                    "httpOnly": cookie["httpOnly"] ?? false, "secure": cookie["secure"] ?? false, "sameSite": cookie["sameSite"] ?? NSNull()
                ] as [String: Any]
            })
        case "set":
            guard let fields = arguments["cookie"] as? [String: Any], let name = fields["name"] as? String,
                  let value = fields["value"] as? String, let cookieDomain = fields["domain"] as? String else {
                throw AgentToolError("cookie needs name, value and domain")
            }
            var cookie: [String: Any] = [
                "name": name, "value": value, "path": fields["path"] as? String ?? "/",
                "secure": fields["secure"] as? Bool ?? false, "httpOnly": fields["httpOnly"] as? Bool ?? false
            ]
            // An IP address takes no domain cookie: the cookie is its host's alone, as Chrome makes it.
            let isAddress = cookieDomain.contains(":") || cookieDomain.allSatisfy { $0.isNumber || $0 == "." }
            cookie[isAddress ? "url" : "domain"] = isAddress ? "http://\(cookieDomain.contains(":") ? "[\(cookieDomain)]" : cookieDomain)/" : cookieDomain
            cookie["expires"] = fields["expires"] as? NSNumber
            if let sameSite = (fields["sameSite"] as? String)?.capitalized, ["Lax", "Strict", "None"].contains(sameSite) { cookie["sameSite"] = sameSite }
            _ = try await stitch.call("Network.setCookie", cookie)
            return "Set cookie \(name) for \(cookieDomain)"
        case "delete", "clear":
            guard let domain else { throw AgentToolError("\(arguments["action"] as? String ?? "") needs a domain") }
            // "com" would take every .com cookie of the profile.
            guard domain.contains(".") || domain == "localhost" else { throw AgentToolError("\(domain) is not a site's domain") }
            let name = arguments["name"] as? String
            if arguments["action"] as? String == "delete", name == nil { throw AgentToolError("delete needs a name") }
            let doomed = try await all().filter { cookie in
                covers(domain, bare(cookie["domain"] as? String ?? "")) && (name == nil || cookie["name"] as? String == name)
            }
            for cookie in doomed {
                _ = try await stitch.call("Network.deleteCookies", ["name": cookie["name"] ?? "", "domain": cookie["domain"] ?? "", "path": cookie["path"] ?? "/"])
            }
            return "Deleted \(doomed.count) cookies"
        default:
            throw AgentToolError("action must be get, set, delete or clear")
        }
    }

    /// The media features emulate sets, by its field: the protocol's feature name and the values it takes.
    static let mediaFeatures = [
        "colorScheme": ("prefers-color-scheme", ["light", "dark"]), "reducedMotion": ("prefers-reduced-motion", ["reduce", "no-preference"]),
        "contrast": ("prefers-contrast", ["more", "no-preference"])
    ]

    /// Every field is checked before any applies; the session keeps what is set, which ends with it.
    private static func emulate(_ arguments: [String: Any], stitch: AgentStitchSession) async throws -> String {
        var state = arguments["reset"] as? Bool == true ? [:] : stitch.emulation
        for field in ["userAgent", "deviceScaleFactor", "media"] + mediaFeatures.keys where arguments.keys.contains(field) {
            let value = arguments[field]
            guard let value, !(value is NSNull) else {
                state[field] = nil
                continue
            }
            if let (_, allowed) = mediaFeatures[field], !allowed.contains(value as? String ?? "") {
                throw AgentToolError("\(field) is one of \(allowed.joined(separator: ", ")) or null")
            }
            if field == "media", !["print", "screen"].contains(value as? String ?? "") { throw AgentToolError("media is print, screen or null") }
            if field == "userAgent", !(value is String) { throw AgentToolError("userAgent is a string or null") }
            if field == "deviceScaleFactor" {
                guard let scale = (value as? NSNumber)?.doubleValue, (0...10).contains(scale) else {
                    throw AgentToolError("deviceScaleFactor goes from 0 (the screen's) to 10")
                }
                state[field] = scale == 0 ? nil : scale
                continue
            }
            state[field] = value
        }
        stitch.emulation = state
        try await stitch.applyEmulation()
        return state.isEmpty ? "No emulation" : AgentTools.json(state)
    }

    /// The requests the session saw, in full: one by default, every matching one with all, as a HAR file with har.
    private static func networkResponse(_ arguments: [String: Any], stitch: AgentStitchSession) async throws -> String {
        let url = arguments["url"] as? String ?? ""
        let method = (arguments["method"] as? String)?.uppercased()
        var matching = stitch.requests.filter { request in
            (url.isEmpty || request.url.contains(url)) && (method == nil || request.method == method)
        }
        if let id = arguments["requestId"], !(id is NSNull) { matching = matching.filter { $0.id == "\(id)" } }
        let har = arguments["har"] as? Bool ?? false
        let all = har || arguments["all"] as? Bool == true
        if !all, !url.isEmpty, let exact = matching.last(where: { $0.url == url }) { matching = [exact] }
        matching = all ? Array(matching.suffix(200)) : matching.suffix(1).map { $0 }
        guard let first = matching.first else {
            throw AgentToolError("No request matches: only requests made after the agent's first call on the tab are known, reload to capture them")
        }
        let maxChars = har ? Int.max : Int(AgentInteractionTools.number(arguments["max_chars"]) ?? (all ? 2000 : 5000))
        var entries: [[String: Any]] = []
        for request in matching {
            var entry: [String: Any] = [
                "requestId": request.id, "method": request.method, "url": request.url, "type": request.type,
                "startMs": Int(((request.started - first.started) * 1000).rounded()),
                "requestHeaders": request.requestHeaders ?? [:]
            ]
            entry["status"] = request.status
            entry["statusText"] = request.statusText
            entry["mimeType"] = request.mimeType
            entry["responseHeaders"] = request.responseHeaders
            entry["ttfbMs"] = request.headersMs.map { Int($0.rounded()) }
            entry["durationMs"] = request.ended.map { Int((($0 - request.started) * 1000).rounded()) }
            entry["size"] = request.size
            entry["failure"] = request.failure
            entry["requestBody"] = request.postData.map { String($0.prefix(maxChars)) }
            if arguments["responseBody"] as? Bool != false, request.ended != nil, request.failure == nil,
               let reply = try? await stitch.call("Network.getResponseBody", ["requestId": request.id]) {
                var encoded = reply["base64Encoded"] as? Bool == true
                var body = reply["body"] as? String ?? ""
                // A text body in another charset comes as its bytes: it reads in that charset.
                let type = request.responseHeaders?.first { $0.key.lowercased() == "content-type" }?.value as? String ?? ""
                if encoded, let charset = type.lowercased().components(separatedBy: "charset=").dropFirst().first?.split(separator: ";").first,
                   case let cfEncoding = CFStringConvertIANACharSetNameToEncoding(String(charset).trimmingCharacters(in: .whitespaces) as CFString),
                   cfEncoding != kCFStringEncodingInvalidId, let data = Data(base64Encoded: body),
                   let text = String(data: data, encoding: String.Encoding(rawValue: CFStringConvertEncodingToNSStringEncoding(cfEncoding))) {
                    (encoded, body) = (false, text)
                }
                entry[encoded ? "bodyBase64" : "body"] = String(body.prefix(maxChars))
                if body.count > maxChars { entry["bodyTruncated"] = true }
            }
            entries.append(entry)
        }
        guard har else { return AgentTools.json(all ? entries : entries[0]) }
        let log: [String: Any] = ["log": ["version": "1.2", "creator": ["name": "Lilo", "version": "1"], "entries": entries.map { entry in
            [
                "startedDateTime": "", "time": entry["durationMs"] ?? 0,
                "request": ["method": entry["method"] ?? "", "url": entry["url"] ?? "", "headers": headers(entry["requestHeaders"]),
                            "postData": entry["requestBody"].map { ["text": $0] } ?? [:]],
                "response": ["status": entry["status"] ?? 0, "statusText": entry["statusText"] ?? "", "headers": headers(entry["responseHeaders"]),
                             "content": ["mimeType": entry["mimeType"] ?? "", "text": entry["body"] ?? entry["bodyBase64"] ?? "",
                                         "encoding": entry["bodyBase64"] == nil ? "" : "base64"]],
                "timings": ["wait": entry["ttfbMs"] ?? 0]
            ] as [String: Any]
        }]]
        let file = try save(try JSONSerialization.data(withJSONObject: log), prefix: "network", extension: "har")
        return "Saved the requests to \(file.path)"
    }

    private static func headers(_ value: Any?) -> [[String: String]] {
        (value as? [String: Any] ?? [:]).map { ["name": $0.key, "value": "\($0.value)"] }
    }

    // MARK: Network mocking, through the protocol's Fetch domain

    private static func networkMock(
        _ arguments: [String: Any], tab: Tab, view: StitchTabView, session: AgentSession, control: AgentControl
    ) async throws -> String {
        let stitch = try AgentStitch.session(view)
        switch arguments["action"] as? String {
        case "add":
            var rule = AgentStitchSession.MockRule(id: stitch.nextRuleId, fields: arguments.filter {
                ["urlPattern", "methods", "bodyPattern", "bodyJson", "stage", "response", "error", "modify", "delayMs"].contains($0.key)
            })
            for (field, pattern) in [("urlPattern", rule.fields["urlPattern"]), ("bodyPattern", rule.fields["bodyPattern"])] {
                guard let pattern = pattern as? String else { continue }
                guard let regex = try? NSRegularExpression(pattern: pattern) else { throw AgentToolError("\(field) is not a valid regex: \(pattern)") }
                if field == "urlPattern" { rule.url = regex } else { rule.body = regex }
            }
            if let error = rule.fields["error"] as? String, AgentStitchSession.MockRule.errorReasons[error] == nil {
                throw AgentToolError("error is General, AccessControl, Cancellation or Timeout")
            }
            if let path = (rule.fields["response"] as? [String: Any])?["path"] as? String {
                let template = (path as NSString).expandingTildeInPath
                guard template.hasPrefix("/") else { throw AgentToolError("path must be absolute: \(path)") }
                // With groups, what may be served is the folder holding the path's fixed part.
                let folder = template.firstIndex(of: "$").map { String(template[..<(template[..<$0].lastIndex(of: "/") ?? template.startIndex)]) }
                let root = URL(fileURLWithPath: folder ?? template).standardizedFileURL.path
                guard FileManager.default.fileExists(atPath: root) else { throw AgentToolError("No file at \(root)") }
                _ = try await control.approveUpload(URL(fileURLWithPath: root), tabId: tab.id, view: view, session: session)
                rule.servedRoot = folder == nil ? root : root + "/"
                rule.pathTemplate = template
            }
            stitch.nextRuleId += 1
            stitch.mockRules.append(rule)
            try await stitch.interceptRequests()
            return "Added rule \(rule.id)"
        case "remove":
            let id = (arguments["id"] as? NSNumber)?.intValue
            guard let index = stitch.mockRules.firstIndex(where: { $0.id == id }) else { throw AgentToolError("No rule \(arguments["id"] ?? "")") }
            stitch.mockRules.remove(at: index)
            try await stitch.interceptRequests()
            return "Removed rule \(id ?? 0)"
        case "list":
            return AgentTools.json(stitch.mockRules.map { rule in
                rule.fields.merging(["id": rule.id, "hits": rule.hits, "lastError": rule.lastError ?? NSNull()]) { $1 }
            })
        case "clear":
            stitch.mockRules = []
            try await stitch.interceptRequests()
            return "Removed every rule"
        default:
            throw AgentToolError("action must be add, remove, list or clear")
        }
    }
}
