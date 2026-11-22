import AppKit
import XCTest
@testable import Lilo

/// A conversation pane draws in the chrome, so its presses are the chrome's and never reach `view(for:)`: these pin
/// the routing that still focuses the pane.
@MainActor
final class SplitPaneChromePressTests: XCTestCase {
    private struct Setup {
        let browser: TemporaryBrowserContext
        let window: MainWindowController
        let webTabId: UUID
        let agentTabId: UUID
        let agentPaneCenter: NSPoint
    }

    private func makeSplit() async throws -> Setup {
        let browser = try await TemporaryBrowserContext()
        let context = browser.context
        let space = try context.spaceManager!.createSpace(name: "Work", profileId: try context.profileManager!.createProfile(name: "Test").id)
        let window = makeTestWindow(context, showing: space.id)
        // The lookup converts window points through the container: it needs a window home.
        try XCTUnwrap(window.window?.contentView).addSubview(window.contentContainerView)

        let webTabId = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "data:text/html,web"), activate: false)).id
        window.activateTabStateFirst(id: webTabId)
        let agent = Tab(title: "Summarize", kind: .agent, cwd: NSTemporaryDirectory(), agentId: "claude-acp")
        try window.applyBrowserCommand(.createTab(spaceId: space.id, tab: agent, activate: false))
        try window.applyBrowserCommand(.splitTabs(spaceId: space.id, tabId: agent.id, targetTabId: webTabId, vertical: false, before: false))

        let split = try XCTUnwrap(window.tabManager.activeSplit)
        _ = window.tabManager.contentView(forTabId: agent.id)
        window.splitPanes.show(split)
        let agentView = try XCTUnwrap(window.tabManager.loadedContentView(forTabId: agent.id))
        let center = window.contentContainerView.convert(
            NSPoint(x: agentView.frame.midX, y: agentView.frame.midY), to: nil)
        return Setup(browser: browser, window: window, webTabId: webTabId, agentTabId: agent.id, agentPaneCenter: center)
    }

    func testChromePressOnTheConversationPaneFocusesItsTab() async throws {
        let setup = try await makeSplit()
        defer { setup.browser.tearDown() }

        XCTAssertEqual(setup.window.tabManager.activeOpenTabId, setup.webTabId)
        setup.window.splitPanes.activatePaneForChromePress(atWindowPoint: setup.agentPaneCenter)
        XCTAssertEqual(setup.window.tabManager.activeOpenTabId, setup.agentTabId)
    }

    func testChromePressOnAWebPaneChangesNothing() async throws {
        let setup = try await makeSplit()
        defer { setup.browser.tearDown() }

        let container = setup.window.contentContainerView
        let webView = try XCTUnwrap(setup.window.tabManager.loadedContentView(forTabId: setup.webTabId))
        let webCenter = container.convert(NSPoint(x: webView.frame.midX, y: webView.frame.midY), to: nil)
        setup.window.splitPanes.activatePaneForChromePress(atWindowPoint: webCenter)
        XCTAssertEqual(setup.window.tabManager.activeOpenTabId, setup.webTabId)
    }
}
