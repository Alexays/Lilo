import AppKit
import WebKit
import XCTest
@testable import Lilo

/// chrome.pageCapture's permission through the real gap router.
@MainActor
final class PageCaptureGapAPITests: XCTestCase {
    private var browserContext: TemporaryBrowserContext!
    private var window: MainWindowController!
    private var registry: ProfileExtensionRegistry!
    private var router: GapBridgeRouter!
    private var extensionId: String!
    private var directory: URL!

    override func setUp() async throws {
        try await super.setUp()
        browserContext = try await TemporaryBrowserContext()
        let context = browserContext.context
        let profileId = try context.profileManager!.createProfile(name: "P").id
        let space = try context.spaceManager!.createSpace(name: "S", profileId: profileId)
        registry = try context.profileContexts.context(for: profileId).extensions
        window = MainWindowController(context: context)
        let nsWindow = try XCTUnwrap(window.window)
        nsWindow.alphaValue = 0
        nsWindow.orderFrontRegardless()
        nsWindow.setFrame(NSRect(x: -20000, y: -20000, width: 1000, height: 700), display: false)
        let container = NSView(frame: NSRect(x: 0, y: 0, width: 1000, height: 650))
        try XCTUnwrap(nsWindow.contentView).addSubview(container)
        window.contentContainerView = container
        context.windows.add(window)
        window.switchToSpace(space.id)
        window.setupExtensions()
        router = context.engineFactory.gapRouter

        directory = FileManager.default.temporaryDirectory.appendingPathComponent("page-capture-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let manifest: [String: Any] = ["manifest_version": 3, "name": "Capture", "version": "1.0", "permissions": ["pageCapture"]]
        try JSONSerialization.data(withJSONObject: manifest).write(to: directory.appendingPathComponent("manifest.json"))
        try await registry.load(from: directory)
        extensionId = try XCTUnwrap(registry.loadedExtensions.first?.id)
    }

    override func tearDown() async throws {
        window.window?.close()
        window = nil
        registry = nil
        router = nil
        browserContext.tearDown()
        browserContext = nil
        try? FileManager.default.removeItem(at: directory)
        try await super.tearDown()
    }

    func testAnOptionalPageCaptureIsGrantedAtThePromptUntilUninstalled() async throws {
        let optional = directory.appendingPathComponent("optional", isDirectory: true)
        try FileManager.default.createDirectory(at: optional, withIntermediateDirectories: true)
        let manifest: [String: Any] = ["manifest_version": 3, "name": "Optional", "version": "1.0", "optional_permissions": ["pageCapture"]]
        try JSONSerialization.data(withJSONObject: manifest).write(to: optional.appendingPathComponent("manifest.json"))
        try await registry.load(from: optional)
        let id = try XCTUnwrap(registry.loadedExtensions.first { $0.id != extensionId }?.id)
        let route = { (method: String, params: [String: Any]) in
            await self.router.route(namespace: "permissions", method: method, params: params, extensionId: id, fromWorker: true, registry: self.registry)
        }
        let capture = { await self.router.route(namespace: "pageCapture", method: "saveAsMHTML", params: ["tab": ["windowPosition": 0, "index": 99]], extensionId: id, fromWorker: true, registry: self.registry) }
        let refused = await capture()
        XCTAssertEqual(refused.error, "Permission 'pageCapture' is required for pageCapture.saveAsMHTML")
        let undeclared = await route("request", ["permissions": ["debugger"]])
        XCTAssertEqual(undeclared.error, "Only permissions specified in the manifest may be requested.")

        // Declined, then allowed at the prompt.
        for allow in [false, true] {
            let request = Task { await route("request", ["permissions": ["pageCapture"]]) }
            let prompted = await pollUntil(timeout: 5) { !self.registry.pendingPermissionRequests.isEmpty }
            XCTAssertTrue(prompted, "the request prompts")
            registry.resolvePermissionRequest(id: try XCTUnwrap(registry.pendingPermissionRequests.keys.first), granted: allow)
            let answer = await request.value
            XCTAssertEqual(answer.result as? Bool, allow)
        }
        let held = await route("held", [:])
        XCTAssertEqual(held.result as? [String], ["pageCapture"])
        let granted = await capture()
        XCTAssertEqual(granted.error, "Cannot find the tab for this request.", "the grant lets the call through")
        let again = await route("request", ["permissions": ["pageCapture"]])
        XCTAssertEqual(again.result as? Bool, true, "a held permission is granted without a prompt")
        XCTAssertTrue(registry.pendingPermissionRequests.isEmpty)

        // Kept across a reload, gone with an uninstall.
        let stored = try await registry.extensionStorage.loadAccessStates()
        XCTAssertEqual(stored[id]?.gapPermissions, ["pageCapture"])
        await registry.disable(extensionId: id)
        try await registry.enable(extensionId: id)
        XCTAssertEqual(registry.heldPermissions(of: id), ["pageCapture"])
        await registry.unload(extensionId: id)
        let states = try await registry.extensionStorage.loadAccessStates()
        XCTAssertNil(states[id])
    }
}
