import os
import XCTest
@testable import Lilo

/// A Lilo window showing a space, agent control on a private socket, and one connected MCP client.
@MainActor
class AgentToolTestCase: XCTestCase {
    /// The clients the tests connect as, allowed for this process as the user allowing each once would.
    static var allowedClientsJSON: String {
        let identity = AgentControl.clientIdentity(peer: getpid()).identity
        return #"{"Test Agent": ["\#(identity)"], "Codex": ["\#(identity)"], "claude-code": ["\#(identity)"]}"#
    }

    var browserContext: TemporaryBrowserContext!
    var window: MainWindowController!
    var control: AgentControl!
    var client: AgentTestClient!
    var space: Space!
    // sun_path holds 104 bytes: the test temporary directory is too deep for it.
    let socketURL = URL(fileURLWithPath: "/tmp/lilo-agent-\(UUID().uuidString.prefix(8)).sock")

    /// Serves each page a test shows at its own path: a Stitch tab loads http, never a data: URL.
    private(set) var pages: TinyHTTPServer!
    private let served = OSAllocatedUnfairLock(initialState: [String: String]())

    var context: BrowserContext { browserContext.context }
    /// The app's settle times, for a test of the settling itself: the others settle in a fraction of them.
    let productSettle = AgentTools.settleQuiet

    override func setUp() async throws {
        try await super.setUp()
        let served = served
        pages = try await TinyHTTPServer { request in
            let path = request.split(separator: " ").dropFirst().first.map(String.init) ?? ""
            return served.withLock { $0[path] }.map { ("200 OK", ["Content-Type: text/html; charset=utf-8"], Data($0.utf8)) }
                ?? ("404 Not Found", ["Content-Type: text/plain"], Data())
        }
        browserContext = try await TemporaryBrowserContext()
        let profileId = try context.profileManager!.createProfile(name: "P").id
        space = try context.spaceManager!.createSpace(name: "S", profileId: profileId)
        window = MainWindowController(context: context)
        // Transparent, off screen and never key: nothing shows to whoever runs the tests, and their
        // keyboard stays theirs. A titled window ordered in is pulled on screen, so it moves out after.
        let nsWindow = try XCTUnwrap(window.window)
        nsWindow.orderFrontRegardless()
        nsWindow.setFrame(NSRect(x: -20000, y: -20000, width: 1000, height: 700), display: false)
        let container = NSView(frame: NSRect(x: 0, y: 0, width: 1000, height: 650))
        try XCTUnwrap(nsWindow.contentView).addSubview(container)
        window.contentContainerView = container
        context.windows.add(window)
        window.switchToSpace(space.id)
        window.createTabStateFirst(url: URL(string: "about:blank"))
        context.settingsStore!.set("stitchWebTabs", value: "true")
        context.settingsStore!.set("agentAllowedClients", value: Self.allowedClientsJSON)
        // A disconnect ends the session at once, as when no bridge reconnects.
        AgentControl.reconnectGrace = .zero
        AgentTools.settleQuiet = (dom: .milliseconds(20), network: .milliseconds(50))
        control = AgentControl(context: context, socketURL: socketURL)
        context.agentControl = control
        control.setEnabled(true)
        client = try AgentTestClient(path: socketURL)
        _ = await client.initialize(name: "Test Agent")
    }

    override func tearDown() {
        AgentTools.settleQuiet = productSettle
        pages = nil
        client = nil
        control.setEnabled(false)
        // A real close: leaving the registry, its space and its event monitors lets the window go.
        window.window?.close()
        control = nil
        window = nil
        browserContext.tearDown()
        browserContext = nil
        super.tearDown()
    }

    /// Creates an agent tab and returns its number.
    func newAgentTab() async throws -> Int {
        let reply = await client.callTool("tabs_create_mcp")
        XCTAssertFalse(reply.isError, reply.text)
        return try XCTUnwrap(reply.text.split(separator: " ").last.flatMap { Int($0) })
    }

    /// The URL of a page showing `html`, served by the test's local server.
    func pageURL(showing html: String) -> String {
        let path = "/page/\(UUID().uuidString)"
        served.withLock { $0[path] = html }
        return "http://127.0.0.1:\(pages.port)\(path)"
    }

    /// Creates an agent tab showing `html`, and returns its number.
    func agentTab(showing html: String) async throws -> Int {
        let tabId = try await newAgentTab()
        let reply = await client.callTool("navigate", ["tabId": tabId, "url": pageURL(showing: html)])
        XCTAssertFalse(reply.isError, reply.text)
        return tabId
    }

    func view(forTab number: Int) throws -> StitchTabView {
        let id = try XCTUnwrap(control.tabNumbers.first { $0.value == number }?.key)
        return try XCTUnwrap(context.stitchTabs.view(for: id))
    }

    /// The Agents space of the agents' own profile, where agents work by default, once the first one opened a tab.
    var agentsSpaceId: UUID? {
        context.settingsStore!.get(AgentControl.agentsProfileKey).flatMap(UUID.init(uuidString:)).flatMap { control.agentsSpace(in: $0)?.id }
    }

    /// Switches `client` to the user's profile P, allowing it as the user would.
    @discardableResult
    func switchToUserProfile(_ client: AgentTestClient? = nil) async -> (text: String, isError: Bool, images: [Data], meta: [String: Any]) {
        let client = client ?? self.client!
        let switching = Task { await client.callTool("switch_profile", ["profile": "P"]) }
        await pollUntil(timeout: 5) { !self.control.pendingConsentAnswers.isEmpty }
        if let request = control.pendingConsentAnswers.keys.first { control.answerConsent(request, granted: true) }
        return await switching.value
    }

    /// The value of `script` in the page's own world, its promise awaited.
    func js(_ script: String, tab: Int) async throws -> Any? {
        let reply = try await AgentStitch.session(try view(forTab: tab)).call("Runtime.evaluate", [
            "expression": script, "returnByValue": true, "awaitPromise": true
        ])
        if let details = reply["exceptionDetails"] as? [String: Any] { throw AgentToolError(AgentStitchSession.describe(details)) }
        let value = (reply["result"] as? [String: Any])?["value"]
        return value is NSNull ? nil : value
    }

    func availableTabs(_ client: AgentTestClient? = nil) async throws -> [[String: Any]] {
        let reply = await (client ?? self.client).callTool("tabs_context_mcp")
        let object = try JSONSerialization.jsonObject(with: Data(reply.text.utf8)) as? [String: Any]
        return object?["availableTabs"] as? [[String: Any]] ?? []
    }
}
