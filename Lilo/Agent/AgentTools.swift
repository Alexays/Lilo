import Foundation

/// The tools an agent sees, named and shaped like Claude in Chrome's so agents need nothing new.
@MainActor
enum AgentTools {
    static let definitions: [[String: Any]] = tabAndPageDefinitions + AgentInteractionTools.definitions + AgentDevTools.definitions + AgentFlows.definitions + AgentBrowserConfig.definitions
    static let toolNames = Set(definitions.compactMap { $0["name"] as? String })

    private static let tabAndPageDefinitions: [[String: Any]] = [
        tool("tabs_context_mcp", """
            Get context information about your tab group in Lilo's Agents space. Returns all tab IDs inside the group if it \
            exists. You must get the context at least once before using other browser tools so you know what tabs exist. \
            Each new conversation should create its own new tab (using tabs_create_mcp) rather than reusing existing tabs, \
            unless the user explicitly asks to use an existing tab. Each title gets its own group: conversations and subagents \
            sharing one connection stay apart by passing their own title, and come back to their group with the same title. \
            Use only the tabs you created or were given. The user's private tabs are never listed nor reachable. An error starting with [needs_user] means only the user can unblock it: ask them.
            """, [
                "createIfEmpty": prop("boolean", "Creates your tab group with an empty tab if none exists."),
                "title": prop("string", "What you are working on, in 2 to 4 words (\"Signup flow\", \"CSV export bug\"): your group's name the user sees, and which group is listed.")
            ]),
        tool("tabs_create_mcp", """
            Creates a new empty tab in your tab group, in the background. Tabs you create are yours to clean up: \
            close each one with tabs_close_mcp as soon as you no longer need it.
            """, [
                "title": prop("string", "What you are working on, in 2 to 4 words: your group's name the user sees, and which group the tab goes in."),
                "isolated": prop("boolean", """
                    True for a tab in your own private space: it shares no cookie, storage or sign-in with your other \
                    tabs, like a fresh visitor or a second user. Your isolated tabs share one cookie jar, gone when you disconnect.
                    """)
            ]),
        tool("tabs_close_mcp", "Closes a tab of your tab group.", ["tabId": prop("number", "The tab to close.")], required: ["tabId"]),
        tool("navigate", """
            Navigate a tab to a URL, go "back" or "forward" in its history, or "reload". Waits for redirects, \
            script ones included, and for the page to settle (loaded, no request in flight, DOM still), then gives the \
            final URL and title.
            A JSON or plain text response comes back in the reply.
            """, [
                "url": prop("string", "The URL to load (the scheme defaults to https://), or \"back\", \"forward\" or \"reload\"."),
                "tabId": prop("number", "The tab to navigate.")
            ], required: ["url", "tabId"]),
        tool("read_page", """
            Get an accessibility tree of the page: each element as role, name and a ref like [ref_N] that the other \
            tools accept. Use filter "interactive" for clickable and typable elements only. Iframes follow the page, \
            their refs prefixed by their frame (f1a2b3_ref_N). viewport: true keeps only the elements on or near \
            the screen, each with its box.
            """, [
                "tabId": prop("number", "The tab to read."),
                "filter": ["type": "string", "enum": ["interactive", "all"], "description": "\"all\" (default) or \"interactive\"."],
                "ref_id": prop("string", "Read only this element's subtree."),
                "depth": prop("number", "Maximum tree depth (default 15)."),
                "max_chars": prop("number", "Maximum characters of output (default 50000)."),
                "viewport": prop("boolean", "Only elements on or within 100 px of the screen's edge, each line ending in box=\"x,y,w,h\" in viewport pixels.")
            ], required: ["tabId"]),
        tool("find", "Find elements whose role, name or text contains `query`, case-insensitively. Returns up to 20 refs, of shown elements only.", [
            "query": prop("string", "Text to look for."), "tabId": prop("number", "The tab to search.")
        ], required: ["query", "tabId"]),
        tool("wait_for", """
            Wait until a text or an element shows, until it is gone, until a control is enabled, or until the tab \
            is at a URL: an upload finishing, a reply appearing, a Post button turning active, a redirect after \
            sign-in. Use it instead of sleeping or polling with javascript_tool. Takes one of text, selector, role \
            or url. Text, selector and role are checked in the page (not its frames) at once, then after each DOM \
            change, at most every 100 ms; url is checked at once, then when the tab's URL or loading state changes.
            """, [
                "text": prop("string", "Text that must show, case-insensitively."),
                "selector": prop("string", "A CSS selector, instead of text."),
                "role": prop("string", "An element's role as read_page gives it (button, link, textbox, heading...), instead of text."),
                "name": prop("string", "With role: part of the element's name as read_page gives it, case-insensitively."),
                "url": prop("string", "Part of the tab's URL, or with * for any run of characters a pattern for the whole URL (*/orders/*), case-sensitively. Takes no state."),
                "state": ["type": "string", "enum": ["visible", "hidden", "enabled"],
                          "description": "visible (default): until it shows; hidden: until it is gone; enabled: until the selector's or role's element shows, not disabled."],
                "timeout": prop("number", "Seconds, 10 by default, up to 50."),
                "tabId": prop("number", "The tab.")
            ], required: ["tabId"]),
        tool("get_page_text", "Extract the visible text of the page, article or main content first.", [
            "tabId": prop("number", "The tab to read."), "max_chars": prop("number", "Maximum characters of output (default 50000).")
        ], required: ["tabId"]),
        tool("form_input", """
            Set the value of a form element (input, textarea, select, checkbox, contenteditable) by ref. A native date, time \
            or color picker draws outside the page and never shows in a screenshot: set those inputs here instead of clicking. \
            The reply gives what the element holds right after its input and change events, with a warning when the page \
            changed or rejected the value; for a password, card or one-time code field, only whether it holds the value. \
            The reply also lists the page's structure changes the set caused.
            """, [
            "ref": prop("string", "The element's ref from read_page or find."),
            "value": ["type": ["string", "boolean", "number"], "description": "The value; a boolean for a checkbox."],
            "tabId": prop("number", "The tab.")
        ], required: ["ref", "value", "tabId"]),
        tool("javascript_tool", """
            Execute JavaScript in the page. Top-level await works, and the value of the last expression is returned. \
            It runs once, in the page as it is: for code that runs before the page's own scripts on every load, \
            like a guard or a stub, use emulate initScript. The user's approval covers clicks, Enter and fetch, not \
            this code: never use it to do what the user denied or has not allowed yet.
            """, [
                "action": ["type": "string", "enum": ["javascript_exec"], "description": "Always \"javascript_exec\"."],
                "text": prop("string", "The JavaScript code to run."),
                "timeout": prop("number", "Seconds before the call is stopped, 55 by default, up to 600: for a long fetch or wait. Past 60 s your MCP client may stop waiting first, unless it takes progress notifications."),
                "tabId": prop("number", "The tab.")
            ], required: ["action", "text", "tabId"]),
        tool("fetch", """
            Send an HTTP request from a tab, as its page would with fetch(): from its origin, under its CORS rules, \
            with its profile's cookies (credentials). A relative URL resolves against the page. Returns status, final \
            URL, response headers (never Set-Cookie or Authorization) and the body, cut at maxBytes with truncated: true. \
            In one of the user's profiles, a request other than GET or HEAD waits for the user's approval.
            """, [
                "url": prop("string", "The URL to request."),
                "method": prop("string", "GET by default."),
                "headers": ["type": "object", "description": "Request headers by name. The browser sets Cookie itself."],
                "body": ["type": ["string", "object", "array"], "description": "The request body: a string, or JSON for an object."],
                "credentials": ["type": "string", "enum": ["same-origin", "include", "omit"],
                                "description": "Which requests carry cookies, as fetch's option: same-origin by default, include for a cross-origin API that allows them."],
                "responseType": ["type": "string", "enum": ["text", "json", "base64"], "description": "How the body comes back: text (default), parsed json, or base64 for binary."],
                "maxBytes": prop("number", "Most bytes of the body read, 1048576 (1 MB) by default, up to 10485760."),
                "tabId": prop("number", "The tab whose page sends the request.")
            ], required: ["url", "tabId"])
    ]

