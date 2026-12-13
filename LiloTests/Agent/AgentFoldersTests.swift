import XCTest
@testable import Lilo

@MainActor
final class AgentFoldersTests: AgentToolTestCase {
    private func tabId(of number: Int) throws -> UUID {
        try XCTUnwrap(control.tabNumbers.first { $0.value == number }?.key)
    }

    private func folderName(of client: AgentTestClient) async throws -> String {
        let reply = await client.callTool("tabs_context_mcp")
        let object = try JSONSerialization.jsonObject(with: Data(reply.text.utf8)) as? [String: Any]
        let id = try XCTUnwrap((object?["tabGroupId"] as? String).flatMap(UUID.init(uuidString:)), reply.text)
        return try XCTUnwrap(context.browserState.folders(of: XCTUnwrap(agentsSpaceId)).first { $0.id == id }?.name)
    }

    func testEachConversationGetsItsOwnFolder() async throws {
        let first = try AgentTestClient(path: socketURL)
        _ = await first.initialize(name: "Codex")
        let second = try AgentTestClient(path: socketURL)
        _ = await second.initialize(name: "Codex")
        _ = await first.callTool("tabs_create_mcp")
        _ = await second.callTool("tabs_create_mcp")

        let firstTabs = try await availableTabs(first)
        let secondTabs = try await availableTabs(second)

        XCTAssertEqual(firstTabs.count, 1)
        XCTAssertEqual(secondTabs.count, 1)
        XCTAssertNotEqual(firstTabs.first?["tabId"] as? Int, secondTabs.first?["tabId"] as? Int, "neither sees the other's tabs")
    }

    func testTabsStayTheAgentsWhileNoWindowIsOpen() async throws {
        let id = try tabId(of: try await newAgentTab())

        context.windows.remove(window)
        control.refreshControlledTabs()
        context.windows.add(window)

        XCTAssertEqual(context.browserState.runtimeOverlay.applied(to: Tab(id: id)).isAgentControlled, true)
    }

    func testFolderIsNamedAfterTheTask() async throws {
        _ = await client.callTool("tabs_create_mcp", ["title": "Signup flow"])

        let name = try await folderName(of: client)

        XCTAssertEqual(name, "Signup flow")
    }

    func testEachTaskOfOneConnectionGetsItsOwnFolder() async throws {
        // An agent app's chats share one lilo-mcp: each names its own task.
        let signup = await client.callTool("tabs_create_mcp", ["title": "Signup flow"])
        let export = await client.callTool("tabs_create_mcp", ["title": "CSV export bug"])
        let signupTab = try XCTUnwrap(signup.text.split(separator: " ").last.flatMap { Int($0) }, signup.text)
        let exportTab = try XCTUnwrap(export.text.split(separator: " ").last.flatMap { Int($0) }, export.text)

        let listed = await client.callTool("tabs_context_mcp", ["title": "Signup flow"])
        let object = try JSONSerialization.jsonObject(with: Data(listed.text.utf8)) as? [String: Any]
        let folders = try context.browserState.folders(of: XCTUnwrap(agentsSpaceId))

        XCTAssertEqual(Set(folders.map(\.name)), ["Signup flow", "CSV export bug"])
        XCTAssertEqual((object?["availableTabs"] as? [[String: Any]])?.map { $0["tabId"] as? Int }, [signupTab])
        let navigated = await client.callTool("navigate", ["tabId": exportTab, "url": "about:blank"])
        XCTAssertFalse(navigated.isError, "a tab of the other task stays reachable: \(navigated.text)")
    }

    func testFolderIsNamedAfterTheProjectWithoutATitle() async throws {
        let agent = try AgentTestClient(path: socketURL)
        agent.roots = ["file:///Users/me/Projects/lilo"]
        _ = await agent.initialize(name: "claude-code")
        _ = await agent.callTool("tabs_create_mcp")

        let name = try await folderName(of: agent)

        XCTAssertEqual(name, "Claude Code - lilo")
    }

    func testFolderNameFallsBackToTheClientAndTime() async throws {
        let agent = try AgentTestClient(path: socketURL)
        _ = await agent.initialize(name: "claude-code")
        _ = await agent.callTool("tabs_create_mcp")

        let name = try await folderName(of: agent)

        XCTAssertTrue(name.hasPrefix("Claude Code - "), name)
    }

    func testAgentsSpaceStartsCleanEachRun() async throws {
        _ = try await newAgentTab()
        client.close()
        control.setEnabled(false)
        let relaunched = AgentControl(context: context, socketURL: socketURL)
        relaunched.setEnabled(true)
        defer { relaunched.setEnabled(false) }
        let agent = try AgentTestClient(path: socketURL)
        _ = await agent.initialize()

        _ = await agent.callTool("tabs_create_mcp")

        let folders = context.browserState.folders(of: try XCTUnwrap(agentsSpaceId))
        XCTAssertEqual(folders.count, 1, "the last run's folder is gone")
    }

