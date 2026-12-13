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
}
