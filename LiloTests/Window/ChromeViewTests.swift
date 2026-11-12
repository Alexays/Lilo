import IOSurface
import XCTest
@testable import Lilo

/// The chrome bundle booting in its Stitch page, painting, settling, and exchanging bridge messages with the host.
@MainActor
final class ChromeViewTests: XCTestCase {
    func testWindowChromeBootsPaintsAndSettles() async throws {
        let browser = try await TemporaryBrowserContext()
        defer { browser.tearDown() }
        let context = browser.context
        let profileId = try XCTUnwrap(context.profileManager).createProfile(name: "P").id
        let space = try XCTUnwrap(context.spaceManager).createSpace(name: "S", profileId: profileId)
        let controller = MainWindowController(context: context)
        let window = try XCTUnwrap(controller.window)
        window.setContentSize(NSSize(width: 1000, height: 700))
        controller.setupBridgeEarly()
        controller.loadChromeUI()
        controller.setupViews()
        context.windows.add(controller)
        controller.switchToSpace(space.id)
        let chrome = controller.chromeView

        let ready = await pollUntil { controller.didReceiveChromeReady }
        XCTAssertTrue(ready, "the bootstrap never posted ready")
        controller.sendInitialState()
        window.orderFrontRegardless()
        let revealed = await pollUntil { controller.didChromeVisualReady }
        XCTAssertTrue(revealed, "the chrome never revealed itself")
        XCTAssertFalse(chrome.failed)

        let surface = try XCTUnwrap(chrome.layer?.contents as? IOSurface, "a shown chrome presents its frames")
        XCTAssertEqual(surface.width, Int(chrome.bounds.width * window.backingScaleFactor))
        surface.lock(options: .readOnly, seed: nil)
        let bytes = unsafe UnsafeRawBufferPointer(start: surface.baseAddress, count: surface.allocationSize)
        let painted = unsafe bytes.contains { $0 != 0 }
        surface.unlock(options: .readOnly, seed: nil)
        XCTAssertTrue(painted, "the revealed chrome's frame is blank")

        // Once settled nothing animates: no display link.
        let settled = await pollUntil { chrome.link == nil }
        XCTAssertTrue(settled, "the display link outlives the boot")

        window.orderOut(nil)
        let hidden = await pollUntil { !chrome.isShown }
        XCTAssertTrue(hidden)
        XCTAssertNil(chrome.link)
        XCTAssertTrue(chrome.surfaces.isEmpty, "a hidden chrome keeps no surfaces")
    }

    /// Events cross intact and in order through `__liloHost`, one by one or batched.
    func testRouterEventsReachTheBridgeIntactInOrder() async throws {
        let chrome = ChromeView(frame: NSRect(x: 0, y: 0, width: 800, height: 500), zoneStore: ChromeInteractiveZoneStore())
        defer { chrome.close() }
        var actions: [(action: String, payload: [String: Any])] = []
        chrome.onMessage = { json in
            guard let message = try? JSONSerialization.jsonObject(with: json) as? [String: Any], let action = message["action"] as? String else { return }
            actions.append((action, message["payload"] as? [String: Any] ?? [:]))
        }
        let router = BridgeRouter()
        router.chrome = chrome
        // Mirrors what the bundle's bridge receives back to the host, wrapping its own handlers.
        let echo = """
            (() => {
              let bridge;
              const post = (message) => webkit.messageHandlers.lilo.postMessage({ action: "echo", payload: message });
              Object.defineProperty(window, "__lilo", {
                configurable: true,
                get: () => bridge,
                set(value) {
                  bridge = {
                    receive(message) { post(message); value.receive(message); },
                    receiveBatch(messages) { messages.forEach(post); value.receiveBatch(messages); },
                  };
                },
              });
            })();
            """
        try chrome.load(bootstrap: MainWindowController.buildBootstrapScript(sidebarWidth: 260, windowBackgroundColor: "", tabLayout: .default) + echo)
        let mounted = await pollUntil { actions.contains { $0.action == "startupMark" && $0.payload["event"] as? String == "chromeMounted" } }
        XCTAssertTrue(mounted, "the bundle never mounted: \(actions.map(\.action))")

        let title = "Caf\u{E9} \u{65E5}\u{672C} \"quoted\" \\ </script>"
        router.send(event: "first", data: ["title": title, "rows": [["n": 1, "on": true]]])
        router.send(event: "second", data: ["none": NSNull()])
        let arrived = await pollUntil { actions.filter { $0.action == "echo" }.count >= 2 }
        XCTAssertTrue(arrived)
        let echoed = actions.filter { $0.action == "echo" }.map(\.payload)
        XCTAssertEqual(echoed.map { $0["event"] as? String }, ["first", "second"])
        let first = try XCTUnwrap(echoed.first)
        XCTAssertEqual(first["title"] as? String, title)
        XCTAssertEqual((first["rows"] as? [[String: Any]])?.first?["n"] as? Int, 1)
        XCTAssertEqual((first["rows"] as? [[String: Any]])?.first?["on"] as? Bool, true)
        XCTAssertTrue(echoed.last?["none"] is NSNull)
    }
}
