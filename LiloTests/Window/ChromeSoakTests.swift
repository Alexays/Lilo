import Darwin
import StitchC
import XCTest
@testable import Lilo

/// A long session on the real interface: tabs opened and closed by the thousand, Space swipes, the sidebar, the command
/// bar, settings, live resize, the theme, and a second window closed and opened again. No crash, no failed page, the main
/// thread never blocked a second on a quiet machine, and the page's memory and the threads flat after the warm-up. It
/// runs only when `TEST_RUNNER_LILO_CHROME_SOAK` gives its number of cycles, and prints one SOAK line per cycle.
@MainActor
final class ChromeSoakTests: XCTestCase {
    func testLongSessionStaysFlat() async throws {
        let cycles = Int(ProcessInfo.processInfo.environment["LILO_CHROME_SOAK"] ?? "") ?? 0
        try XCTSkipIf(cycles < 4, "set TEST_RUNNER_LILO_CHROME_SOAK to a number of cycles")
        executionTimeAllowance = 60 * 60 * 4
        let browser = try await TemporaryBrowserContext()
        defer { browser.tearDown() }
        let context = browser.context
        context.settingsStore?.didPromptDefaultBrowser = true
        let profileId = try XCTUnwrap(context.profileManager).createProfile(name: "P").id
        let spaces = try (0..<3).map {
            try XCTUnwrap(context.spaceManager).createSpace(name: "S\($0)", color: ["#e05a9c", "#4a90d9", "#3cb371"][$0], profileId: profileId)
        }
        let main = try await open(context, space: spaces[0].id)
        defer { main.window?.orderOut(nil) }
        for index in 0..<8 { _ = main.createTabStateFirst(url: URL(string: "about:blank#kept\(index)")) }

        // The longest the main thread went without running its loop, from a timer every 5 ms. Opening ten tabs at once
        // launches their web processes on the main thread: those stalls are printed, not counted.
        var longestStall: TimeInterval = 0, lastTick = CACurrentMediaTime(), step = "start"
        let watchdog = Timer.scheduledTimer(withTimeInterval: 0.005, repeats: true) { _ in
            MainActor.assumeIsolated {
                let now = CACurrentMediaTime()
                if now - lastTick > 0.1 { print(String(format: "SOAK stall %.0f ms in %@", (now - lastTick) * 1000, step)) }
                if !step.hasPrefix("tabs") { longestStall = max(longestStall, now - lastTick) }
                lastTick = now
            }
        }
        RunLoop.main.add(watchdog, forMode: .common)
        defer { watchdog.invalidate() }

        let warmUp = max(2, cycles / 10)
        var baseline: (chrome: UInt64, threads: Int)?
        var peak: UInt64 = 0
        for cycle in 0..<cycles {
            let chrome = main.chromeView
            step = "tabs \(cycle)"
            // Tabs: ten opened in the current Space, then closed.
            let opened = (0..<10).compactMap { main.createTabStateFirst(url: URL(string: "about:blank#\(cycle)-\($0)"))?.id }
            await settle(chrome)
            for id in opened { main.closeTabStateFirst(id: id, undoable: false, askingPage: false) }
            await settle(chrome)

            step = "swipes \(cycle)"
            // Two swipes, one each way, with momentum, at 120 Hz.
            for sign in [1.0, -1.0] { try await swipe(main, sign: sign) }
            main.switchToSpace(spaces[cycle % spaces.count].id)
            await settle(chrome)

            step = "sidebar \(cycle)"
            main.toggleSidebar()
            await settle(chrome)
            main.toggleSidebar()
            await settle(chrome)

            step = "command bar \(cycle)"
            // The command bar and settings, each closed with Escape.
            main.bridgeRouter.send(event: "openCommandBar", data: ["newTab": false])
            await settle(chrome)
            try escape(main)
            step = "settings \(cycle)"
            main.openSettings(nil)
            await settle(chrome)
            try escape(main)
            await settle(chrome)

            step = "resize \(cycle)"
            // A live resize in steps, back to the start.
            let window = try XCTUnwrap(main.window), start = window.frame
            chrome.viewWillStartLiveResize()
            for step in [80.0, 160, 240, 160, 80, 0] {
                window.setFrame(NSRect(x: start.minX, y: start.minY, width: start.width + step, height: start.height - step / 2), display: true)
                try await Task.sleep(for: .milliseconds(8))
            }
            chrome.viewDidEndLiveResize()

            step = "appearance \(cycle)"
            window.appearance = NSAppearance(named: cycle % 2 == 0 ? .darkAqua : .aqua)
            await settle(chrome)

            step = "second window \(cycle)"
            // A second window, opened, used and closed: its page, surfaces and context share go with it.
            if cycle % 5 == 0 {
                let other = try await open(context, space: spaces[1].id)
                other.toggleSidebar()
                await settle(other.chromeView)
                other.window?.close()
            }

            XCTAssertFalse(chrome.failed, "the chrome page failed at cycle \(cycle)")
            XCTAssertEqual(main.chromeReloadAttempts.count, 0, "the chrome page was loaded again at cycle \(cycle)")
            let memory = try Self.memory(chrome)
            let now = (chrome: memory.render_bytes + memory.layout_bytes + memory.image_bytes, threads: Self.threads())
            let footprint = Self.footprint()
            peak = max(peak, footprint)
            if cycle == warmUp { baseline = now }
            var load = [Double](repeating: 0, count: 3)
            _ = getloadavg(&load, 3)
            print(String(format: "SOAK cycle %d footprint %.1f MB chrome %.1f MB script %.1f MB threads %d stall %.0f ms windows %d load %.1f",
                         cycle, Double(footprint) / 1_048_576, Double(now.chrome) / 1_048_576, Double(memory.script_bytes) / 1_048_576,
                         now.threads, longestStall * 1000, context.windows.windows.count, load[0]))
        }
        // Drained of the last cycle's work: the idle release takes the spare surfaces back after five seconds.
        try await Task.sleep(for: .seconds(7))
        let memory = try Self.memory(main.chromeView)
        let end = (chrome: memory.render_bytes + memory.layout_bytes + memory.image_bytes, threads: Self.threads())
        let start = try XCTUnwrap(baseline)
        // The process footprint is printed, not checked: malloc keeps freed large blocks, and the tabs' web views count.
        print(String(format: "SOAK end footprint %.1f MB (peak %.1f) chrome %.1f MB (warm %.1f) threads %d (warm %d) longest stall %.0f ms",
                     Double(Self.footprint()) / 1_048_576, Double(peak) / 1_048_576, Double(end.chrome) / 1_048_576,
                     Double(start.chrome) / 1_048_576, end.threads, start.threads, longestStall * 1000))
        XCTAssertLessThan(Double(end.chrome), Double(start.chrome) * 1.25 + 8 * 1_048_576, "the page's memory grew after the warm-up")
        XCTAssertLessThanOrEqual(end.threads, start.threads + 4, "threads grew after the warm-up")
        XCTAssertLessThan(longestStall, 1, "the main thread stalled")
        XCTAssertEqual(context.windows.windows.count, 1)
    }