    static func call(
        _ name: String, arguments: [String: Any], session: AgentSession, control: AgentControl
    ) async throws -> [AgentContent] {
        // A tab's tools drive its page over the page's own DevTools protocol.
        if arguments["tabId"] != nil, !name.hasPrefix("tabs_"), !name.hasPrefix("flow_") {
            let (tab, view, manager) = try await control.agentTab(arguments["tabId"], session: session)
            if let content = try await AgentStitch.call(name, arguments: arguments, tab: tab, view: view, manager: manager, session: session, control: control) {
                return content
            }
        }
        switch name {
        case "tabs_context_mcp":
            nameFolder(session, arguments["title"], control: control)
            let create = arguments["createIfEmpty"] as? Bool ?? false
            let isolated = control.isolatedTabs(of: session)
            let (folderId, space, host) = try control.agentFolder(for: session, create: create && isolated.isEmpty)
            guard folderId != nil || !isolated.isEmpty else {
                return [.text("No tab group exists yet. Call tabs_context_mcp with createIfEmpty: true, or tabs_create_mcp.")]
            }
            // A conversation's own tab shares its folder with its pages, but is never one of them.
            var tabs = folderId.map { control.tabs(inFolder: $0, spaceId: space.id).filter { $0.kind != .agent } } ?? []
            if tabs.isEmpty, isolated.isEmpty, create { tabs = [try control.createTab(inFolder: folderId, space: space, host: host)] }
            control.refreshControlledTabs()
            let entry = { (tab: Tab) -> [String: Any] in ["tabId": control.number(for: tab.id), "title": tab.title, "url": tab.url?.absoluteString ?? ""] }
            let available = tabs.map(entry) + isolated.map { entry($0).merging(["isolated": true]) { $1 } }
            return [.text(json(["availableTabs": available, "tabGroupId": folderId.map { $0.uuidString as Any } ?? NSNull()]))]
        case "tabs_create_mcp":
            nameFolder(session, arguments["title"], control: control)
            if arguments["isolated"] as? Bool == true {
                guard let (space, host) = try control.isolatedSpace(for: session, create: true) else {
                    throw AgentToolError("Could not create the private space")
                }
                let tab = try control.createTab(inFolder: nil, space: space, host: host)
                control.refreshControlledTabs()
                return [.text("Created new isolated tab, sharing no cookie or storage with your other tabs. Tab ID: \(control.number(for: tab.id))")]
            }
            let (folderId, space, host) = try control.agentFolder(for: session, create: true)
            guard let folderId else { throw AgentToolError("Could not create the tab folder") }
            let tab = try control.createTab(inFolder: folderId, space: space, host: host)
            control.refreshControlledTabs()
            return [.text("Created new tab. Tab ID: \(control.number(for: tab.id))")]
        case "tabs_close_mcp":
            let (tab, number, _, _) = try control.sessionTab(arguments["tabId"], session: session)
            try control.closeTab(tab)
            control.refreshControlledTabs()
            // The last blank tab of a space stays open.
            if let state = control.context?.browserState, state.durableTab(for: tab.id)?.tab.isClosed == false {
                throw AgentToolError("Tab \(number) did not close: it is the last blank tab of its space")
            }
            if control.isolatedTabs(of: session).isEmpty { control.dropIsolatedSpace(of: session) }
            return [.text("Closed tab \(number)")]
        default:
            if let content = try await AgentInteractionTools.call(name, arguments: arguments, session: session, control: control) { return content }
            if let content = try await AgentFlows.call(name, arguments: arguments, session: session, control: control) { return content }
            if let content = try await AgentBrowserConfig.call(name, arguments: arguments, session: session, control: control) { return content }
            throw AgentToolError("Unknown tool: \(name)")
        }
    }