    func testTheFirstAgentOfARunKeepsTheFoldersTheUserMadeOrLockedInTheAgentsSpace() async throws {
        _ = try await newAgentTab()
        let spaceId = try XCTUnwrap(agentsSpaceId)
        let lockedId = try XCTUnwrap(context.browserState.folders(of: spaceId).first?.id)
        _ = try window.applyBrowserCommand(.setFolderLock(spaceId: spaceId, folderId: lockedId, lock: FolderLock(allowsBiometrics: false)))
        let other = try AgentTestClient(path: socketURL)
        _ = await other.initialize(name: "Codex")
        _ = await other.callTool("tabs_create_mcp")
        let userFolder = TabFolder(spaceId: spaceId, name: "Mine")
        _ = try window.applyBrowserCommand(.createFolder(spaceId: spaceId, folder: userFolder, section: .unpinned))
        control.cleanedAgentsSpaceIds = []
        let next = try AgentTestClient(path: socketURL)
        _ = await next.initialize(name: "Gemini")

        _ = await next.callTool("tabs_create_mcp")

        let left = Set(context.browserState.folders(of: spaceId).map(\.id))
        XCTAssertTrue(left.contains(userFolder.id), "a folder the user made stays")
        XCTAssertTrue(left.contains(lockedId), "a locked folder stays")
        XCTAssertEqual(left.count, 3, "the other past agent folder goes, the new agent's comes")
    }

    func testResetWipesTheAgentsProfile() async throws {
        let number = try await agentTab(showing: "<!doctype html><p>site</p>")
        _ = await client.callTool("javascript_tool", ["tabId": number, "action": "javascript_exec", "text": "localStorage.setItem('agent', 'x')"])

        let reply = await client.callTool("reset_profile")

        XCTAssertFalse(reply.isError, reply.text)
        // The reset reloads the agent's tab: its page reads the wiped storage once it loaded again.
        let wiped = await pollUntil { (try? await self.js("localStorage.getItem('agent') === null", tab: number)) as? Bool == true }
        XCTAssertTrue(wiped, "nothing the agent stored outlives the reset")
    }

    func testResetWaitsForOtherAgentsInTheAgentsProfile() async throws {
        let other = try AgentTestClient(path: socketURL)
        _ = await other.initialize(name: "Codex")
        _ = await other.callTool("tabs_create_mcp")

        let reset = await client.callTool("reset_profile")

        XCTAssertTrue(reset.text.contains("Another agent is working"), reset.text)
        XCTAssertTrue(reset.text.contains("Codex"), "the refusal names the folder in the way")
        await switchToUserProfile(other)
        let alone = await client.callTool("reset_profile")
        XCTAssertFalse(alone.isError, "an agent in another profile holds none of it: \(alone.text)")
    }

    func testResetWaitsForTheOtherAgentToCloseItsTabs() async throws {
        let other = try AgentTestClient(path: socketURL)
        _ = await other.initialize(name: "Codex")
        let created = await other.callTool("tabs_create_mcp")
        let otherTab = try XCTUnwrap(created.text.split(separator: " ").last.flatMap { Int($0) })

        let reset = Task { [client] in await client!.callTool("reset_profile", ["wait": 10]) }
        try await Task.sleep(for: .milliseconds(500))
        _ = await other.callTool("tabs_close_mcp", ["tabId": otherTab])
        let reply = await reset.value

        XCTAssertFalse(reply.isError, reply.text)
    }

    func testAnAgentWhoseFolderTheUserDeletedDoesNotHoldTheProfile() async throws {
        let other = try AgentTestClient(path: socketURL)
        _ = await other.initialize(name: "Codex")
        _ = await other.callTool("tabs_create_mcp")
        let spaceId = try XCTUnwrap(agentsSpaceId)
        for folder in context.browserState.folders(of: spaceId) {
            _ = try window.applyBrowserCommand(.deleteFolderWithTabs(spaceId: spaceId, folderId: folder.id))
        }

        let reset = await client.callTool("reset_profile")

        XCTAssertFalse(reset.isError, reset.text)
    }

    func testTheFirstAgentOfARunClosesBlankTabsLeftInTheAgentsSpace() async throws {
        _ = try await newAgentTab()
        let spaceId = try XCTUnwrap(agentsSpaceId)
        let blank = Tab(spaceId: spaceId)
        _ = try window.applyBrowserCommand(.createTab(spaceId: spaceId, tab: blank, activate: false))
        control.cleanedAgentsSpaceIds = []

        _ = await client.callTool("tabs_context_mcp")

        XCTAssertFalse(isOpen(blank.id, in: spaceId))
    }

