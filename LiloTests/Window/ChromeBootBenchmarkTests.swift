import Darwin
import XCTest
@testable import Lilo

/// What the chrome costs from a new window to its first revealed frame, and the bridge traffic of the seconds after.
/// Runs only with TEST_RUNNER_LILO_CHROME_BENCH_OUT, the JSON file it writes; one run per test process.
@MainActor
final class ChromeBootBenchmarkTests: XCTestCase {
    /// Counts and forwards every message of the handlers it wraps.
    private final class Recorder: BridgeHandler {
        let inner: any BridgeHandler
        let handledActions: Set<String>
        let onMessage: (BridgeMessage) -> Void
        init(_ inner: any BridgeHandler, onMessage: @escaping (BridgeMessage) -> Void) {
            self.inner = inner
            handledActions = inner.handledActions
            self.onMessage = onMessage
        }

        func handle(message: BridgeMessage) async -> Any? {
            onMessage(message)
            return await inner.handle(message: message)
        }
    }

    private struct Usage {
        var instructions: UInt64 = 0
        var cycles: UInt64 = 0
        var cpuNanoseconds: UInt64 = 0
        var footprint: UInt64 = 0

        init(_ pid: pid_t) {
            var info = rusage_info_v6()
            let status = withUnsafeMutablePointer(to: &info) { pointer in
                unsafe pointer.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) { unsafe proc_pid_rusage(pid, RUSAGE_INFO_V6, $0) }
            }
            guard status == 0 else { return }
            var timebase = mach_timebase_info_data_t()
            mach_timebase_info(&timebase)
            instructions = info.ri_instructions
            cycles = info.ri_cycles
            cpuNanoseconds = (info.ri_user_time + info.ri_system_time) * UInt64(timebase.numer) / UInt64(timebase.denom)
            footprint = info.ri_phys_footprint
        }

        var json: [String: Any] {
            ["instructions": instructions, "cycles": cycles, "cpuNs": cpuNanoseconds, "footprint": footprint]
        }
    }

    func testChromeBootToFirstRevealedFrame() async throws {
        guard let out = ProcessInfo.processInfo.environment["LILO_CHROME_BENCH_OUT"], !out.isEmpty else {
            throw XCTSkip("set TEST_RUNNER_LILO_CHROME_BENCH_OUT to run")
        }
        let browser = try await TemporaryBrowserContext()
        defer { browser.tearDown() }
        let context = browser.context
        let profileId = try XCTUnwrap(context.profileManager).createProfile(name: "P").id
        let space = try XCTUnwrap(context.spaceManager).createSpace(name: "S", profileId: profileId)

        let pid = getpid()
        let start = Usage(pid)
        let startTime = DispatchTime.now().uptimeNanoseconds
        var end: Usage?
        var endTime: UInt64 = 0
        var revealedAt: UInt64 = 0
        var messages: [[String: Any]] = []

        let controller = MainWindowController(context: context)
        let window = try XCTUnwrap(controller.window)
        window.setContentSize(NSSize(width: 1280, height: 800))
        controller.setupBridgeEarly()
        controller.setupBridgeLate()
        var wrapped: [ObjectIdentifier: Recorder] = [:]
        for handler in controller.bridgeRouter.handlers.values where wrapped[ObjectIdentifier(handler as AnyObject)] == nil {
            let recorder = Recorder(handler) { message in
                let now = DispatchTime.now().uptimeNanoseconds
                if message.action == "chromeVisualReady", end == nil {
                    end = Usage(pid)
                    endTime = now
                    revealedAt = now
                }
                var entry: [String: Any] = ["action": message.action, "ms": Double(now - startTime) / 1e6]
                if message.action == "registerInteractiveZones" { entry["zones"] = message.payload["zones"] }
                if message.action == "reportChromeError" { entry["error"] = message.payload }
                messages.append(entry)
            }
            wrapped[ObjectIdentifier(handler as AnyObject)] = recorder
            controller.bridgeRouter.register(handler: recorder)
        }
        window.orderFrontRegardless()
        controller.loadChromeUI()
        controller.setupViews()
        context.windows.add(controller)
        controller.switchToSpace(space.id)
        let ready = await pollUntil { controller.didReceiveChromeReady }
        XCTAssertTrue(ready)
        controller.sendInitialState()
        let revealed = await pollUntil { end != nil }
        XCTAssertTrue(revealed)
        _ = await pollUntil(timeout: 3) { false }

        let delta = { (a: Usage, b: Usage) -> [String: Any] in
            ["instructions": b.instructions - a.instructions, "cycles": b.cycles - a.cycles,
             "cpuNs": b.cpuNanoseconds - a.cpuNanoseconds, "footprintDelta": Int64(b.footprint) - Int64(a.footprint),
             "footprint": b.footprint]
        }
        let result: [String: Any] = [
            "wallMs": Double(endTime - startTime) / 1e6,
            "app": delta(start, end ?? Usage(pid)),
            "messages": messages.map { entry in
                var entry = entry
                if let ms = entry["ms"] as? Double { entry["afterRevealMs"] = ms - Double(revealedAt - startTime) / 1e6 }
                return entry
            },
        ]
        try JSONSerialization.data(withJSONObject: result, options: [.prettyPrinted, .sortedKeys]).write(to: URL(fileURLWithPath: out))
        window.orderOut(nil)
    }
}
