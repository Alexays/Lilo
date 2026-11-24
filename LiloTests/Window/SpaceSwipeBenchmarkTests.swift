import AppKit
import XCTest
@testable import Lilo

/// `make space-swipe-bench`: trackpad swipes between two Spaces of Stitch tabs on the real interface, at 120 Hz with
/// momentum, timing each chrome frame. Reports the longest gap between two frames of a swipe, the gap that carries the
/// Space switch, and the main thread's longest stall, overall and in the turn that switched. The gaps are seen from a
/// main-thread timer, up to a few ms after the frames; LILO_CHROME_FRAME_TRACE logs each frame's own interval and cost
/// (ChromeFrameTrace). Writes the report to the path in LILO_SPACE_SWIPE_BENCH; skipped otherwise.
@MainActor
final class SpaceSwipeBenchmarkTests: XCTestCase {
    private var browserContext: TemporaryBrowserContext!
    private var server: TinyHTTPServer!

    /// A page with enough boxes and text to cost style, layout and paint.
    nonisolated private static func page(_ n: Int) -> String {
        let items = (0..<600).map { "<li style='display:flex;gap:4px'><b>Item \($0)</b><span>tab \(n) text \($0 * 7)</span></li>" }.joined()
        return "<title>T\(n)</title><body style='margin:0;background:rgb(\(n),20,40)'><ul style='margin:0'>\(items)</ul>"
    }

    override func setUp() async throws {
        try await super.setUp()
        guard ProcessInfo.processInfo.environment["LILO_SPACE_SWIPE_BENCH"] != nil else { throw XCTSkip("Run by make space-swipe-bench") }
        if ProcessInfo.processInfo.environment["LILO_CHROME_FRAME_TRACE"] != nil { UserDefaults.standard.register(defaults: ["ChromeFrameTrace": true]) }
        browserContext = try await TemporaryBrowserContext()
        server = try await TinyHTTPServer { request in
            let path = request.split(separator: " ").dropFirst().first.map(String.init) ?? ""
            let body = path.hasPrefix("/r") ? "<title>Row \(path.dropFirst(2))</title>" : Self.page(Int(path.dropFirst(2)) ?? 0)
            return ("200 OK", ["Content-Type: text/html"], Data(body.utf8))
        }
    }

    override func tearDown() {
        browserContext?.tearDown()
        browserContext = nil
        server = nil
        super.tearDown()
    }

    func testSwipeFrames() async throws {
        executionTimeAllowance = 600
        let context = browserContext.context
        context.settingsStore?.set("stitchWebTabs", value: "true")
        context.settingsStore?.didPromptDefaultBrowser = true
        let profileId = try XCTUnwrap(context.profileManager).createProfile(name: "P").id
        let spaces = try (0..<2).map { try XCTUnwrap(context.spaceManager).createSpace(name: "S\($0)", profileId: profileId) }
        let controller = MainWindowController(context: context)
        let window = try XCTUnwrap(controller.window)
        window.setFrame(NSRect(x: 0, y: 0, width: 1200, height: 800), display: false)
        controller.setupBridgeEarly()
        controller.setupBridgeLate()
        try controller.chromeView.load(bootstrap: MainWindowController.buildBootstrapScript(
            sidebarWidth: controller.sidebarExpandedWidth, windowBackgroundColor: "", tabLayout: controller.shownTabLayout
        ))
        controller.setupViews()
        context.windows.add(controller)
        controller.switchToSpace(spaces[0].id)
        let ready = await pollUntil { controller.didReceiveChromeReady }
        XCTAssertTrue(ready)
        controller.sendInitialState()
        controller.didCompleteSessionRestore = true
        window.level = .statusBar
        // On screen whatever desktop or full-screen app is in front: an occluded chrome draws no frame.
        window.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        window.orderFrontRegardless()
        defer { window.orderOut(nil) }
        let revealed = await pollUntil { controller.didChromeVisualReady && controller.chromeView.isShown }
        XCTAssertTrue(revealed)

        // In each Space background tabs of a small page for its rows (LILO_SPACE_SWIPE_TABS, 40 by default), then the
        // active tab's page; the second Space filled first so that the first shows when the swipes begin.
        let rows = Int(ProcessInfo.processInfo.environment["LILO_SPACE_SWIPE_TABS"] ?? "") ?? 40
        for (index, space) in spaces.enumerated().reversed() {
            controller.switchToSpace(space.id)
            for n in 0..<rows { _ = controller.createTabStateFirst(url: URL(string: "http://127.0.0.1:\(server.port)/r\(index)-\(n)"), activate: false) }
            _ = controller.createTabStateFirst(url: URL(string: "http://127.0.0.1:\(server.port)/t\(index + 1)"))
            _ = await pollUntil { controller.tabManager.activeStitchView.map { !$0.isLoading && $0.url != nil } == true }
            await settle(controller.chromeView)
        }

        // The rows' pages finish loading, and their updates reach the sidebar, before the first swipe.
        try await Task.sleep(for: .seconds(3))
        await settle(controller.chromeView)

        var longest: [Double] = [], switching: [Double] = [], stalls: [Double] = [], switchStalls: [Double] = []
        let runs = Int(ProcessInfo.processInfo.environment["LILO_SPACE_SWIPE_RUNS"] ?? "") ?? 20
        for run in 0..<runs {
            let before = controller.tabManager.currentSpaceId
            let sample = try await swipe(controller, sign: run % 2 == 0 ? 1 : -1)
            XCTAssertNotEqual(controller.tabManager.currentSpaceId, before, "swipe \(run) switched no Space")
            longest.append(sample.longest)
            stalls.append(sample.stall)
            if let gap = sample.switching { switching.append(gap) }
            if let gap = sample.switchStall { switchStalls.append(gap) }
        }
        func median(_ values: [Double]) -> Double { values.isEmpty ? -1 : values.sorted()[values.count / 2] }
        var load = [Double](repeating: 0, count: 3)
        _ = getloadavg(&load, 3)
        let report = [
            String(format: "swipes %d, frames at %.0f Hz", runs, Double(NSScreen.main?.maximumFramesPerSecond ?? 0)),
            String(format: "longest frame gap  median %6.1f ms  max %6.1f ms", median(longest), longest.max() ?? -1),
            String(format: "switch frame gap   median %6.1f ms  max %6.1f ms  (n=%d)", median(switching), switching.max() ?? -1, switching.count),
            String(format: "main thread stall  median %6.1f ms  max %6.1f ms", median(stalls), stalls.max() ?? -1),
            String(format: "stall at switch    median %6.1f ms  max %6.1f ms", median(switchStalls), switchStalls.max() ?? -1),
            String(format: "load average %.1f", load[0])
        ].joined(separator: "\n") + "\n"
        print(report)
        if let out = ProcessInfo.processInfo.environment["LILO_SPACE_SWIPE_BENCH"] { try report.write(toFile: out, atomically: true, encoding: .utf8) }
    }