    /// A window booted, revealed and settled on `space`.
    private func open(_ context: BrowserContext, space: UUID) async throws -> MainWindowController {
        let controller = MainWindowController(context: context)
        let window = try XCTUnwrap(controller.window)
        window.setFrame(NSRect(x: 0, y: 0, width: 1000, height: 700), display: false)
        controller.setupBridgeEarly()
        controller.setupBridgeLate()
        controller.loadChromeUI()
        controller.setupViews()
        context.windows.add(controller)
        controller.switchToSpace(space)
        controller.didCompleteSessionRestore = true
        let ready = await pollUntil { controller.didReceiveChromeReady }
        XCTAssertTrue(ready, "the chrome never posted ready")
        if !controller.hasDispatchedChromeInitialState { controller.sendInitialState() }
        window.orderFrontRegardless()
        let revealed = await pollUntil { controller.didChromeVisualReady && controller.chromeView.isShown }
        XCTAssertTrue(revealed, "the chrome never revealed itself")
        await settle(controller.chromeView)
        return controller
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

    private func swipe(_ controller: MainWindowController, sign: Double) async throws {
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
            wheel.location = CGPoint(x: 130, y: screenHeight - 350)
            controller.chromeView.scrollWheel(with: try XCTUnwrap(NSEvent(cgEvent: wheel)))
        }
        await settle(controller.chromeView)
    }

    private func escape(_ controller: MainWindowController) throws {
        let window = try XCTUnwrap(controller.window)
        for type in [NSEvent.EventType.keyDown, .keyUp] {
            window.sendEvent(try XCTUnwrap(NSEvent.keyEvent(
                with: type, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: window.windowNumber, context: nil, characters: "\u{1b}", charactersIgnoringModifiers: "\u{1b}",
                isARepeat: false, keyCode: 53
            )))
        }
    }

    private static func memory(_ chrome: ChromeView) throws -> StitchMemory {
        var memory = StitchMemory()
        memory.size = UInt32(MemoryLayout<StitchMemory>.size)
        XCTAssertEqual(stitch_page_memory(try XCTUnwrap(chrome.page).handle, &memory), STITCH_OK)
        return memory
    }

    private static func footprint() -> UInt64 {
        var info = task_vm_info_data_t()
        var count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<integer_t>.size)
        _ = unsafe withUnsafeMutablePointer(to: &info) {
            unsafe $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) { unsafe task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count) }
        }
        return info.phys_footprint
    }

    private static func threads() -> Int {
        var list: thread_act_array_t?
        var count: mach_msg_type_number_t = 0
        guard unsafe task_threads(mach_task_self_, &list, &count) == KERN_SUCCESS, let list = unsafe list else { return 0 }
        for index in 0..<Int(count) { unsafe mach_port_deallocate(mach_task_self_, list[index]) }
        unsafe vm_deallocate(mach_task_self_, vm_address_t(UInt(bitPattern: list)), vm_size_t(Int(count) * MemoryLayout<thread_t>.stride))
        return Int(count)
    }
}
