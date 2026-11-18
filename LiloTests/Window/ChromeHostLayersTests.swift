import IOSurface
import QuartzCore
import XCTest
@testable import Lilo

@MainActor
final class ChromeHostLayersTests: XCTestCase {
    /// The interface held mid-swipe between two Spaces, its faded tab lists scrolled, renders the same through the host
    /// layers as through the single surface, over a transparent backdrop; hidden, the view holds no tile surface.
    func testHostLayersComposeAsTheSingleSurface() async throws {
        let browser = try await TemporaryBrowserContext()
        defer { browser.tearDown() }
        let context = browser.context
        let profileId = try XCTUnwrap(context.profileManager).createProfile(name: "P").id
        let spaces = try (0..<2).map { try XCTUnwrap(context.spaceManager).createSpace(name: "S\($0)", profileId: profileId) }
        context.settingsStore?.didPromptDefaultBrowser = true
        let controller = MainWindowController(context: context)
        let window = try XCTUnwrap(controller.window)
        window.setFrame(NSRect(x: 0, y: 0, width: 900, height: 600), display: false)
        controller.setupBridgeEarly()
        controller.setupBridgeLate()
        let chrome = controller.chromeView
        chrome.usesHostLayers = true
        var held = false
        let route = chrome.onMessage
        chrome.onMessage = { json in
            if let message = try? JSONSerialization.jsonObject(with: json) as? [String: Any], message["action"] as? String == "probeHeld" { held = true }
            route?(json)
        }
        // Scrolls each pane's faded tab list off a tile's edge.
        let probe = """
            (() => {
              const host = window.__liloHost, receive = host.receive;
              host.receive = (message) => {
                if (message?.event !== "probeHold") return receive(message);
                for (const list of document.querySelectorAll(".space-scroll")) list.scrollTop = 37;
                requestAnimationFrame(() => requestAnimationFrame(() => webkit.messageHandlers.lilo.postMessage({ action: "probeHeld", payload: {} })));
              };
            })();
            """
        try chrome.load(bootstrap: MainWindowController.buildBootstrapScript(
            sidebarWidth: controller.sidebarExpandedWidth, windowBackgroundColor: "", tabLayout: controller.shownTabLayout
        ) + probe)
        controller.setupViews()
        context.windows.add(controller)
        for space in spaces.reversed() {
            controller.switchToSpace(space.id)
            for _ in 0..<30 { _ = controller.createTabStateFirst(url: URL(string: "about:blank"), activate: false) }
        }
        let ready = await pollUntil { controller.didReceiveChromeReady }
        XCTAssertTrue(ready, "the bootstrap never posted ready")
        controller.sendInitialState()
        window.orderFrontRegardless()
        defer { window.orderOut(nil) }
        let revealed = await pollUntil { controller.didChromeVisualReady && chrome.isShown }
        XCTAssertTrue(revealed, "the chrome never revealed itself")
        chrome.deliver("receive", json: try JSONSerialization.data(withJSONObject: ["event": "probeHold"]))
        let holding = await pollUntil { held }
        XCTAssertTrue(holding, "the probe never scrolled the lists")
        // Still: no frame presented for half a second.
        func settle() async -> Bool {
            var last = chrome.frames
            for _ in 0..<60 {
                try? await Task.sleep(for: .milliseconds(500))
                if chrome.frames == last { return true }
                last = chrome.frames
            }
            return false
        }
        // The view's backing layer renders only its contents: a plain layer in its place, with its contents and its
        // sublayers moved in for the render, renders the whole tree.
        func render() throws -> (pixels: [UInt8], width: Int) {
            let root = try XCTUnwrap(chrome.layer)
            let scale = root.contentsScale
            let (width, height) = (Int(root.bounds.width * scale), Int(root.bounds.height * scale))
            let bitmap = try XCTUnwrap(CGContext(
                data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                space: try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB)),
                bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue
            ))
            bitmap.scaleBy(x: scale, y: scale)
            let mirror = CALayer()
            mirror.frame = root.bounds
            mirror.isGeometryFlipped = root.isGeometryFlipped
            (mirror.contents, mirror.contentsRect, mirror.contentsGravity, mirror.contentsCenter, mirror.contentsScale) =
                (root.contents, root.contentsRect, root.contentsGravity, root.contentsCenter, root.contentsScale)
            let sublayers = root.sublayers ?? []
            sublayers.forEach(mirror.addSublayer)
            mirror.render(in: bitmap)
            sublayers.forEach(root.addSublayer)
            let data = try XCTUnwrap(bitmap.data)
            return (unsafe Array(UnsafeBufferPointer(start: data.assumingMemoryBound(to: UInt8.self), count: width * height * 4)), width)
        }
        // Fingers held on the trackpad mid-swipe: the pager stays between the two panes.
        let screenHeight = try XCTUnwrap(NSScreen.screens.first).frame.height
        func wheel(_ phase: CGScrollPhase, dx: Int32) throws {
            let event = try XCTUnwrap(CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 2, wheel1: 0, wheel2: dx, wheel3: 0))
            event.location = CGPoint(x: 100, y: screenHeight - 300)
            event.setIntegerValueField(.scrollWheelEventIsContinuous, value: 1)
            event.setIntegerValueField(.scrollWheelEventScrollPhase, value: Int64(phase.rawValue))
            chrome.scrollWheel(with: try XCTUnwrap(NSEvent(cgEvent: event)))
        }
        try wheel(.began, dx: 0)
        for _ in 0..<4 { try wheel(.changed, dx: -25) }
        defer { try? wheel(.ended, dx: 0) }
        let still = await settle()
        XCTAssertTrue(still, "the interface never stopped drawing")
        let hostLayers = try XCTUnwrap(chrome.hostLayers)
        XCTAssertFalse(hostLayers.isEmpty, "no host layer: the comparison would not cover them")
        let ports = try XCTUnwrap(chrome.layer?.sublayers?.last?.sublayers)
        print("HOST-LAYERS-PIXELS \(ports.count) layers, \(ports.filter { $0.mask != nil }.count) masked")

        let layered = try render()
        // Read from the surface shown: the bytes the frame still draws under the layers, which draw their ports themselves.
        let frame = try XCTUnwrap(chrome.layer?.contents as? IOSurface)
        let scale = try XCTUnwrap(chrome.layer).contentsScale
        _ = unsafe frame.lock(options: .readOnly, seed: nil)
        var (under, area) = (0, 0)
        for port in ports {
            let rect = port.frame.applying(CGAffineTransform(scaleX: scale, y: scale)).integral
            let (left, right) = (max(Int(rect.minX), 0), min(Int(rect.maxX), frame.width))
            for y in max(Int(rect.minY), 0)..<min(Int(rect.maxY), frame.height) {
                let row = unsafe frame.baseAddress.advanced(by: y * frame.bytesPerRow).assumingMemoryBound(to: UInt8.self)
                for x in left * 4..<right * 4 where unsafe row[x] != 0 { under += 1 }
                area += (right - left) * 4
            }
        }
        _ = unsafe frame.unlock(options: .readOnly, seed: nil)
        XCTAssertGreaterThan(area, 0)
        print("HOST-LAYERS-PIXELS mid-swipe: the frame holds \(under) nonzero bytes of \(area) under the ports")
        let framesBefore = chrome.frames
        chrome.usesHostLayers = false
        let drawn = await pollUntil { chrome.frames > framesBefore }
        XCTAssertTrue(drawn, "no single surface frame")
        let settled = await settle()
        XCTAssertTrue(settled, "the single surface never stopped drawing")
        XCTAssertNil(chrome.hostLayers)
        let single = try render()
        XCTAssertEqual(layered.pixels.count, single.pixels.count)
        XCTAssertTrue(single.pixels.contains { $0 != 0 }, "blank frame")
        var (largest, differing, at) = (0, 0, 0)
        for index in single.pixels.indices {
            let difference = abs(Int(layered.pixels[index]) - Int(single.pixels[index]))
            if difference > 0 { differing += 1 }
            if difference > largest { (largest, at) = (difference, index) }
        }
        let pixel = at / 4
        // Core Animation multiplies a mask and blends in its own rounding, the engine in its own: one level apart at most.
        XCTAssertLessThanOrEqual(largest, 1, "largest difference \(largest) at \(pixel % layered.width),\(pixel / layered.width); \(differing) bytes differ")
        print("HOST-LAYERS-PIXELS largest difference \(largest), \(differing) of \(single.pixels.count) bytes differ")

        chrome.usesHostLayers = true
        let relayered = await pollUntil { chrome.hostLayers?.isEmpty == false }
        XCTAssertTrue(relayered, "the layers did not come back")
        window.orderOut(nil)
        let hidden = await pollUntil { !chrome.isShown }
        XCTAssertTrue(hidden)
        XCTAssertEqual(chrome.hostLayers?.surfaceBytes, 0, "a hidden view keeps tile surfaces")
    }
}