    /// One swipe of 120 Hz wheel events with momentum, as ChromeSoakTests sends: the longest gap between two chrome frames,
    /// the gap ending on the first frame after the Space switched, and the longest the main thread went without its loop.
    private func swipe(_ controller: MainWindowController, sign: Double) async throws
        -> (longest: Double, switching: Double?, stall: Double, switchStall: Double?) {
        let chrome = controller.chromeView
        let startSpace = controller.tabManager.currentSpaceId
        var lastFrame = chrome.frames, lastFrameAt: CFTimeInterval?, lastTick = CACurrentMediaTime()
        var longest = 0.0, stall = 0.0, switchedAt: CFTimeInterval?, switching: Double?, switchStall: Double?
        let probe = Timer(timeInterval: 0.001, repeats: true) { _ in
            MainActor.assumeIsolated {
                let now = CACurrentMediaTime()
                stall = max(stall, now - lastTick)
                if switchedAt == nil, controller.tabManager.currentSpaceId != startSpace {
                    switchedAt = now
                    switchStall = (now - lastTick) * 1000
                }
                lastTick = now
                // An idle chrome draws nothing: a gap counts only while the display link runs.
                if !chrome.isLinkRunning { lastFrameAt = nil }
                guard chrome.frames != lastFrame else { return }
                lastFrame = chrome.frames
                if let previous = lastFrameAt {
                    longest = max(longest, now - previous)
                    if switching == nil, let switchedAt, switchedAt >= previous { switching = (now - previous) * 1000 }
                }
                lastFrameAt = now
            }
        }
        RunLoop.main.add(probe, forMode: .common)
        defer { probe.invalidate() }

        let screenHeight = try XCTUnwrap(NSScreen.screens.first).frame.height
        var events: [(Double, Int64, Int64)] = [(0, 1, 0)] + Array(repeating: (10 * sign, 2, 0), count: 12) + [(0, 4, 0), (20 * sign, 0, 1)]
        var delta = 20 * 0.95
        while delta >= 0.3 {
            events.append((delta * sign, 0, 2))
            delta *= 0.95
        }
        events.append((0, 0, 3))
        let begin = CACurrentMediaTime()
        for (step, event) in events.enumerated() {
            while CACurrentMediaTime() - begin < Double(step) / 120 { try await Task.sleep(for: .microseconds(500)) }
            let wheel = try XCTUnwrap(CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 2, wheel1: 0,
                                              wheel2: Int32(-event.0.rounded()), wheel3: 0))
            wheel.setIntegerValueField(.scrollWheelEventIsContinuous, value: 1)
            wheel.setDoubleValueField(.scrollWheelEventPointDeltaAxis2, value: -event.0)
            wheel.setDoubleValueField(.scrollWheelEventFixedPtDeltaAxis2, value: -event.0)
            // The scroll phase and the momentum phase fields.
            wheel.setIntegerValueField(try XCTUnwrap(CGEventField(rawValue: 99)), value: event.1)
            wheel.setIntegerValueField(try XCTUnwrap(CGEventField(rawValue: 123)), value: event.2)
            wheel.location = CGPoint(x: 130, y: screenHeight - 400)
            chrome.scrollWheel(with: try XCTUnwrap(NSEvent(cgEvent: wheel)))
        }
        await settle(chrome)
        return (longest * 1000, switching, stall * 1000, switchStall)
    }

    /// Until the chrome has drawn nothing for 100 ms, or 10 s.
    private func settle(_ chrome: ChromeView) async {
        var last = -1, still = 0
        for _ in 0..<1000 where still < 10 {
            still = chrome.frames == last && !chrome.isLinkRunning ? still + 1 : 0
            last = chrome.frames
            try? await Task.sleep(for: .milliseconds(10))
        }
    }
}
