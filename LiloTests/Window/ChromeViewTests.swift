import IOSurface
import Stitch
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
        // The reveal message can arrive before the frame that shows it is drawn, on the next tick.
        let painted = await pollUntil {
            guard let surface = chrome.layer?.contents as? IOSurface else { return false }
            surface.lock(options: .readOnly, seed: nil)
            defer { surface.unlock(options: .readOnly, seed: nil) }
            return unsafe UnsafeRawBufferPointer(start: surface.baseAddress, count: surface.allocationSize).contains { $0 != 0 }
        }
        XCTAssertTrue(painted, "the revealed chrome's frame is blank")

        // Once settled nothing animates: the display link is paused.
        let settled = await pollUntil { !chrome.isLinkRunning }
        XCTAssertTrue(settled, "the display link outlives the boot")

        let shownSurface = try XCTUnwrap(chrome.layer?.contents as? IOSurface)
        window.orderOut(nil)
        let hidden = await pollUntil { !chrome.isShown }
        XCTAssertTrue(hidden)
        XCTAssertFalse(chrome.isLinkRunning)
        XCTAssertTrue(chrome.layer?.contents as? IOSurface === shownSurface, "a hidden chrome keeps showing its last frame")
        XCTAssertEqual(chrome.surfaces.count, 1, "a hidden chrome keeps only the presented surface")

        // A change while hidden draws nothing; the reveal draws it.
        let framesWhileHidden = chrome.frames
        window.appearance = NSAppearance(named: .darkAqua)
        try await Task.sleep(for: .milliseconds(300))
        XCTAssertEqual(chrome.frames, framesWhileHidden, "a hidden chrome drew a frame")
        XCTAssertFalse(chrome.isLinkRunning)
        window.orderFrontRegardless()
        let redrawn = await pollUntil { chrome.frames > framesWhileHidden }
        XCTAssertTrue(redrawn, "the reveal drew no frame")
        XCTAssertEqual(chrome.surfaces.count, 3)
    }

    /// A launch shows the window before the chrome is ready: its first visible frame already has the Space's color and
    /// the saved width, never the default state the restored one then replaces.
    func testFirstVisibleFrameHoldsTheRestoredSidebar() async throws {
        let browser = try await TemporaryBrowserContext()
        defer { browser.tearDown() }
        let context = browser.context
        let profileId = try XCTUnwrap(context.profileManager).createProfile(name: "P").id
        let space = try XCTUnwrap(context.spaceManager).createSpace(name: "S", color: "#e05a9c", profileId: profileId)
        let controller = MainWindowController(context: context)
        controller.sidebarExpandedWidth = MainWindowController.defaultSidebarWidth - 50
        let window = try XCTUnwrap(controller.window)
        window.setContentSize(NSSize(width: 1000, height: 700))
        controller.setupBridgeEarly()
        controller.loadChromeUI()
        controller.setupViews()
        context.windows.add(controller)
        controller.switchToSpace(space.id)
        // Above other apps' windows and overlays: covered, the window would draw no frame until the end of the fade.
        window.level = .statusBar
        window.orderFrontRegardless()
        defer { window.orderOut(nil) }
        let chrome = controller.chromeView

        // Each presented frame's sidebar color and the last point of its row that has it, in points.
        var samples: [(color: [UInt8], edge: Int)] = []
        var sampled = 0
        func sample() {
            guard chrome.frames != sampled, let surface = chrome.layer?.contents as? IOSurface else { return }
            sampled = chrome.frames
            let scale = Int(window.backingScaleFactor), row = Int(chrome.bounds.height) / 2 * scale
            surface.lock(options: .readOnly, seed: nil)
            defer { surface.unlock(options: .readOnly, seed: nil) }
            let pixels = unsafe surface.baseAddress.assumingMemoryBound(to: UInt8.self)
            func pixel(_ x: Int) -> [UInt8] { (0..<4).map { unsafe pixels[row * surface.bytesPerRow + x * scale * 4 + $0] } }
            let color = pixel(3)
            guard color[3] > 0 else { return }
            let edge = (3..<Int(chrome.bounds.width)).last { x in zip(pixel(x), color).allSatisfy { abs(Int($0) - Int($1)) <= 2 } } ?? 0
            samples.append((color, edge))
        }
        let ready = await pollUntil { sample(); return controller.didReceiveChromeReady }
        XCTAssertTrue(ready)
        controller.sendInitialState()
        var still = 0
        for _ in 0..<15_000 where still < 1000 {
            let before = chrome.frames
            sample()
            try await Task.sleep(for: .milliseconds(1))
            still = chrome.frames == before && controller.didChromeVisualReady ? still + 1 : 0
        }
        // The sidebar fades in: each frame's premultiplied color is the settled one at that frame's alpha.
        let settled = try XCTUnwrap(samples.last, "no visible frame")
        for (index, frame) in samples.enumerated() {
            let expected = settled.color.prefix(3).map { Int($0) * Int(frame.color[3]) / 255 }
            XCTAssertTrue(zip(frame.color.prefix(3), expected).allSatisfy { abs(Int($0) - $1) <= 3 },
                          "visible frame \(index)'s sidebar \(frame.color) is not the Space's \(settled.color)")
            XCTAssertEqual(frame.edge, settled.edge, accuracy: 2, "visible frame \(index)'s sidebar is not the saved width")
        }
        XCTAssertEqual(settled.edge, Int(controller.sidebarExpandedWidth), accuracy: 12)
    }

    /// Events cross intact and in order through `__liloHost`.
    func testRouterEventsReachTheBridgeIntactInOrder() async throws {
        let (window, chrome) = try shownChrome()
        defer { chrome.close(); window.orderOut(nil) }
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

    /// The bundle boots under its own policy: every script and stylesheet it links loads, nothing fails, and the policy
    /// holds (code from strings is refused).
    func testInterfaceBootsUnderItsOwnPolicy() async throws {
        let (window, chrome) = try shownChrome()
        defer { chrome.close(); window.orderOut(nil) }
        var mounted = false
        var report: [String: Any]?
        chrome.onMessage = { json in
            guard let message = try? JSONSerialization.jsonObject(with: json) as? [String: Any] else { return }
            if message["action"] as? String == "probePolicy" { report = message["payload"] as? [String: Any] }
            if (message["payload"] as? [String: Any])?["event"] as? String == "chromeMounted" { mounted = true }
        }
        let probe = """
            (() => {
              const failures = [];
              addEventListener("error", (event) => failures.push(event.message || event.target?.outerHTML || "error"), true);
              addEventListener("unhandledrejection", (event) => failures.push(String(event.reason)), true);
              const host = window.__liloHost, receive = host.receive;
              host.receive = (message) => {
                if (message?.event !== "probePolicy") return receive(message);
                let evalRefused = false;
                try { Function("return 1")(); } catch { evalRefused = true; }
                const links = document.querySelectorAll("link[rel=stylesheet]").length;
                const sheets = [...document.styleSheets].filter((sheet) => sheet.ownerNode?.localName === "link" && sheet.cssRules.length > 0).length;
                webkit.messageHandlers.lilo.postMessage({ action: "probePolicy", payload: {
                  failures, evalRefused, links, sheets, policy: document.querySelector("meta[http-equiv=Content-Security-Policy]") !== null,
                  rootMounted: (document.getElementById("app")?.childElementCount ?? 0) > 0,
                } });
              };
            })();
            """
        try chrome.load(bootstrap: MainWindowController.buildBootstrapScript(sidebarWidth: 260, windowBackgroundColor: "", tabLayout: .default) + probe)
        let booted = await pollUntil { mounted }
        // A policy refusing the bundle's own script reports nothing: a stale embed (`make ui-build`) shows only as this.
        XCTAssertTrue(booted, "the bundle never mounted under its policy: its entry script or stylesheet was refused or failed")
        chrome.deliver(Data(#"{"event":"probePolicy"}"#.utf8))
        let answered = await pollUntil { report != nil }
        XCTAssertTrue(answered)
        XCTAssertEqual(report?["policy"] as? Bool, true, "the bundle carries no policy")
        XCTAssertEqual(report?["evalRefused"] as? Bool, true, "the policy is not enforced")
        XCTAssertEqual(report?["failures"] as? [String], [], "the boot failed to load or run something")
        XCTAssertEqual(report?["rootMounted"] as? Bool, true, "the bundle's root is empty")
        XCTAssertGreaterThan(report?["links"] as? Int ?? 0, 0)
        XCTAssertEqual(report?["sheets"] as? Int, report?["links"] as? Int, "a stylesheet did not load")
    }

    /// A page not yet shown lays out at its view's size, so what its script measures before the first frame holds.
    func testHiddenPageLaysOutAtTheViewSize() async throws {
        let chrome = ChromeView(frame: .zero)
        defer { chrome.close() }
        var mounted = false
        var size: String?
        chrome.onMessage = { json in
            guard let message = try? JSONSerialization.jsonObject(with: json) as? [String: Any] else { return }
            if message["action"] as? String == "probeSize" { size = (message["payload"] as? [String: Any])?["size"] as? String }
            if (message["payload"] as? [String: Any])?["event"] as? String == "chromeMounted" { mounted = true }
        }
        // A hidden page runs no host call: its own timer measures.
        let probe = """
            (() => {
              setInterval(() => webkit.messageHandlers.lilo.postMessage({ action: "probeSize",
                payload: { size: document.body ? document.body.clientWidth + "x" + innerHeight : "" } }), 20);
            })();
            """
        try chrome.load(bootstrap: MainWindowController.buildBootstrapScript(sidebarWidth: 260, windowBackgroundColor: "", tabLayout: .default) + probe)
        let booted = await pollUntil { mounted }
        XCTAssertTrue(booted, "the bundle never mounted")
        chrome.setFrameSize(NSSize(width: 800, height: 500))
        let measured = await pollUntil { size == "800x500" }
        XCTAssertTrue(measured, "the page measured \(size ?? "nothing")")
        XCTAssertFalse(chrome.isShown)
    }

    /// A shown view without a size draws nothing, then draws as soon as it gets one.
    func testShownViewWithoutASizeDrawsOnceSized() async throws {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 800, height: 500), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let chrome = ChromeView(frame: .zero)
        defer { chrome.close(); window.orderOut(nil) }
        try XCTUnwrap(window.contentView).addSubview(chrome)
        var mounted = false
        chrome.onMessage = { json in
            let message = try? JSONSerialization.jsonObject(with: json) as? [String: Any]
            if (message?["payload"] as? [String: Any])?["event"] as? String == "chromeMounted" { mounted = true }
        }
        try chrome.load(bootstrap: MainWindowController.buildBootstrapScript(sidebarWidth: 260, windowBackgroundColor: "", tabLayout: .default))
        window.orderFrontRegardless()
        let booted = await pollUntil { mounted && chrome.isShown }
        XCTAssertTrue(booted, "the bundle never mounted in a shown view")
        XCTAssertEqual(chrome.frames, 0)

        chrome.setFrameSize(NSSize(width: 800, height: 500))
        let drawn = await pollUntil { chrome.frames > 0 }
        XCTAssertTrue(drawn, "a view given a size drew no frame")
    }

    /// Calls that land between a page's timer and its deadline leave it to fire.
    func testCallsLeaveThePagesTimerToFire() async throws {
        let (window, chrome) = try shownChrome()
        defer { chrome.close(); window.orderOut(nil) }
        var mounted = false
        var fired = false
        chrome.onMessage = { json in
            guard let message = try? JSONSerialization.jsonObject(with: json) as? [String: Any] else { return }
            if message["action"] as? String == "probeFired" { fired = true }
            if (message["payload"] as? [String: Any])?["event"] as? String == "chromeMounted" { mounted = true }
        }
        let probe = """
            (() => {
              const host = window.__liloHost, receive = host.receive;
              host.receive = (message) => {
                if (message?.event === "probeNoop") return;
                if (message?.event !== "probeTimer") return receive(message);
                setTimeout(() => webkit.messageHandlers.lilo.postMessage({ action: "probeFired" }), 300);
              };
            })();
            """
        try chrome.load(bootstrap: MainWindowController.buildBootstrapScript(sidebarWidth: 260, windowBackgroundColor: "", tabLayout: .default) + probe)
        let booted = await pollUntil { mounted }
        XCTAssertTrue(booted, "the bundle never mounted")
        chrome.deliver(Data(#"{"event":"probeTimer"}"#.utf8))
        for _ in 0..<20 { chrome.deliver(Data(#"{"event":"probeNoop"}"#.utf8)) }
        let ran = await pollUntil(timeout: 5) { fired }
        XCTAssertTrue(ran, "the page's timer never ran its task")
    }

    /// A click on a tab row, typing in the command bar and a scroll of the tab list, sent through the window as AppKit
    /// sends them, reach the chrome and come back as the bridge calls and frames they cause.
    func testClickTypeAndScrollThroughTheWindow() async throws {
        let browser = try await TemporaryBrowserContext()
        defer { browser.tearDown() }
        let context = browser.context
        let profileId = try XCTUnwrap(context.profileManager).createProfile(name: "P").id
        let space = try XCTUnwrap(context.spaceManager).createSpace(name: "S", profileId: profileId)
        let controller = MainWindowController(context: context)
        let window = try XCTUnwrap(controller.window)
        // At the screen's origin window and screen points agree, as a wheel event made from a CGEvent has no window.
        window.setFrame(NSRect(x: 0, y: 0, width: 1000, height: 700), display: false)
        controller.setupBridgeEarly()
        controller.setupBridgeLate()
        let chrome = controller.chromeView
        var actions: [(action: String, payload: [String: Any])] = []
        // Both channels: the sidebar's and the history's messages go on lilo-core's.
        let (route, routeCore) = (chrome.onMessage, chrome.onCoreMessage)
        let record = { (json: Data) in
            if let message = try? JSONSerialization.jsonObject(with: json) as? [String: Any], let action = message["action"] as? String {
                actions.append((action, message["payload"] as? [String: Any] ?? [:]))
            }
        }
        chrome.onMessage = { record($0); route?($0) }
        chrome.onCoreMessage = { record($0); routeCore?($0) }
        // Answers the host with an element's rect, the focused element and the keys the page saw: the host has no other
        // way into the page's DOM.
        let probe = """
            (() => {
              const host = window.__liloHost, receive = host.receive;
              let keys = 0, lastHistoryQuery = "";
              addEventListener("keydown", () => keys++, true);
              host.receive = (message) => {
                if (message?.event === "historyResults") lastHistoryQuery = message.query ?? "";
                if (message?.event !== "probeRect") return receive(message);
                const rect = document.querySelector(message.selector)?.getBoundingClientRect();
                const payload = rect ? { x: rect.x, y: rect.y, width: rect.width, height: rect.height } : {};
                webkit.messageHandlers.lilo.postMessage({ action: "probeRect", payload: { ...payload, keys, lastHistoryQuery, focus: document.activeElement?.tagName ?? "", value: document.activeElement?.value ?? "" } });
              };
            })();
            """
        try chrome.load(bootstrap: MainWindowController.buildBootstrapScript(
            sidebarWidth: controller.sidebarExpandedWidth, windowBackgroundColor: "", tabLayout: controller.shownTabLayout
        ) + probe)
        controller.setupViews()
        context.windows.add(controller)
        controller.switchToSpace(space.id)
        let first = try XCTUnwrap(controller.createTabStateFirst(url: URL(string: "about:blank"))?.id)
        var background: [UUID] = []
        for _ in 0..<40 { background += [try XCTUnwrap(controller.createTabStateFirst(url: URL(string: "about:blank"), activate: false)?.id)] }
        // Below the default browser drawer, which covers the first rows of the list in a test host.
        let second = background[8]
        let ready = await pollUntil { controller.didReceiveChromeReady }
        XCTAssertTrue(ready, "the bootstrap never posted ready")
        controller.sendInitialState()
        window.orderFrontRegardless()
        let revealed = await pollUntil { controller.didChromeVisualReady }
        XCTAssertTrue(revealed, "the chrome never revealed itself")
        _ = await pollUntil { !chrome.isLinkRunning }

        func inspect(_ selector: String) async throws -> [String: Any] {
            actions.removeAll { $0.action == "probeRect" }
            let json = try JSONSerialization.data(withJSONObject: ["event": "probeRect", "selector": selector])
            chrome.deliver(json)
            _ = await pollUntil { actions.contains { $0.action == "probeRect" } }
            return try XCTUnwrap(actions.last { $0.action == "probeRect" }?.payload)
        }
        func rect(_ selector: String) async throws -> NSRect {
            let payload = try await inspect(selector)
            let value = { (key: String) in CGFloat((payload[key] as? NSNumber)?.doubleValue ?? 0) }
            return NSRect(x: value("x"), y: value("y"), width: value("width"), height: value("height"))
        }
        func windowPoint(_ rect: NSRect) -> NSPoint { chrome.convert(NSPoint(x: rect.midX, y: rect.midY), to: nil) }
        func mouse(_ type: NSEvent.EventType, at point: NSPoint) throws {
            window.sendEvent(try XCTUnwrap(NSEvent.mouseEvent(
                with: type, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: type == .leftMouseUp ? 0 : 1
            )))
        }
        func key(_ characters: String, _ keyCode: UInt16) throws {
            for type in [NSEvent.EventType.keyDown, .keyUp] {
                window.sendEvent(try XCTUnwrap(NSEvent.keyEvent(
                    with: type, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                    windowNumber: window.windowNumber, context: nil, characters: characters, charactersIgnoringModifiers: characters,
                    isARepeat: false, keyCode: keyCode
                )))
            }
        }
        // A frame follows its change on the next tick, not at once.
        func painted() async -> Bool {
            await pollUntil {
                guard let surface = chrome.layer?.contents as? IOSurface else { return false }
                surface.lock(options: .readOnly, seed: nil)
                defer { surface.unlock(options: .readOnly, seed: nil) }
                return unsafe UnsafeRawBufferPointer(start: surface.baseAddress, count: surface.allocationSize).contains { $0 != 0 }
            }
        }
        var shown = false

        // A click on the second tab's row switches to it.
        let row = try await rect("[data-tab-id=\"\(second.uuidString)\"]")
        XCTAssertFalse(row.isEmpty, "the second tab has no row")
        let point = windowPoint(row)
        try mouse(.mouseMoved, at: point)
        try mouse(.leftMouseDown, at: point)
        try mouse(.leftMouseUp, at: point)
        let switched = await pollUntil { controller.tabManager.activeOpenTabId == second }
        XCTAssertTrue(switched, "actions: \(actions.map(\.action).suffix(12))")
        XCTAssertTrue(actions.contains { $0.action == "switchTab" && $0.payload["id"] as? String == second.uuidString }, "no switchTab for the clicked tab")
        shown = await painted()
        XCTAssertTrue(shown, "blank frame")
        XCTAssertNotEqual(first, second)

        // Typing in the command bar: its input takes focus, the page sees every key, the text lands in the input and the
        // chrome searches for it.
        controller.openLocation(nil)
        XCTAssertTrue(window.firstResponder === chrome, "the chrome is not first responder")
        let focused = await pollUntil { (try? await inspect("body"))?["focus"] as? String == "INPUT" }
        XCTAssertTrue(focused, "the command bar input has no focus")
        let keysBefore = try await inspect("body")["keys"] as? Int ?? 0
        for (character, code) in [("e", 14), ("x", 7), ("a", 0), ("m", 46), ("p", 35), ("l", 37), ("e", 14)] as [(String, UInt16)] {
            try key(character, code)
        }
        let delivered = await pollUntil { ((try? await inspect("body"))?["keys"] as? Int ?? 0) - keysBefore == 7 }
        XCTAssertTrue(delivered, "the page did not see the 7 keys")
        let typed = await pollUntil { (try? await inspect("body"))?["value"] as? String == "example" }
        XCTAssertTrue(typed, "the command bar's input does not hold the typed text")
        let searched = await pollUntil { (try? await inspect("body"))?["lastHistoryQuery"] as? String == "example" }
        XCTAssertTrue(searched, "no direct historyResults reply for the typed text")
        shown = await painted()
        XCTAssertTrue(shown, "blank frame")
        try key("\u{1B}", 53)
        _ = await pollUntil { !chrome.isLinkRunning }

        // A wheel over the tab list scrolls it.
        let rowBefore = try await rect("[data-tab-id=\"\(second.uuidString)\"]")
        let wheel = try XCTUnwrap(CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: -300, wheel2: 0, wheel3: 0))
        let screenHeight = try XCTUnwrap(NSScreen.screens.first).frame.height
        let location = windowPoint(rowBefore)
        wheel.location = CGPoint(x: location.x, y: screenHeight - location.y)
        window.sendEvent(try XCTUnwrap(NSEvent(cgEvent: wheel)))
        let moved = await pollUntil { (try? await rect("[data-tab-id=\"\(second.uuidString)\"]"))?.minY ?? rowBefore.minY < rowBefore.minY }
        XCTAssertTrue(moved, "the tab list did not scroll")
        shown = await painted()
        XCTAssertTrue(shown, "blank frame")
        window.orderOut(nil)
    }

    /// A trackpad gesture's wheels carry their phase: the scroll lasts while the fingers move and ends once they lift,
    /// where a wheel without phases would end it at once.
    func testTrackpadScrollEndsWhenTheFingersLift() async throws {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 600, height: 400), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let chrome = ChromeView(frame: NSRect(x: 0, y: 0, width: 600, height: 400))
        defer { chrome.close() }
        try XCTUnwrap(window.contentView).addSubview(chrome)
        var mounted = false
        var state: [String: Any]?
        chrome.onMessage = { json in
            guard let message = try? JSONSerialization.jsonObject(with: json) as? [String: Any] else { return }
            if message["action"] as? String == "probeScroll" { state = message["payload"] as? [String: Any] }
            if (message["payload"] as? [String: Any])?["event"] as? String == "chromeMounted" { mounted = true }
        }
        let probe = """
            (() => {
              const host = window.__liloHost, receive = host.receive;
              let scroller, ends = 0;
              host.receive = (message) => {
                if (message?.event === "probeScroller") {
                  scroller = document.createElement("div");
                  scroller.style.cssText = "position: fixed; inset: 0; overflow: auto; z-index: 2147483647; background: white";
                  scroller.innerHTML = "<div style='height: 5000px'></div>";
                  scroller.addEventListener("scrollend", () => ends++);
                  document.body.append(scroller);
                } else if (message?.event !== "probeScroll") return receive(message);
                webkit.messageHandlers.lilo.postMessage({ action: "probeScroll", payload: { top: scroller?.scrollTop ?? -1, ends } });
              };
            })();
            """
        try chrome.load(bootstrap: MainWindowController.buildBootstrapScript(sidebarWidth: 260, windowBackgroundColor: "", tabLayout: .default) + probe)
        window.orderFrontRegardless()
        defer { window.orderOut(nil) }
        let booted = await pollUntil { mounted && chrome.isShown }
        XCTAssertTrue(booted, "the bundle never mounted")
        func ask(_ event: String) async -> [String: Any]? {
            state = nil
            chrome.deliver(Data(#"{"event":"\#(event)"}"#.utf8))
            _ = await pollUntil { state != nil }
            return state
        }
        _ = await ask("probeScroller")
        let screenHeight = try XCTUnwrap(NSScreen.screens.first).frame.height
        func wheel(_ phase: CGScrollPhase, dy: Int32) throws {
            let event = try XCTUnwrap(CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: dy, wheel2: 0, wheel3: 0))
            event.location = CGPoint(x: 300, y: screenHeight - 200)
            event.setIntegerValueField(.scrollWheelEventIsContinuous, value: 1)
            event.setIntegerValueField(.scrollWheelEventScrollPhase, value: Int64(phase.rawValue))
            chrome.scrollWheel(with: try XCTUnwrap(NSEvent(cgEvent: event)))
        }
        try wheel(.began, dy: 0)
        for _ in 0..<4 { try wheel(.changed, dy: -40) }
        let moved = await pollUntil { (await ask("probeScroll")?["top"] as? Double ?? 0) > 0 }
        XCTAssertTrue(moved, "the gesture did not scroll")
        try await Task.sleep(for: .milliseconds(300))
        let endsWhileTouching = await ask("probeScroll")?["ends"] as? Int
        XCTAssertEqual(endsWhileTouching, 0, "the scroll ended while the fingers still touched")
        try wheel(.ended, dy: 0)
        let ended = await pollUntil { await ask("probeScroll")?["ends"] as? Int == 1 }
        XCTAssertTrue(ended, "the scroll did not end once the fingers lifted")
    }

    /// The interface takes the platform's scroll physics: a pager snaps as the fingers lift without momentum, moving by
    /// the next frame, where Chrome's physics would hold it still for 100 ms first.
    func testPagerSnapsAsTheFingersLift() async throws {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 600, height: 400), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let chrome = ChromeView(frame: NSRect(x: 0, y: 0, width: 600, height: 400))
        defer { chrome.close() }
        try XCTUnwrap(window.contentView).addSubview(chrome)
        var mounted = false
        var state: [String: Any]?
        chrome.onMessage = { json in
            guard let message = try? JSONSerialization.jsonObject(with: json) as? [String: Any] else { return }
            if message["action"] as? String == "probePager" { state = message["payload"] as? [String: Any] }
            if (message["payload"] as? [String: Any])?["event"] as? String == "chromeMounted" { mounted = true }
        }
        let probe = """
            (() => {
              const host = window.__liloHost, receive = host.receive;
              let pager;
              host.receive = (message) => {
                if (message?.event === "probePagerMake") {
                  pager = document.createElement("div");
                  pager.style.cssText = "position: fixed; left: 0; top: 0; width: 268px; height: 400px; display: flex; overflow-x: auto; scroll-snap-type: x mandatory; overscroll-behavior-x: contain; z-index: 2147483647; background: white";
                  pager.innerHTML = "<div></div><div></div><div></div>".replaceAll("<div>", "<div style='flex: 0 0 268px; scroll-snap-align: start; scroll-snap-stop: always'>");
                  document.body.append(pager);
                } else if (message?.event === "probePagerLift") {
                  // A frame timed less than a millisecond after the lift shows no motion yet: the one after it is judged.
                  const lifted = pager.scrollLeft, at = performance.now();
                  requestAnimationFrame(function next(time) {
                    if (time - at < 1) return requestAnimationFrame(next);
                    webkit.messageHandlers.lilo.postMessage({ action: "probePager", payload: { lifted, next: pager.scrollLeft } });
                  });
                  return;
                } else if (message?.event !== "probePager") return receive(message);
                webkit.messageHandlers.lilo.postMessage({ action: "probePager", payload: { left: pager?.scrollLeft ?? -1 } });
              };
            })();
            """
        try chrome.load(bootstrap: MainWindowController.buildBootstrapScript(sidebarWidth: 260, windowBackgroundColor: "", tabLayout: .default) + probe)
        window.orderFrontRegardless()
        defer { window.orderOut(nil) }
        let booted = await pollUntil { mounted && chrome.isShown }
        XCTAssertTrue(booted, "the bundle never mounted")
        func ask(_ event: String) async -> [String: Any]? {
            state = nil
            chrome.deliver(Data(#"{"event":"\#(event)"}"#.utf8))
            _ = await pollUntil { state != nil }
            return state
        }
        _ = await ask("probePagerMake")
        let screenHeight = try XCTUnwrap(NSScreen.screens.first).frame.height
        func wheel(_ phase: CGScrollPhase, dx: Int32) throws {
            let event = try XCTUnwrap(CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 2, wheel1: 0, wheel2: dx, wheel3: 0))
            event.location = CGPoint(x: 100, y: screenHeight - 200)
            event.setIntegerValueField(.scrollWheelEventIsContinuous, value: 1)
            event.setIntegerValueField(.scrollWheelEventScrollPhase, value: Int64(phase.rawValue))
            chrome.scrollWheel(with: try XCTUnwrap(NSEvent(cgEvent: event)))
        }
        try wheel(.began, dx: 0)
        for _ in 0..<4 { try wheel(.changed, dx: -25) }
        let moved = await pollUntil { (await ask("probePager")?["left"] as? Double ?? 0) > 0 }
        XCTAssertTrue(moved, "the gesture did not scroll the pager")
        try wheel(.ended, dx: 0)
        let lift = await ask("probePagerLift")
        let lifted = try XCTUnwrap(lift?["lifted"] as? Double), next = try XCTUnwrap(lift?["next"] as? Double)
        XCTAssertGreaterThan(lifted, 0)
        XCTAssertLessThan(next, lifted, "the pager held still for a frame after the fingers lifted")
        let settled = await pollUntil { await ask("probePager")?["left"] as? Double == 0 }
        XCTAssertTrue(settled, "the pager did not snap back")
    }

    /// Tab past the page's last element moves the keyboard focus to the content beside it, Tab from the content brings it
    /// back to the page's first element, and Shift+Tab from there leaves again. The window reports itself key, as a test
    /// host is not the active app.
    func testTabHandsTheFocusBetweenThePageAndTheContent() async throws {
        final class KeyWindow: NSWindow { override var isKeyWindow: Bool { true } }
        final class Content: NSView { override var acceptsFirstResponder: Bool { true } }
        let window = KeyWindow(contentRect: NSRect(x: 0, y: 0, width: 800, height: 500), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let content = Content(frame: NSRect(x: 0, y: 0, width: 800, height: 500))
        let chrome = ChromeView(frame: content.frame)
        defer { chrome.close() }
        try XCTUnwrap(window.contentView).addSubview(content)
        try XCTUnwrap(window.contentView).addSubview(chrome)
        unsafe content.nextKeyView = chrome
        unsafe chrome.nextKeyView = content
        var focused: String?
        var mounted = false
        chrome.onMessage = { json in
            guard let message = try? JSONSerialization.jsonObject(with: json) as? [String: Any] else { return }
            if message["action"] as? String == "probeFocus" { focused = (message["payload"] as? [String: Any])?["tag"] as? String }
            if (message["payload"] as? [String: Any])?["event"] as? String == "chromeMounted" { mounted = true }
        }
        let probe = """
            (() => {
              const host = window.__liloHost, receive = host.receive;
              host.receive = (message) => {
                if (message?.event !== "probeFocus") return receive(message);
                webkit.messageHandlers.lilo.postMessage({ action: "probeFocus", payload: { tag: document.activeElement?.tagName ?? "" } });
              };
            })();
            """
        try chrome.load(bootstrap: MainWindowController.buildBootstrapScript(sidebarWidth: 260, windowBackgroundColor: "", tabLayout: .default) + probe)
        window.orderFrontRegardless()
        defer { window.orderOut(nil) }
        // The page holds the keyboard focus, and so can give it up to Tab, only once the window server reports it visible.
        let booted = await pollUntil { mounted && chrome.isShown }
        XCTAssertTrue(booted, "the bundle never mounted on screen")
        func tab(shift: Bool = false) throws {
            for type in [NSEvent.EventType.keyDown, .keyUp] {
                window.sendEvent(try XCTUnwrap(NSEvent.keyEvent(
                    with: type, location: .zero, modifierFlags: shift ? [.shift] : [], timestamp: ProcessInfo.processInfo.systemUptime,
                    windowNumber: window.windowNumber, context: nil, characters: "\t", charactersIgnoringModifiers: "\t",
                    isARepeat: false, keyCode: 48
                )))
            }
        }

        window.makeFirstResponder(chrome)
        var presses = 0
        while window.firstResponder !== content, presses < 500 {
            try tab()
            presses += 1
        }
        XCTAssertTrue(window.firstResponder === content, "Tab never left the page, after \(presses) presses")
        XCTAssertGreaterThan(presses, 1, "the focus left before visiting the page's elements")

        window.selectKeyView(following: content)
        XCTAssertTrue(window.firstResponder === chrome, "Tab from the content does not reach the page")
        chrome.deliver(Data(#"{"event":"probeFocus"}"#.utf8))
        let first = await pollUntil { focused != nil }
        XCTAssertTrue(first)
        XCTAssertNotEqual(focused, "BODY", "the page focuses no element when the focus comes back")

        try tab(shift: true)
        XCTAssertTrue(window.firstResponder === content, "Shift+Tab from the page's first element does not leave it")
    }
    /// The address shows "Copied" once the host reports the page URL copied, as Edit > Copy Page URL does.
    func testCopiedPageURLShowsItsFeedback() async throws {
        let (window, chrome) = try shownChrome()
        defer { chrome.close(); window.orderOut(nil) }
        var feedback: [String: Any]?
        var mounted = false
        chrome.onMessage = { json in
            guard let message = try? JSONSerialization.jsonObject(with: json) as? [String: Any] else { return }
            if message["action"] as? String == "probeFeedback" { feedback = message["payload"] as? [String: Any] }
            if (message["payload"] as? [String: Any])?["event"] as? String == "chromeMounted" { mounted = true }
        }
        let probe = """
            (() => {
              const host = window.__liloHost, receive = host.receive;
              host.receive = (message) => {
                if (message?.event !== "probeFeedback") return receive(message);
                const element = document.querySelector(".url-host.feedback"), rect = element?.getBoundingClientRect();
                webkit.messageHandlers.lilo.postMessage({ action: "probeFeedback", payload: {
                  text: element?.textContent?.trim() ?? "", width: rect?.width ?? 0, height: rect?.height ?? 0,
                  opacity: element ? Number(getComputedStyle(element).opacity) : 0 } });
              };
            })();
            """
        try chrome.load(bootstrap: MainWindowController.buildBootstrapScript(sidebarWidth: 260, windowBackgroundColor: "", tabLayout: .default) + probe)
        let booted = await pollUntil { mounted }
        XCTAssertTrue(booted, "the bundle never mounted")

        chrome.deliver(Data(#"{"event":"urlCopied"}"#.utf8))
        var shown = false
        for _ in 0..<20 where !shown {
            feedback = nil
            chrome.deliver(Data(#"{"event":"probeFeedback"}"#.utf8))
            _ = await pollUntil { feedback != nil }
            shown = (feedback?["width"] as? Double ?? 0) > 0 && (feedback?["opacity"] as? Double ?? 0) > 0.5
            if !shown { try await Task.sleep(nanoseconds: 50_000_000) }
        }
        XCTAssertTrue(shown, "no visible feedback: \(feedback ?? [:])")
        XCTAssertEqual(feedback?["text"] as? String, "Copied")
    }

    /// Moves sent to a key window, routed by AppKit to the view's tracking area: each element's cursor, a move between
    /// two elements that changes no pixel included, the content's own cursor where the page lets the pointer through,
    /// and the page's cursor again after something else set another.
    func testCursorFollowsThePointerThroughTheWindow() async throws {
        final class KeyWindow: NSWindow { override var isKeyWindow: Bool { true } }
        final class Content: NSView {
            override func updateTrackingAreas() {
                super.updateTrackingAreas()
                trackingAreas.forEach(removeTrackingArea)
                addTrackingArea(NSTrackingArea(rect: .zero, options: [.cursorUpdate, .activeInKeyWindow, .inVisibleRect], owner: self))
            }
            override func cursorUpdate(with event: NSEvent) { NSCursor.crosshair.set() }
        }
        let window = KeyWindow(contentRect: NSRect(x: 0, y: 0, width: 800, height: 500), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.acceptsMouseMovedEvents = true
        let content = Content(frame: NSRect(x: 0, y: 0, width: 800, height: 500))
        let chrome = ChromeView(frame: content.frame)
        defer { chrome.close() }
        try XCTUnwrap(window.contentView).addSubview(content)
        try XCTUnwrap(window.contentView).addSubview(chrome)
        var mounted = false
        chrome.onMessage = { json in
            if (try? JSONSerialization.jsonObject(with: json) as? [String: Any])?["payload"].flatMap({ $0 as? [String: Any] })?["event"] as? String == "chromeMounted" {
                mounted = true
            }
        }
        // Two boxes over the content with a cursor and no hover style: moving onto them draws nothing.
        let probe = """
            addEventListener("DOMContentLoaded", () => {
              for (const [left, cursor] of [[600, "pointer"], [700, "text"]]) {
                const box = document.createElement("div");
                box.style.cssText = `position: fixed; left: ${left}px; top: 300px; width: 80px; height: 80px; z-index: 2147483647; cursor: ${cursor}`;
                document.documentElement.append(box);
              }
            });
            """
        try chrome.load(bootstrap: MainWindowController.buildBootstrapScript(sidebarWidth: 260, windowBackgroundColor: "", tabLayout: .default) + probe)
        window.orderFrontRegardless()
        defer { window.orderOut(nil) }
        let booted = await pollUntil { mounted && chrome.isShown }
        XCTAssertTrue(booted, "the bundle never mounted")
        _ = await pollUntil { !chrome.isLinkRunning }
        // The cursor comes with the move's frame or a later AppKit cursor update: wait for it, never for a time.
        func move(_ x: Double, _ y: Double, to cursor: NSCursor) async throws -> NSCursor {
            window.sendEvent(try XCTUnwrap(NSEvent.mouseEvent(
                with: .mouseMoved, location: chrome.convert(NSPoint(x: x, y: y), to: nil), modifierFlags: [],
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil, eventNumber: 0,
                clickCount: 0, pressure: 0
            )))
            _ = await pollUntil(timeout: 5) { NSCursor.current == cursor }
            return NSCursor.current
        }

        let buttonPoint = try await move(95, 22, to: .pointingHand)
        XCTAssertEqual(buttonPoint, .pointingHand, "over a button")
        XCTAssertFalse(chrome.takesPoint(NSPoint(x: 400, y: 450)))
        let contentPoint = try await move(400, 450, to: .crosshair)
        XCTAssertEqual(contentPoint, .crosshair, "the content's own cursor where the page lets the pointer through")
        let pointerBox = try await move(640, 340, to: .pointingHand)
        XCTAssertEqual(pointerBox, .pointingHand, "over a box that changes no pixel under the pointer")
        let textBox = try await move(740, 340, to: .iBeam)
        XCTAssertEqual(textBox, .iBeam, "from one such box to another")
        NSCursor.arrow.set()
        let again = try await move(741, 341, to: .iBeam)
        XCTAssertEqual(again, .iBeam, "the page's cursor does not come back after another view set its own")
    }

    /// The page shows its focus, caret and active selection only while its window is key: a focused field's outline and
    /// blinking caret, then its selection in the active color, go when the window resigns key, the selection turning grey.
    func testFocusCaretAndSelectionFollowTheKeyWindow() async throws {
        final class KeyWindow: NSWindow {
            var key = true
            override var isKeyWindow: Bool { key }
        }
        let window = KeyWindow(contentRect: NSRect(x: 0, y: 0, width: 800, height: 500), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let chrome = ChromeView(frame: NSRect(x: 0, y: 0, width: 800, height: 500))
        defer { chrome.close() }
        try XCTUnwrap(window.contentView).addSubview(chrome)
        var mounted = false
        chrome.onMessage = { json in
            if (try? JSONSerialization.jsonObject(with: json) as? [String: Any])?["payload"].flatMap({ $0 as? [String: Any] })?["event"] as? String == "chromeMounted" {
                mounted = true
            }
        }
        // A field over the chrome: a red outline while focused, a green caret, its text selected or not on demand.
        let probe = """
            addEventListener("DOMContentLoaded", () => {
              const field = document.createElement("input");
              field.id = "probe-field";
              field.value = "WWWWWWWW";
              field.style.cssText = "position: fixed; left: 300px; top: 200px; width: 300px; height: 60px; padding: 0 0 0 10px; border: 0; " +
                "font: 40px system-ui; line-height: 60px; background: white; color: black; caret-color: rgb(0, 255, 0); z-index: 2147483647";
              const style = document.createElement("style");
              style.textContent = "#probe-field:focus { outline: 6px solid rgb(255, 0, 0); outline-offset: 0 }";
              document.head.append(style);
              document.documentElement.append(field);
            });
            (() => {
              const host = window.__liloHost, receive = host.receive;
              host.receive = (message) => {
                if (message?.event !== "probeField") return receive(message);
                const field = document.getElementById("probe-field");
                field.focus();
                if (message.select) field.select(); else field.setSelectionRange(1, 1);
              };
            })();
            """
        try chrome.load(bootstrap: MainWindowController.buildBootstrapScript(sidebarWidth: 260, windowBackgroundColor: "", tabLayout: .default) + probe)
        window.orderFrontRegardless()
        defer { window.orderOut(nil) }
        let booted = await pollUntil { mounted && chrome.isShown }
        XCTAssertTrue(booted, "the bundle never mounted")
        window.makeFirstResponder(chrome)

        /// How many pixels of the presented frame in `rect` pass `test`, given (red, green, blue).
        func count(_ rect: NSRect, _ test: (Int, Int, Int) -> Bool) -> Int {
            guard let surface = chrome.layer?.contents as? IOSurface else { return 0 }
            surface.lock(options: .readOnly, seed: nil)
            defer { surface.unlock(options: .readOnly, seed: nil) }
            let scale = window.backingScaleFactor
            var found = 0
            for y in Int(rect.minY * scale)..<Int(rect.maxY * scale) {
                let row = unsafe (surface.baseAddress + y * surface.bytesPerRow).assumingMemoryBound(to: UInt8.self)
                for x in Int(rect.minX * scale)..<Int(rect.maxX * scale) {
                    let (red, green, blue) = unsafe (Int(row[x * 4 + 2]), Int(row[x * 4 + 1]), Int(row[x * 4]))
                    if test(red, green, blue) { found += 1 }
                }
            }
            return found
        }
        let outline = NSRect(x: 294, y: 194, width: 6, height: 72)
        let field = NSRect(x: 300, y: 200, width: 300, height: 60)
        let red = { (r: Int, g: Int, b: Int) in r > 200 && g < 60 && b < 60 }
        let green = { (r: Int, g: Int, b: Int) in g > 200 && r < 80 && b < 80 }
        // The selection's color: tinted when active, the system's inactive selection grey when not.
        let tinted = { (r: Int, g: Int, b: Int) in max(r, g, b) - min(r, g, b) > 30 }
        var inactive = [0, 0, 0]
        chrome.effectiveAppearance.performAsCurrentDrawingAppearance {
            let color = NSColor.unemphasizedSelectedTextBackgroundColor.usingColorSpace(.sRGB)
            inactive = [color?.redComponent, color?.greenComponent, color?.blueComponent].map { Int((($0 ?? 0) * 255).rounded()) }
        }
        let grey = { (r: Int, g: Int, b: Int) in zip([r, g, b], inactive).allSatisfy { abs($0 - $1) <= 6 } }
        /// Whether a frame drawn over the next 1.2 s, the caret's blink included, has a green pixel in the field.
        func caretShows() async -> Bool {
            await pollUntil(timeout: 1.2) { count(field, green) > 0 }
        }
        func setKey(_ key: Bool) {
            window.key = key
            NotificationCenter.default.post(name: key ? NSWindow.didBecomeKeyNotification : NSWindow.didResignKeyNotification, object: window)
        }

        chrome.deliver(Data(#"{"event":"probeField","select":false}"#.utf8))
        let outlined = await pollUntil { count(outline, red) > 100 }
        XCTAssertTrue(outlined, "the focused field shows no focus outline in the key window")
        let caret = await caretShows()
        XCTAssertTrue(caret, "the focused field shows no caret in the key window")
        chrome.deliver(Data(#"{"event":"probeField","select":true}"#.utf8))
        let selected = await pollUntil { count(field, tinted) > 2000 }
        XCTAssertTrue(selected, "the selection is not in the active color in the key window: \(count(field, tinted)) tinted pixels")

        setKey(false)
        let dimmed = await pollUntil { count(outline, red) == 0 && count(field, tinted) == 0 && count(field, grey) > 2000 }
        XCTAssertTrue(dimmed, "out of the key window: \(count(outline, red)) outline, \(count(field, tinted)) tinted, \(count(field, grey)) grey pixels")
        chrome.deliver(Data(#"{"event":"probeField","select":false}"#.utf8))
        _ = await pollUntil { !chrome.isLinkRunning }
        let hiddenCaret = await caretShows()
        XCTAssertFalse(hiddenCaret, "the caret blinks out of the key window")

        setKey(true)
        let back = await pollUntil { count(outline, red) > 100 }
        XCTAssertTrue(back, "the focus outline does not come back with the key window")
    }

    /// An 800 by 500 chrome in a shown, transparent window that never takes focus: a hidden page keeps the host's calls.
    private func shownChrome() throws -> (window: NSWindow, chrome: ChromeView) {
        let frame = NSRect(x: 0, y: 0, width: 800, height: 500)
        let window = NSWindow(contentRect: frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.alphaValue = 0
        window.ignoresMouseEvents = true
        let chrome = ChromeView(frame: frame)
        try XCTUnwrap(window.contentView).addSubview(chrome)
        window.orderFrontRegardless()
        return (window, chrome)
    }

    /// A booted chrome in a shown, transparent window that never takes focus, whose `probeFade` message adds a red
    /// square at its top left fading in over `duration`.
    private func fadingChrome(duration: Int) async throws -> (window: NSWindow, chrome: ChromeView) {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.alphaValue = 0
        window.ignoresMouseEvents = true
        let chrome = ChromeView(frame: NSRect(x: 0, y: 0, width: 400, height: 300))
        try XCTUnwrap(window.contentView).addSubview(chrome)
        var mounted = false
        chrome.onMessage = { json in
            let message = try? JSONSerialization.jsonObject(with: json) as? [String: Any]
            if (message?["payload"] as? [String: Any])?["event"] as? String == "chromeMounted" { mounted = true }
        }
        let probe = """
            (() => {
              const host = window.__liloHost, receive = host.receive;
              host.receive = (message) => {
                if (message?.event !== "probeFade") return receive(message);
                const sheet = document.styleSheets[0];
                sheet.insertRule("@keyframes probe-in{from{opacity:0}}", sheet.cssRules.length);
                sheet.insertRule(".probe-fade{position:fixed;left:0;top:0;width:60px;height:60px;z-index:2147483647;background:#f00;animation:probe-in \(duration)ms}", sheet.cssRules.length);
                const fade = document.createElement("div");
                fade.className = "probe-fade";
                document.body.append(fade);
              };
            })();
            """
        try chrome.load(bootstrap: MainWindowController.buildBootstrapScript(sidebarWidth: 260, windowBackgroundColor: "", tabLayout: .default) + probe)
        window.orderFrontRegardless()
        let booted = await pollUntil { mounted && chrome.isShown }
        XCTAssertTrue(booted, "the bundle never mounted in a shown view")
        _ = await pollUntil { !chrome.isLinkRunning }
        return (window, chrome)
    }

    private func red(_ chrome: ChromeView) -> Bool {
        guard let surface = chrome.layer?.contents as? IOSurface else { return false }
        surface.lock(options: .readOnly, seed: nil)
        defer { surface.unlock(options: .readOnly, seed: nil) }
        let bytes = unsafe surface.baseAddress.assumingMemoryBound(to: UInt8.self)
        let at = 20 * surface.bytesPerRow + 20 * 4
        return unsafe bytes[at + 2] > 250 && bytes[at + 1] < 5 && bytes[at] < 5
    }

    /// A screen change or a wake mid-fade, as a lid closing onto an external screen, still ends the fade opaque; with
    /// nothing pending it leaves no display link running and no timer.
    func testScreenChangeMidFadeEndsOpaqueAndStaysIdle() async throws {
        let (window, chrome) = try await fadingChrome(duration: 300)
        defer { chrome.close(); window.orderOut(nil) }
        chrome.deliver(Data(#"{"event":"probeFade"}"#.utf8))
        try await Task.sleep(for: .milliseconds(60))
        NotificationCenter.default.post(name: NSWindow.didChangeScreenNotification, object: window)
        NotificationCenter.default.post(name: NSApplication.didChangeScreenParametersNotification, object: NSApp)
        NSWorkspace.shared.notificationCenter.post(name: NSWorkspace.screensDidWakeNotification, object: NSWorkspace.shared)
        let opaque = await pollUntil(timeout: 3) { !chrome.isLinkRunning && red(chrome) }
        XCTAssertTrue(opaque, "the fade never ended opaque after a screen change, link \(chrome.isLinkRunning), frames \(chrome.frames)")
        // Idle counted past the first change's delayed second read: how many frames the fade took depends on vsync under load.
        try await Task.sleep(for: .milliseconds(700))
        XCTAssertTrue(red(chrome))
        let frames = chrome.frames
        NotificationCenter.default.post(name: NSWindow.didChangeScreenNotification, object: window)
        NSWorkspace.shared.notificationCenter.post(name: NSWorkspace.didWakeNotification, object: NSWorkspace.shared)
        // Past the delayed second read of the visibility.
        try await Task.sleep(for: .milliseconds(700))
        XCTAssertFalse(chrome.isLinkRunning, "a screen change with nothing pending started the display link")
        XCTAssertNil(chrome.frameLink.watchdog, "an idle chrome keeps a watchdog timer")
        XCTAssertEqual(chrome.frames, frames, "a screen change with nothing pending drew a frame")
    }

    /// A window server holding every surface tick after tick gets one more surface: the fade goes on drawing.
    func testFadeDrawsWhileTheWindowServerHoldsEverySurface() async throws {
        let (window, chrome) = try await fadingChrome(duration: 2000)
        defer { chrome.close(); window.orderOut(nil) }
        let held = chrome.surfaces
        for surface in held { surface.incrementUseCount() }
        defer { for surface in held { surface.decrementUseCount() } }
        chrome.deliver(Data(#"{"event":"probeFade"}"#.utf8))
        let frames = chrome.frames
        let drawn = await pollUntil(timeout: 1) { chrome.frames > frames }
        XCTAssertTrue(drawn, "no frame drawn while every surface is in use, link \(chrome.isLinkRunning), surfaces \(chrome.surfaces.count)")
    }

    /// A display link that stops ticking mid-fade, as one can after a screen change, is made anew.
    func testWatchdogReplacesADisplayLinkThatStopsTicking() async throws {
        let (window, chrome) = try await fadingChrome(duration: 2000)
        defer { chrome.close(); window.orderOut(nil) }
        chrome.deliver(Data(#"{"event":"probeFade"}"#.utf8))
        let running = await pollUntil(timeout: 1) { chrome.isLinkRunning }
        XCTAssertTrue(running, "the fade never started the display link")
        let dead = try XCTUnwrap(chrome.frameLink.link)
        dead.invalidate()
        let frames = chrome.frames
        let revived = await pollUntil(timeout: 1) { chrome.frames > frames + 2 && chrome.frameLink.link !== dead }
        XCTAssertTrue(revived, "frames stopped with the display link, frames \(chrome.frames) from \(frames)")
    }
}
