import XCTest
@testable import Lilo

@MainActor
final class PermissionRequestQueueTests: XCTestCase {
    private var wc: MainWindowController!
    private var browserContext: TemporaryBrowserContext!

    override func setUp() async throws {
        try await super.setUp()
        browserContext = try await TemporaryBrowserContext()
        wc = MainWindowController(context: browserContext.context)
        if wc.profileContext == nil, let profileId = browserContext.context.profileManager!.defaultProfile?.id {
            wc.profileContext = try browserContext.context.profileContexts.context(for: profileId)
        }
    }

    override func tearDown() {
        wc = nil
        browserContext.tearDown()
        browserContext = nil
    }

    /// A window showing a space of profile `name` and a tab of it, which a decision is kept for.
    private func tabOfProfile(_ name: String) throws -> (window: MainWindowController, tabId: UUID, permissions: LiloCore) {
        let context = browserContext.context
        let profileId = try context.profileManager!.createProfile(name: name).id
        let space = try context.spaceManager!.createSpace(name: name, profileId: profileId, isPrivate: false)
        let window = makeTestWindow(context, showing: space.id)
        let tab = try XCTUnwrap(window.createTabStateFirst(url: nil))
        return (window, tab.id, try context.profileContexts.context(for: profileId).history)
    }

    func testConcurrentRequestsQueueAndResolveIndependently() throws {
        let (wc, tabId, permissions) = try tabOfProfile("P")
        var cameraAnswer: Bool?
        var microphoneAnswer: Bool?

        wc.enqueuePermissionRequest(tabId: tabId, type: "camera", origin: "https://call.example") { cameraAnswer = $0 }
        wc.enqueuePermissionRequest(tabId: tabId, type: "microphone", origin: "https://call.example") { microphoneAnswer = $0 }

        XCTAssertEqual(wc.pendingPermissionRequests.count, 2, "A second request must queue, not overwrite the first")
        XCTAssertNil(cameraAnswer)
        XCTAssertNil(microphoneAnswer)

        let cameraId = try XCTUnwrap(wc.pendingPermissionRequests.first?.id)
        let microphoneId = try XCTUnwrap(wc.pendingPermissionRequests.last?.id)

        wc.resolvePermissionRequest(requestId: cameraId, granted: true)
        XCTAssertEqual(cameraAnswer, true)
        XCTAssertNil(microphoneAnswer, "The queued request must wait for its own answer")

        wc.resolvePermissionRequest(requestId: microphoneId, granted: false)
        XCTAssertEqual(microphoneAnswer, false)
        XCTAssertTrue(wc.pendingPermissionRequests.isEmpty)

        XCTAssertEqual(permissions.permission(origin: "https://call.example", type: "camera"), true)
        XCTAssertEqual(permissions.permission(origin: "https://call.example", type: "microphone"), false)
    }

    func testADecisionStaysInItsProfile() throws {
        let work = try browserContext.context.profileManager!.createProfile(name: "Work")
        let workPermissions = try browserContext.context.profileContexts.context(for: work.id).history
        let (wc, tabId, permissions) = try tabOfProfile("P")
        wc.enqueuePermissionRequest(tabId: tabId, type: "camera", origin: "https://call.example") { _ in }

        wc.resolvePermissionRequest(requestId: try XCTUnwrap(wc.pendingPermissionRequests.first?.id), granted: true)

        XCTAssertEqual(permissions.permission(origin: "https://call.example", type: "camera"), true)
        XCTAssertNil(workPermissions.permission(origin: "https://call.example", type: "camera"), "another profile keeps its own decisions")
    }