    func testThePastFolderTheFirstAgentOfARunDeletesLeavesTheWindowShowingIt() async throws {
        let past = try await agentTab(showing: "<p>past</p>")
        let spaceId = try XCTUnwrap(agentsSpaceId)
        let pastId = try tabId(of: past)
        window.switchToSpace(spaceId)
        window.activateTabStateFirst(id: pastId)
        XCTAssertEqual(window.tabManager.activeTabId, pastId)
        control.cleanedAgentsSpaceIds = []
        let next = try AgentTestClient(path: socketURL)
        _ = await next.initialize(name: "Codex")

        _ = await next.callTool("tabs_create_mcp")

        XCTAssertFalse(isOpen(pastId, in: spaceId))
        XCTAssertNotEqual(window.tabManager.activeTabId, pastId)
        let gone = await pollUntil(timeout: 2) { self.context.stitchTabs.view(for: pastId) == nil }
        XCTAssertTrue(gone, "the deleted tab's page goes with it")
    }

    func testAnIdleAgentDoesNotHoldTheProfile() async throws {
        let other = try AgentTestClient(path: socketURL)
        _ = await other.initialize(name: "Codex")

        let reset = await client.callTool("reset_profile")

        XCTAssertFalse(reset.isError, reset.text)
    }

    func testResetRefusedInAUserProfile() async throws {
        _ = try await newAgentTab()
        await switchToUserProfile()

        let reply = await client.callTool("reset_profile")

        XCTAssertTrue(reply.isError)
        XCTAssertTrue(reply.text.contains("never reset"), reply.text)
    }

    func testTabsCreatedInBackground() async throws {
        let activeBefore = window.tabManager.activeTabId

        let number = try await agentTab(showing: "<p>background</p>")

        XCTAssertEqual(window.tabManager.activeTabId, activeBefore, "the user's tab stays the shown one")
        XCTAssertEqual(context.browserState.runtimeOverlay.applied(to: Tab(id: try tabId(of: number))).isAgentControlled, true)
        let view = try self.view(forTab: number)
        XCTAssertNil(unsafe view.window, "rendering off screen, in no window of the user's")
        XCTAssertEqual(view.frame.size, AgentStitch.viewport)
    }

    func testClosedTabReportsNotFound() async throws {
        let number = try await newAgentTab()
        _ = try window.applyBrowserCommand(.closeTab(spaceId: try XCTUnwrap(agentsSpaceId), tabId: try tabId(of: number)))

        let reply = await client.callTool("navigate", ["tabId": number, "url": "about:blank"])

        XCTAssertTrue(reply.isError)
        XCTAssertTrue(reply.text.contains("not found"), reply.text)
    }

