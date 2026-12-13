import WebKit
import XCTest
@testable import Lilo

/// chrome.tabCapture and chrome.desktopCapture through the real gap router, registry and window.
@MainActor
final class CaptureBridgeHandlerTests: XCTestCase {
    private var browserContext: TemporaryBrowserContext!
    private var window: MainWindowController!
    private var registry: ProfileExtensionRegistry!
    private var extensionDirectory: URL!

    private var context: BrowserContext { browserContext.context }
    private var router: GapBridgeRouter { context.engineFactory.gapRouter }
    private var capture: CaptureBridgeHandler { context.engineFactory.captureHandler }

    override func setUp() async throws {
        try await super.setUp()
        browserContext = try await TemporaryBrowserContext()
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
        window.setupTabShare()
    }

    override func tearDown() {
        window.window?.close()
        window = nil
        registry = nil
        if let extensionDirectory { try? FileManager.default.removeItem(at: extensionDirectory) }
        browserContext.tearDown()
        browserContext = nil
        super.tearDown()
    }

    private func loadExtension(permissions: [String]) async throws -> (id: String, context: WKWebExtensionContext) {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("capture-\(UUID().uuidString)", isDirectory: true)
        extensionDirectory = dir
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let manifest: [String: Any] = ["manifest_version": 3, "name": "Recorder", "version": "1.0", "permissions": permissions]
        try JSONSerialization.data(withJSONObject: manifest).write(to: dir.appendingPathComponent("manifest.json"))
        try await registry.load(from: dir)
        let id = try XCTUnwrap(registry.loadedExtensions.first?.id)
        return (id, try XCTUnwrap(registry.context(for: id)))
    }

    private func route(_ namespace: String, _ method: String, _ params: [String: Any], extensionId: String) async -> (result: Any?, error: String?) {
        await router.route(namespace: namespace, method: method, params: params, extensionId: extensionId, fromWorker: true, registry: registry)
    }

    func testTabCaptureNeedsItsPermission() async throws {
        let (id, _) = try await loadExtension(permissions: ["tabs"])
        let (_, error) = await route("tabCapture", "getMediaStreamId", [:], extensionId: id)
        XCTAssertEqual(error, "Permission 'tabCapture' is required for tabCapture.getMediaStreamId")
    }

    func testChooseDesktopMediaHandsOutThePickAndCancels() async throws {
        let (id, extensionContext) = try await loadExtension(permissions: ["desktopCapture"])
        let pickedTab = UUID()
        var pickerTitle: String?
        capture.picker = { title, _ in
            pickerTitle = title
            return .tab(pickedTab)
        }
        var reply = await route("desktopCapture", "chooseDesktopMedia", ["requestId": 1, "sources": ["tab", "audio"]], extensionId: id)
        let result = try XCTUnwrap(reply.result as? [String: Any])
        XCTAssertEqual(pickerTitle, "Recorder")
        XCTAssertEqual(result["canRequestAudioTrack"] as? Bool, false)
        let origin = "\(extensionContext.baseURL.scheme!)://\(extensionContext.baseURL.host!)"
        XCTAssertNil(capture.redeem(try XCTUnwrap(result["streamId"] as? String), mediaSource: "tab", origin: origin))
        XCTAssertNotNil(capture.redeem(try XCTUnwrap(result["streamId"] as? String), mediaSource: "desktop", origin: origin))

        reply = await route("desktopCapture", "chooseDesktopMedia", ["requestId": 2, "sources": ["audio"]], extensionId: id)
        XCTAssertEqual(reply.error, "At least one source type must be specified.")

        var picking = false
        capture.picker = { _, _ in
            picking = true
            try? await Task.sleep(for: .seconds(30))
            return Task.isCancelled ? nil : .tab(pickedTab)
        }
        async let pending = route("desktopCapture", "chooseDesktopMedia", ["requestId": 3, "sources": ["screen"]], extensionId: id)
        let picked = await pollUntil { picking }
        XCTAssertTrue(picked)
        _ = await route("desktopCapture", "cancelChooseDesktopMedia", ["requestId": 3], extensionId: id)
        let cancelled = await pending
        XCTAssertEqual((cancelled.result as? [String: Any])?["streamId"] as? String, "")
    }
}
