import WebKit
import XCTest
@testable import Lilo

@MainActor
final class AgentRetentionTests: XCTestCase {
    func testAgentTabIsProtectedFromDiscard() {
        var agent = Tab(id: UUID())
        agent.isAgentControlled = true
        let user = Tab(id: UUID())
        let coordinator = TabLifecycleCoordinator(policy: .background)

        let protected = coordinator.protectedEngineIds(tabs: [agent, user], availableEngineIds: [agent.id, user.id])
        let keep = coordinator.activeSpaceEnginesToKeep(
            tabs: [agent, user], availableEngineIds: [agent.id, user.id], activeTabId: nil,
            activationHistory: [], maxLiveEngines: 0
        )

        XCTAssertEqual(protected, [agent.id])
        XCTAssertEqual(keep, [agent.id])
    }

    func testAnAwakeAgentTabRunsAtFullSpeedWhileHidden() throws {
        let tab = WKWebViewTab(configuration: WKWebViewConfiguration())
        defer { tab.teardown() }
        let preferences = tab.wkWebView.configuration.preferences
        let keys = ["pageVisibilityBasedProcessSuppressionEnabled", "hiddenPageDOMTimerThrottlingEnabled"]
        guard keys.allSatisfy({ preferences.responds(to: NSSelectorFromString("_\($0)")) }) else {
            throw XCTSkip("This WebKit has no hidden page throttling preferences")
        }
        let throttled = { keys.map { preferences.value(forKey: $0) as? Bool } }
        XCTAssertEqual(throttled(), [true, true])

        tab.isAgentControlled = true
        XCTAssertEqual(throttled(), [false, false], "what an agent measures in its hidden tab is not hidden-page throttling")

        tab.isAgentSleeping = true
        XCTAssertEqual(throttled(), [true, true])
    }
}