    /// The task an agent names, whose folder its untitled calls use from then on: the untitled folder takes the
    /// first name, and every other task gets a folder of its own. A conversation Lilo started keeps its one folder.
    private static func nameFolder(_ session: AgentSession, _ title: Any?, control: AgentControl) {
        guard session.conversationSpaceId == nil,
              let title = (title as? String)?.trimmingCharacters(in: .whitespacesAndNewlines), !title.isEmpty else { return }
        session.title = String(title.prefix(60))
        guard session.folders[session.title] == nil, let untitled = session.folders.removeValue(forKey: nil) else { return }
        session.folders[session.title] = untitled
        control.renameFolder(of: session)
    }

    static let pageScript = Bundle.appResourceURL("AgentPage", extension: "js")
        .flatMap { try? String(contentsOf: $0, encoding: .utf8) } ?? ""

    /// Resolves true once the DOM held still for `quietMs`, false at `maxMs` or before the document completes.
    static let domQuietScript = """
        return await new Promise(resolve => {
          let quiet
          const done = settled => { observer.disconnect(); clearTimeout(quiet); clearTimeout(cap); resolve(settled) }
          const wait = () => { clearTimeout(quiet); quiet = setTimeout(() => done(document.readyState === 'complete'), quietMs) }
          const observer = new MutationObserver(wait)
          observer.observe(document, { subtree: true, childList: true, attributes: true, characterData: true })
          const cap = setTimeout(() => done(false), maxMs)
          wait()
        })
        """

    /// How long the DOM, then the network, must hold still for a page to count as settled.
    static var settleQuiet = (dom: Duration.milliseconds(200), network: Duration.milliseconds(500))

    /// Fragments allowed: a fetch body or a command's result can be a bare number, string or boolean, which
    /// JSONSerialization otherwise rejects with an exception, not an error.
    static func json(_ object: Any) -> String {
        // A NaN or a date raises past `try?`; the array wrapper lets the check accept fragments.
        guard JSONSerialization.isValidJSONObject([object]) else { return "{}" }
        return (try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys, .fragmentsAllowed])).flatMap { String(bytes: $0, encoding: .utf8) } ?? "{}"
    }

    static func tool(_ name: String, _ description: String, _ properties: [String: Any], required: [String] = []) -> [String: Any] {
        ["name": name, "description": description, "inputSchema": ["type": "object", "properties": properties, "required": required]]
    }

    static func prop(_ type: String, _ description: String) -> [String: Any] {
        ["type": type, "description": description]
    }
}