    func testAPrivateSpaceInheritsOnlyBlocksAndKeepsItsOwnAnswersForItsLife() throws {
        let context = browserContext.context
        let profileId = try context.profileManager!.createProfile(name: "P").id
        let secret = try context.spaceManager!.createSpace(name: "S", profileId: profileId, isPrivate: true)
        let permissions = try context.profileContexts.context(for: profileId).history
        permissions.setPermission(origin: "https://call.example", type: "camera", granted: true)
        permissions.setPermission(origin: "https://ads.example", type: "location", granted: false)
        permissions.setPermission(origin: "https://call.example", type: "notifications", granted: true)
        let window = makeTestWindow(context, showing: secret.id)
        let tab = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "https://call.example/"), activate: true))

        XCTAssertNil(window.storedPermissionDecision(type: "camera", origin: "https://call.example", tabId: tab.id), "an allow is not inherited")
        XCTAssertEqual(window.storedPermissionDecision(type: "location", origin: "https://ads.example", tabId: tab.id), false)
        XCTAssertNil(window.storedPermissionDecision(type: "notifications", origin: "https://call.example", tabId: tab.id),
                     "Notification.permission reads \"default\", as in a normal space")
        let denied = expectation(description: "notifications are denied without asking")
        window.requestSitePermission(type: "notifications", origin: "https://call.example", tabId: tab.id) { granted in
            XCTAssertFalse(granted)
            denied.fulfill()
        }
        XCTAssertTrue(window.pendingPermissionRequests.isEmpty, "no prompt")
        wait(for: [denied], timeout: 5)

        window.enqueuePermissionRequest(tabId: tab.id, type: "camera", origin: "https://call.example") { _ in }
        window.resolvePermissionRequest(requestId: try XCTUnwrap(window.pendingPermissionRequests.first?.id), granted: false)

        XCTAssertEqual(window.storedPermissionDecision(type: "camera", origin: "https://call.example", tabId: tab.id), false)
        XCTAssertEqual(permissions.permission(origin: "https://call.example", type: "camera"), true, "the profile keeps its own decision")
        try context.spaceManager!.deleteSpace(id: secret.id)
        XCTAssertNil(context.privateSitePermissions[secret.id])
    }

    func testTabCloseDeniesItsPendingRequestsOnly() throws {
        let closingTab = UUID()
        let otherTab = UUID()
        var closedAnswer: Bool?
        var otherAnswer: Bool?

        wc.enqueuePermissionRequest(tabId: closingTab, type: "camera", origin: "https://a.example") { closedAnswer = $0 }
        wc.enqueuePermissionRequest(tabId: otherTab, type: "geolocation", origin: "https://b.example") { otherAnswer = $0 }

        wc.denyPermissionRequests(forTab: closingTab)

        XCTAssertEqual(closedAnswer, false)
        XCTAssertNil(otherAnswer)
        XCTAssertEqual(wc.pendingPermissionRequests.count, 1)
        XCTAssertEqual(wc.pendingPermissionRequests.first?.tabId, otherTab)
        XCTAssertNil(wc.profileContext?.history.permission(origin: "https://a.example", type: "camera"),
                     "A close-time denial must not be stored as a site decision")

        wc.resolvePermissionRequest(requestId: try XCTUnwrap(wc.pendingPermissionRequests.first?.id), granted: true)
        XCTAssertEqual(otherAnswer, true)
    }

    func testDismissedRequestDeniesWithoutStoringADecision() throws {
        var answer: Bool?
        wc.enqueuePermissionRequest(tabId: UUID(), type: "geolocation", origin: "https://maps.example") { answer = $0 }

        wc.resolvePermissionRequest(requestId: try XCTUnwrap(wc.pendingPermissionRequests.first?.id), granted: false, remember: false)

        XCTAssertEqual(answer, false)
        XCTAssertTrue(wc.pendingPermissionRequests.isEmpty)
        XCTAssertNil(wc.profileContext?.history.permission(origin: "https://maps.example", type: "geolocation"),
                     "A dismissal denies for now: the site may ask again")
    }

    func testTimeoutDeniesRequest() {
        wc.permissionRequestTimeout = 0.05
        let denied = expectation(description: "timeout denies the request")

        wc.enqueuePermissionRequest(tabId: UUID(), type: "notifications", origin: "https://slow.example") { granted in
            XCTAssertFalse(granted)
            denied.fulfill()
        }

        wait(for: [denied], timeout: 2)
        XCTAssertTrue(wc.pendingPermissionRequests.isEmpty)
    }

    func testResolveAfterFinishIsNoOp() throws {
        var answers: [Bool] = []
        wc.enqueuePermissionRequest(tabId: UUID(), type: "camera", origin: "https://a.example") { answers.append($0) }
        let id = try XCTUnwrap(wc.pendingPermissionRequests.first?.id)

        wc.resolvePermissionRequest(requestId: id, granted: true)
        wc.resolvePermissionRequest(requestId: id, granted: false)

        XCTAssertEqual(answers, [true], "Each completion handler must run exactly once")
    }

    func testAReloadedChromeGetsItsPendingPromptsBack() async throws {
        let context = browserContext.context
        let space = try context.spaceManager!.createSpace(name: "S", profileId: try context.profileManager!.createProfile(name: "P").id)
        let window = makeTestWindow(context, showing: space.id)
        defer { window.window?.close() }
        window.enqueuePermissionRequest(tabId: UUID(), type: "camera", origin: "https://call.example") { _ in }
        let pick = Task { await window.presentTabSharePicker(origin: "call.example", requester: nil) }
        // The picker task runs only once this test suspends.
        let picking = await pollUntil { !window.pendingTabSharePickerRequests.isEmpty }
        XCTAssertTrue(picking)
        let events = BridgeEventRecorder(window.bridgeRouter)

        window.sendInitialState()

        let choice = await pick.value
        XCTAssertEqual(choice, .cancel, "the page may ask again")
        XCTAssertEqual(events.data("permissionRequest").first?["origin"] as? String, "https://call.example")
        XCTAssertEqual(window.pendingPermissionRequests.count, 1, "the prompt still waits for its answer")
    }
}