    func testHandedTabJoinsFolder() async throws {
        _ = try await newAgentTab()
        let agentsSpace = try XCTUnwrap(agentsSpaceId)
        let folderId = try XCTUnwrap(control.agentFolder(for: XCTUnwrap(control.sessions.first), create: false).folderId)
        let userTab = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "about:blank"), activate: false))
        _ = try window.applyBrowserCommand(.moveTabToSpace(tabId: userTab.id, sourceSpaceId: space.id, targetSpaceId: agentsSpace, allowsPinnedTabs: false))
        _ = try window.applyBrowserCommand(.moveSidebarItem(
            spaceId: agentsSpace, kind: .tab, itemId: userTab.id, parentFolderId: folderId, section: .unpinned, insert: .index(1)
        ))

        let tabs = try await availableTabs()

        XCTAssertEqual(tabs.count, 2, "a tab moved into the agent's folder is handed to it")
    }

    func testNavigateLoadsLocalDevServerOverHTTP() async throws {
        let number = try await newAgentTab()

        _ = await client.callTool("navigate", ["tabId": number, "url": "localhost:9"])

        XCTAssertEqual(try view(forTab: number).url?.scheme, "http")
    }

    func testTabMovedOutOfFolderIsNoLongerVisibleAndShowsItsOwnDialogs() async throws {
        let number = try await agentTab(showing: "<p>moved</p>")
        let view = try self.view(forTab: number)
        let id = try tabId(of: number)
        _ = try window.applyBrowserCommand(.moveSidebarItem(
            spaceId: try XCTUnwrap(agentsSpaceId), kind: .tab, itemId: id, parentFolderId: nil, section: .unpinned, insert: .index(0)
        ))

        XCTAssertNil(view.agentDialogHandler, "a tab no agent drives answers no dialog by itself")
        XCTAssertEqual(context.browserState.runtimeOverlay.applied(to: Tab(id: id)).isAgentControlled, false)
        XCTAssertFalse(view.subviews.contains { $0 is AgentFrameView })
        let tabs = try await availableTabs()
        XCTAssertTrue(tabs.isEmpty)
    }

    func testAgentLeavesAViewShownInAnotherWindowWhereItIs() async throws {
        let number = try await agentTab(showing: "<p>elsewhere</p>")
        let view = try self.view(forTab: number)
        let other = NSWindow(contentRect: NSRect(x: -20000, y: -20000, width: 400, height: 300), styleMask: [.borderless], backing: .buffered, defer: false)
        other.contentView?.addSubview(view)

        _ = await client.callTool("read_page", ["tabId": number])

        XCTAssertTrue(unsafe view.window === other)
    }

    func testAConversationsAgentNeverDrivesTheConversationsOwnTab() async throws {
        let folder = TabFolder(spaceId: space.id, name: "Conversation", color: "#795ceb")
        let agentTab = Tab(title: "Conversation", spaceId: space.id, kind: .agent, cwd: NSTemporaryDirectory(), agentId: "test-agent")
        _ = try window.applyBrowserCommand(.createFolder(spaceId: space.id, folder: folder, section: .unpinned))
        _ = try window.applyBrowserCommand(.createTab(spaceId: space.id, tab: agentTab, activate: false))
        _ = try window.applyBrowserCommand(.moveSidebarItem(
            spaceId: space.id, kind: .tab, itemId: agentTab.id, parentFolderId: folder.id, section: .unpinned, insert: .index(0)
        ))
        let session = try XCTUnwrap(control.sessions.first)
        session.conversationSpaceId = space.id
        session.conversationTabId = agentTab.id
        session.folders[nil] = folder.id
        let conversationNumber = control.number(for: agentTab.id)

        let reply = await client.callTool("tabs_context_mcp", ["createIfEmpty": true])

        XCTAssertFalse(reply.isError, reply.text)
        let listed = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(reply.text.utf8)) as? [String: Any])
        let numbers = (listed["availableTabs"] as? [[String: Any]] ?? []).compactMap { $0["tabId"] as? Int }
        XCTAssertEqual(numbers.count, 1)
        XCTAssertFalse(numbers.contains(conversationNumber), "the conversation is not one of its pages")
        let pages = control.tabs(inFolder: folder.id, spaceId: space.id).filter { $0.kind == .web }
        XCTAssertEqual(pages.count, 1, "a page of its own opens under the conversation")
        let navigate = await client.callTool("navigate", ["tabId": conversationNumber, "url": "about:blank"])
        XCTAssertTrue(navigate.isError, "the conversation's tab never loads a page")
    }

    func testAConversationsAgentOpensItsTabsWhereTheConversationMoved() async throws {
        let first = TabFolder(spaceId: space.id, name: "Before", color: "#795ceb")
        let moved = TabFolder(spaceId: space.id, name: "After", color: "#795ceb")
        let agentTab = Tab(title: "Conversation", spaceId: space.id, kind: .agent, cwd: NSTemporaryDirectory(), agentId: "test-agent")
        _ = try window.applyBrowserCommand(.createFolder(spaceId: space.id, folder: first, section: .unpinned))
        _ = try window.applyBrowserCommand(.createFolder(spaceId: space.id, folder: moved, section: .unpinned))
        _ = try window.applyBrowserCommand(.createTab(spaceId: space.id, tab: agentTab, activate: false))
        _ = try window.applyBrowserCommand(.moveSidebarItem(
            spaceId: space.id, kind: .tab, itemId: agentTab.id, parentFolderId: moved.id, section: .unpinned, insert: .index(0)
        ))
        let session = try XCTUnwrap(control.sessions.first)
        session.conversationSpaceId = space.id
        session.conversationTabId = agentTab.id
        session.folders[nil] = first.id

        let number = try await newAgentTab()

        let tabId = try tabId(of: number)
        XCTAssertEqual(context.browserState.durableTab(for: tabId)?.tab.groupId, moved.id, "the page goes where the conversation is now")
    }

    func testAFoldedFolderUnfoldsForItsFirstPageOnly() throws {
        let folder = TabFolder(spaceId: space.id, name: "Conversation", color: "#795ceb", isCollapsed: true)
        _ = try window.applyBrowserCommand(.createFolder(spaceId: space.id, folder: folder, section: .unpinned))
        let isCollapsed = { self.context.browserState.folders(of: self.space.id).first { $0.id == folder.id }?.isCollapsed }

        _ = try control.createTab(inFolder: folder.id, space: space, host: window)
        XCTAssertEqual(isCollapsed(), false, "the first page shows under the folder")

        _ = try window.applyBrowserCommand(.setFolderCollapsed(spaceId: space.id, folderId: folder.id, isCollapsed: true))
        _ = try control.createTab(inFolder: folder.id, space: space, host: window)
        XCTAssertEqual(isCollapsed(), true, "a folder the user folded again stays folded")
    }

    func testABridgeThatReconnectsKeepsItsTabsAndTheirSettings() async throws {
        AgentControl.reconnectGrace = .seconds(10)
        let number = try await agentTab(showing: "<p>page</p>")
        _ = await client.callTool("resize_window", ["tabId": number, "width": 500, "height": 400])
        client.close()
        await pollUntil(timeout: 5) { self.control.sessions.first?.connection.isClosed == true }

        let again = try AgentTestClient(path: socketURL)
        defer { again.close() }
        _ = await again.initialize(name: "Test Agent")

        let tabs = try await availableTabs(again)
        XCTAssertEqual(tabs.map { $0["tabId"] as? Int }, [number])
        let size = try await js("[innerWidth, innerHeight]", tab: number) as? [Int]
        XCTAssertEqual(size, [500, 400])
        XCTAssertEqual(control.sessions.count, 1, "the dropped session gave way to the new one")
    }

    func testAnAgentRelaunchedThroughANewLauncherKeepsItsTabs() async throws {
        AgentControl.reconnectGrace = .seconds(10)
        let number = try await newAgentTab()
        let dropped = try XCTUnwrap(control.sessions.first)
        XCTAssertFalse(dropped.identity.isEmpty, "the test client is signed")
        // Claude Desktop starts lilo-mcp through a `disclaimer` launcher: a new one, with a new pid, each time.
        dropped.clientPID = 99_999
        client.close()
        await pollUntil(timeout: 5) { dropped.connection.isClosed }

        let again = try AgentTestClient(path: socketURL)
        defer { again.close() }
        _ = await again.initialize(name: "Test Agent")

        let tabs = try await availableTabs(again)
        XCTAssertEqual(tabs.map { $0["tabId"] as? Int }, [number])
        XCTAssertEqual(control.sessions.count, 1, "the dropped session gave way to the new one")
    }

    func testAnotherLiveConversationOfTheSameAgentKeepsToItsOwnTabs() async throws {
        AgentControl.reconnectGrace = .seconds(10)
        _ = try await newAgentTab()
        let first = try XCTUnwrap(control.sessions.first)
        // Another Claude Code conversation: the same signed app, in a process of its own that still runs.
        first.clientPID = 1
        client.close()
        await pollUntil(timeout: 5) { first.connection.isClosed }

        let other = try AgentTestClient(path: socketURL)
        defer { other.close() }
        _ = await other.initialize(name: "Test Agent")

        let context = await other.callTool("tabs_context_mcp", [:])
        XCTAssertTrue(context.text.contains("No tab group exists yet"), context.text)
    }

    func testAgentConnectingAgainBeforeItsOldConnectionClosesKeepsItsTabs() async throws {
        AgentControl.reconnectGrace = .seconds(10)
        let number = try await newAgentTab()
        let again = try AgentTestClient(path: socketURL)
        defer { again.close() }
        _ = await again.initialize(name: "Test Agent")

        client.close()
        await pollUntil(timeout: 5) { self.control.sessions.count == 1 }

        let tabs = try await availableTabs(again)
        XCTAssertEqual(tabs.map { $0["tabId"] as? Int }, [number])
    }

    func testTabClosedWithItsConversationSaysWhy() async throws {
        let number = try await newAgentTab()
        client.close()
        await pollUntil(timeout: 5) { self.control.sessions.isEmpty }
        let again = try AgentTestClient(path: socketURL)
        defer { again.close() }
        _ = await again.initialize(name: "Test Agent")

        let reply = await again.callTool("navigate", ["tabId": number, "url": "about:blank"])

        XCTAssertTrue(reply.isError)
        XCTAssertTrue(reply.text.contains("closed with the conversation"), reply.text)
    }

    func testTwoAgentsWorkInDifferentProfilesAtOnce() async throws {
        let mine = try await agentTab(showing: "<title>Mine</title>")
        let other = try AgentTestClient(path: socketURL)
        _ = await other.initialize(name: "Codex")
        await switchToUserProfile(other)
        let created = await other.callTool("tabs_create_mcp")
        let theirs = try XCTUnwrap(created.text.split(separator: " ").last.flatMap { Int($0) })

        let mineSpace = try XCTUnwrap(context.browserState.owningSpaceId(forTab: try tabId(of: mine)).flatMap(context.spaceManager!.space(with:)))
        let theirSpace = try XCTUnwrap(context.browserState.owningSpaceId(forTab: try tabId(of: theirs)).flatMap(context.spaceManager!.space(with:)))
        XCTAssertEqual(mineSpace.profileId, try control.agentsProfileId())
        XCTAssertEqual(theirSpace.profileId, space.profileId)
        XCTAssertNotEqual(theirSpace.id, space.id, "never in the user's own space")
        XCTAssertEqual(Set(context.settingsStore!.agentsSpaceIds), [mineSpace.id, theirSpace.id])
        let text = await client.callTool("get_page_text", ["tabId": mine])
        XCTAssertFalse(text.isError, "the other agent's switch left this one alone: \(text.text)")
        XCTAssertTrue(text.text.contains("Mine"), text.text)
    }

    func testSwitchingProfileMovesOnlyTheCallersFolder() async throws {
        let mine = try await agentTab(showing: "<title>Mine</title>")
        let other = try AgentTestClient(path: socketURL)
        _ = await other.initialize(name: "Codex")
        let created = await other.callTool("tabs_create_mcp")
        let theirs = try XCTUnwrap(created.text.split(separator: " ").last.flatMap { Int($0) })
        _ = await other.callTool("navigate", ["tabId": theirs, "url": pageURL(showing: "<title>Theirs</title>")])
        let theirView = try view(forTab: theirs)

        let reply = await switchToUserProfile()

        XCTAssertFalse(reply.isError, reply.text)
        let moved = try XCTUnwrap(context.browserState.owningSpaceId(forTab: try tabId(of: mine)).flatMap(context.spaceManager!.space(with:)))
        XCTAssertEqual(moved.profileId, space.profileId)
        XCTAssertEqual(context.browserState.owningSpaceId(forTab: try tabId(of: theirs)), agentsSpaceId, "the other agent's tab stays")
        XCTAssertTrue(try view(forTab: theirs) === theirView, "and keeps its page")
        let text = await client.callTool("get_page_text", ["tabId": mine])
        XCTAssertFalse(text.isError, "the tab came back in the new profile: \(text.text)")
        let theirText = await other.callTool("get_page_text", ["tabId": theirs])
        XCTAssertFalse(theirText.isError, theirText.text)
    }

    func testDeletingAProfileSendsItsAgentsBackToTheAgentsProfile() async throws {
        let number = try await newAgentTab()
        await switchToUserProfile()
        let userAgentsSpace = try XCTUnwrap(context.browserState.owningSpaceId(forTab: try tabId(of: number)))

        try control.returnAgents(from: try XCTUnwrap(context.spaceManager!.space(with: userAgentsSpace)))

        XCTAssertNil(context.spaceManager!.space(with: userAgentsSpace))
        XCTAssertEqual(context.browserState.owningSpaceId(forTab: try tabId(of: number)), agentsSpaceId)
        let list = await client.callTool("list_profiles")
        let profiles = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(list.text.utf8)) as? [[String: Any]])
        XCTAssertEqual(profiles.first { $0["current"] as? Bool == true }?["ephemeral"] as? Bool, true)
    }

    func testATabWhoseViewWasReplacedStaysTheAgents() async throws {
        let number = try await agentTab(showing: "<p>first</p>")
        context.stitchTabs.forget(try tabId(of: number))

        _ = await client.callTool("navigate", ["tabId": number, "url": pageURL(showing: "<p>back</p>")])

        let view = try self.view(forTab: number)
        XCTAssertNotNil(view.agentDialogHandler, "the new view keeps the agent's dialogs")
        XCTAssertTrue(view.subviews.contains { $0 is AgentFrameView })
    }

    func testAgentsWorkInTheirOwnSpaceAndEphemeralProfile() async throws {
        let id = try tabId(of: try await newAgentTab())

        let agentsSpace = try XCTUnwrap(context.spaceManager!.space(with: agentsSpaceId))
        XCTAssertEqual(context.browserState.owningSpaceId(forTab: id), agentsSpace.id)
        XCTAssertNotEqual(agentsSpace.id, space.id, "never in the user's space")
        XCTAssertEqual(agentsSpace.profileId, try control.agentsProfileId())
        XCTAssertNotEqual(agentsSpace.profileId, space.profileId, "none of the user's sign-ins by default")
    }

    func testListProfilesSaysWhichTheAgentsAndTheUserUse() async throws {
        _ = try await newAgentTab()

        let reply = await client.callTool("list_profiles")

        let profiles = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(reply.text.utf8)) as? [[String: Any]])
        let agents = try XCTUnwrap(profiles.first { $0["ephemeral"] as? Bool == true })
        let user = try XCTUnwrap(profiles.first { $0["id"] as? String == space.profileId.uuidString })
        XCTAssertEqual(agents["current"] as? Bool, true)
        XCTAssertEqual(user["usedByUser"] as? Bool, true)
        XCTAssertEqual(user["current"] as? Bool, false)
    }

    func testSwitchingToAUserProfileAsksOnceThenMovesTheTabs() async throws {
        let number = try await agentTab(showing: "<title>Moved</title>")
        let userProfile = try XCTUnwrap(context.profileManager!.profiles.first { $0.id == space.profileId })

        let switching = Task { [client] in await client!.callTool("switch_profile", ["profile": userProfile.name]) }
        await pollUntil(timeout: 5) { !self.control.pendingConsentAnswers.isEmpty }
        control.answerConsent(try XCTUnwrap(control.pendingConsentAnswers.keys.first), granted: true)
        let reply = await switching.value

        XCTAssertFalse(reply.isError, reply.text)
        let moved = context.browserState.owningSpaceId(forTab: try tabId(of: number)).flatMap(context.spaceManager!.space(with:))
        XCTAssertEqual(moved?.profileId, userProfile.id)
        let text = await client.callTool("get_page_text", ["tabId": number])
        XCTAssertFalse(text.isError, "the tab came back in the new profile: \(text.text)")

        _ = await client.callTool("switch_profile", ["profile": "Agents"])
        let again = await client.callTool("switch_profile", ["profile": userProfile.name])
        XCTAssertFalse(again.isError, again.text)
        XCTAssertTrue(control.pendingConsentAnswers.isEmpty, "asked once per profile")
    }

    func testLastAgentLeavingWipesTheAgentsProfile() async throws {
        let site = pageURL(showing: "<!doctype html><p>site</p>")
        let number = try await newAgentTab()
        _ = await client.callTool("navigate", ["tabId": number, "url": site])
        _ = await client.callTool("javascript_tool", ["tabId": number, "action": "javascript_exec", "text": "localStorage.setItem('left', 'behind'); document.cookie = 'k=v; max-age=3600'"])
        let idle = try AgentTestClient(path: socketURL)
        _ = await idle.initialize(name: "Codex")

        client.close()
        await pollUntil(timeout: 5) { self.control.sessions.count == 1 }

        let created = await idle.callTool("tabs_create_mcp")
        let next = try XCTUnwrap(created.text.split(separator: " ").last.flatMap { Int($0) }, created.text)
        var left: Any?
        let wiped = await pollUntil {
            _ = await idle.callTool("navigate", ["tabId": next, "url": site])
            left = try? await self.js("[localStorage.length, document.cookie].join()", tab: next)
            return left as? String == "0,"
        }
        XCTAssertTrue(wiped, "nothing an agent left reaches the next one: \(String(describing: left))")
    }

    func testTheWipeLeavesAUserProfilesAgentsSpaceAlone() async throws {
        let site = pageURL(showing: "<!doctype html><p>site</p>")
        let number = try await newAgentTab()
        await switchToUserProfile()
        _ = await client.callTool("navigate", ["tabId": number, "url": site])
        _ = await client.callTool("javascript_tool", ["tabId": number, "action": "javascript_exec", "text": "localStorage.setItem('mine', 'keep')"])
        let userAgentsSpace = try XCTUnwrap(context.browserState.owningSpaceId(forTab: try tabId(of: number)))

        let wiped = await control.wipeAgentsProfile()

        XCTAssertTrue(wiped, "an agent in a user profile does not hold the agents' one")
        XCTAssertNotNil(context.spaceManager!.space(with: userAgentsSpace))
        XCTAssertEqual(context.browserState.owningSpaceId(forTab: try tabId(of: number)), userAgentsSpace)
        _ = await client.callTool("navigate", ["tabId": number, "url": site])
        let kept = try await js("localStorage.getItem('mine')", tab: number) as? String
        XCTAssertEqual(kept, "keep", "the user's profile is never wiped")
    }

    func testAgentActionsRecordTheTabActedOn() async throws {
        let number = try await newAgentTab()
        let session = try XCTUnwrap(control.sessions.first)

        _ = await client.callTool("get_page_text", ["tabId": number])

        XCTAssertNotNil(session.actedOn[try tabId(of: number)], "the activity dot follows the tab the agent works on")
        XCTAssertEqual(session.activeCalls, 0)
    }

    func testIsolatedTabsShareNoCookieAndLeaveWithTheAgent() async throws {
        let url = pageURL(showing: "<!doctype html><p>site</p>")
        let normal = try await newAgentTab()
        _ = await client.callTool("navigate", ["tabId": normal, "url": url])
        _ = await client.callTool("javascript_tool", ["tabId": normal, "action": "javascript_exec", "text": "document.cookie = 'who=agent; max-age=600'"])
        let created = await client.callTool("tabs_create_mcp", ["isolated": true])
        let isolated = try XCTUnwrap(created.text.split(separator: " ").last.flatMap { Int($0) }, created.text)
        _ = await client.callTool("navigate", ["tabId": isolated, "url": url])

        let cookie = await client.callTool("javascript_tool", ["tabId": isolated, "action": "javascript_exec", "text": "document.cookie"])
        let listed = try await availableTabs()
        let isolatedSpace = try XCTUnwrap(context.spaceManager!.spaces.first { $0.isPrivate })
        let isPrivate = try !view(forTab: isolated).session.identifier.hasPrefix("persistent:")
        client.close()
        await pollUntil(timeout: 5) { self.context.spaceManager!.space(with: isolatedSpace.id) == nil }

        XCTAssertEqual(cookie.text, #""""#)
        XCTAssertTrue(isPrivate)
        XCTAssertEqual(listed.first { $0["tabId"] as? Int == isolated }?["isolated"] as? Bool, true)
        XCTAssertNil(listed.first { $0["tabId"] as? Int == normal }?["isolated"])
        XCTAssertNil(context.spaceManager!.space(with: isolatedSpace.id), "the private space goes with the agent")
    }

    func testClosingTheLastIsolatedTabDropsItsSpace() async throws {
        let first = await client.callTool("tabs_create_mcp", ["isolated": true])
        let second = await client.callTool("tabs_create_mcp", ["isolated": true])
        let tabIds = try [first, second].map { try XCTUnwrap($0.text.split(separator: " ").last.flatMap { Int($0) }, $0.text) }
        for tabId in tabIds { _ = await client.callTool("navigate", ["tabId": tabId, "url": pageURL(showing: "<p>page</p>")]) }
        let isolatedSpace = try XCTUnwrap(context.spaceManager!.spaces.first { $0.isPrivate })

        _ = await client.callTool("tabs_close_mcp", ["tabId": tabIds[0]])
        let keptWithATab = context.spaceManager!.space(with: isolatedSpace.id) != nil
        let closed = await client.callTool("tabs_close_mcp", ["tabId": tabIds[1]])

        XCTAssertFalse(closed.isError, closed.text)
        XCTAssertTrue(keptWithATab, "the space stays while one of its tabs is open")
        XCTAssertNil(context.spaceManager!.space(with: isolatedSpace.id), "an empty private space goes at once")
    }

    func testAgentLeavingGivesSleepBack() async throws {
        _ = try await newAgentTab()
        XCTAssertFalse(context.powerKeeper.state.working.isEmpty, "a tool call holds the Mac awake")

        client.close()
        await pollUntil(timeout: 5) { self.control.sessions.isEmpty }

        XCTAssertTrue(context.powerKeeper.state.working.isEmpty, "not for the quiet limit after the agent left")
    }

    func testAgentsSpaceStaysLastAfterANewSpace() async throws {
        _ = try await newAgentTab()
        let id = try XCTUnwrap(agentsSpaceId)

        _ = try context.spaceManager!.createSpace(name: "Later", profileId: space.profileId)
        let other = try XCTUnwrap(context.spaceManager!.spaces.first { $0.id != id && !$0.isPrivate })
        try context.spaceManager!.moveSpace(id: other.id, toIndex: .max)

        XCTAssertEqual(context.spaceManager!.spaces.last { !$0.isPrivate }?.id, id)
    }

    private func disconnect() async throws {
        client.close()
        await pollUntil(timeout: 5) { self.control.sessions.isEmpty }
    }

    private func isOpen(_ id: UUID, in spaceId: UUID) -> Bool {
        context.browserState.durableTab(for: id).map { $0.spaceId == spaceId && !$0.tab.isClosed } ?? false
    }

    func testAgentLeavingClosesItsTabs() async throws {
        let id = try tabId(of: try await agentTab(showing: "<p>leaving</p>"))
        let spaceId = try XCTUnwrap(agentsSpaceId)

        try await disconnect()

        XCTAssertFalse(isOpen(id, in: spaceId))
        XCTAssertNil(context.stitchTabs.view(for: id))
        XCTAssertTrue(context.browserState.folders(of: spaceId).isEmpty)
    }

    func testAgentLeavingKeepsTheTabsTheUserWatches() async throws {
        let id = try tabId(of: try await newAgentTab())
        let spaceId = try XCTUnwrap(agentsSpaceId)
        window.switchToSpace(spaceId)

        try await disconnect()

        XCTAssertTrue(isOpen(id, in: spaceId))
    }

    func testClosingTheLastAgentTabLeavesTheAgentsSpace() async throws {
        let id = try tabId(of: try await newAgentTab())
        let spaceId = try XCTUnwrap(agentsSpaceId)
        window.switchToSpace(spaceId)

        window.closeTabStateFirst(id: id, undoable: false)

        XCTAssertFalse(isOpen(id, in: spaceId))
        XCTAssertFalse(context.browserState.tabs(inSpace: spaceId).contains { !$0.isClosed }, "no blank tab left behind")
        XCTAssertNotEqual(window.tabManager.currentSpaceId, spaceId)
        XCTAssertNotNil(context.spaceManager!.space(with: spaceId), "hidden, not deleted: it keeps its profile")
    }
}
