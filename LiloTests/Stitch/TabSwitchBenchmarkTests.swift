import AppKit
import Darwin
import IOSurface
import StitchC
import XCTest
@testable import Lilo

/// `make tab-switch-bench`: times a switch to a Stitch tab until its frame is stacked on screen, for a live background
/// tab, one hidden past its trim, a discarded one and a launch restoring twenty, plus the helpers' memory and energy
/// while tabs sit in the background. Writes the report to the path in LILO_TAB_SWITCH_BENCH; skipped otherwise.
@MainActor
final class TabSwitchBenchmarkTests: XCTestCase {
    private var browserContext: TemporaryBrowserContext!
    private var server: TinyHTTPServer!
    private var report = ""

    /// Tab `n` paints its whole viewport in red `n`, under enough boxes and text to cost style, layout and paint.
    nonisolated private static func page(_ n: Int) -> String {
        let items = (0..<600).map { "<li style='display:flex;gap:4px'><b>Item \($0)</b><span>tab \(n) text \($0 * 7)</span></li>" }.joined()
        return "<title>T\(n)</title><body style='margin:0;background:rgb(\(n),20,40)'><ul style='margin:0;opacity:0.01'>\(items)</ul>"
    }

    override func setUp() async throws {
        try await super.setUp()
        guard ProcessInfo.processInfo.environment["LILO_TAB_SWITCH_BENCH"] != nil else { throw XCTSkip("Run by make tab-switch-bench") }
        browserContext = try await TemporaryBrowserContext()
        server = try await TinyHTTPServer { request in
            let path = request.split(separator: " ").dropFirst().first.map(String.init) ?? ""
            return ("200 OK", ["Content-Type: text/html"], Data(Self.page(Int(path.dropFirst(2)) ?? 0).utf8))
        }
    }

    override func tearDown() {
        browserContext?.tearDown()
        browserContext = nil
        server = nil
        super.tearDown()
    }

    private func url(_ n: Int) -> URL { URL(string: "http://127.0.0.1:\(server.port)/t\(n)")! }

    /// A window with its interface up, ordered front without taking focus.
    private func makeWindow() async throws -> (MainWindowController, UUID) {
        let context = browserContext.context
        context.settingsStore?.set("stitchWebTabs", value: "true")
        context.settingsStore?.didPromptDefaultBrowser = true
        let profileId = try XCTUnwrap(context.profileManager).createProfile(name: "P").id
        let space = try XCTUnwrap(context.spaceManager).createSpace(name: "S", profileId: profileId)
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
        controller.switchToSpace(space.id)
        let ready = await pollUntil { controller.didReceiveChromeReady }
        XCTAssertTrue(ready)
        controller.sendInitialState()
        window.level = .statusBar
        window.orderFrontRegardless()
        let revealed = await pollUntil { controller.didChromeVisualReady && controller.chromeView.isShown }
        XCTAssertTrue(revealed)
        return (controller, space.id)
    }

    /// Whether the surface's top left pixel is tab `n`'s red.
    private static func shows(_ surface: IOSurface?, _ n: Int) -> Bool {
        guard let surface else { return false }
        unsafe surface.lock(options: .readOnly, seed: nil)
        defer { unsafe surface.unlock(options: .readOnly, seed: nil) }
        let row = unsafe surface.baseAddress.advanced(by: 8 * surface.bytesPerRow).assumingMemoryBound(to: UInt8.self)
        return unsafe row[8 * 4 + 2] == UInt8(n) && row[8 * 4 + 1] == 20
    }

    /// Whether a surface stacked under `layer` shows tab `n`.
    private static func stacks(_ layer: CALayer, _ n: Int) -> Bool {
        (layer.contents as? IOSurface).map { shows($0, n) } == true || (layer.sublayers ?? []).contains { stacks($0, n) }
    }

    /// One switch in milliseconds: the synchronous Swift call, then the tab's frame stacked on screen.
    private struct Sample { var swift: Double; var stacked: Double }

    /// Runs `switching`, then polls until the chrome stacks a surface showing tab `n`.
    private func timeSwitch(_ controller: MainWindowController, to id: UUID, n: Int, _ switching: () -> Void) async -> Sample {
        let start = ContinuousClock.now
        func ms(_ instant: ContinuousClock.Instant) -> Double {
            let d = instant - start
            return Double(d.components.seconds) * 1000 + Double(d.components.attoseconds) / 1e15
        }
        switching()
        var sample = Sample(swift: ms(.now), stacked: -1)
        let chrome = controller.chromeView
        while ms(.now) < 5_000 {
            try? await Task.sleep(for: .microseconds(250))
            if let stage = chrome.embedLayers?.stage, Self.stacks(stage, n) {
                sample.stacked = ms(.now)
                break
            }
        }
        return sample
    }

    private func waitShown(_ controller: MainWindowController, _ id: UUID, _ n: Int) async {
        let shown = await pollUntil(timeout: 5) {
            controller.chromeView.embedLayers.map { Self.stacks($0.stage, n) } == true
        }
        XCTAssertTrue(shown, "tab \(n) never showed")
    }

    private func add(_ name: String, _ samples: [Sample]) {
        func median(_ values: [Double]) -> Double { values.sorted()[values.count / 2] }
        let line = String(format: "%-28@ n=%2d swift %7.2f  on screen %7.2f  max %7.2f ms (median)", name as NSString, samples.count,
                          median(samples.map(\.swift)), median(samples.map(\.stacked)), samples.map(\.stacked).max() ?? 0)
        report += line + "\n"
        flush()
        for sample in samples where sample.stacked < 0 { report += "  \(name): a switch never stacked its frame\n" }
    }

    private func flush() {
        if let out = ProcessInfo.processInfo.environment["LILO_TAB_SWITCH_BENCH"] { try? report.write(toFile: out, atomically: true, encoding: .utf8) }
    }

    /// The helpers this process started: their footprint, CPU time, wakeups and energy.
    private static func helpers() -> (count: Int, footprint: UInt64, cpu: UInt64, wakeups: UInt64, energy: UInt64) {
        var pids = [pid_t](repeating: 0, count: 256)
        let count = pids.withUnsafeMutableBufferPointer { unsafe proc_listchildpids(getpid(), $0.baseAddress, Int32($0.count * MemoryLayout<pid_t>.size)) }
        var total: (count: Int, footprint: UInt64, cpu: UInt64, wakeups: UInt64, energy: UInt64) = (0, 0, 0, 0, 0)
        for pid in pids.prefix(Int(max(count, 0))) {
            var name = [CChar](repeating: 0, count: 256)
            unsafe proc_name(pid, &name, UInt32(name.count))
            guard String(cString: name).hasPrefix("stitch-helper") else { continue }
            var info = rusage_info_v6()
            let ok = withUnsafeMutablePointer(to: &info) {
                unsafe $0.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) { unsafe proc_pid_rusage(pid, RUSAGE_INFO_V6, $0) }
            }
            guard ok == 0 else { continue }
            total.count += 1
            total.footprint += info.ri_phys_footprint
            total.cpu += info.ri_user_time + info.ri_system_time
            total.wakeups += info.ri_pkg_idle_wkups + info.ri_interrupt_wkups
            total.energy += info.ri_energy_nj
        }
        return total
    }

    func testTabSwitchLatency() async throws {
        executionTimeAllowance = 600
        let out = try XCTUnwrap(ProcessInfo.processInfo.environment["LILO_TAB_SWITCH_BENCH"])
        let (controller, spaceId) = try await makeWindow()
        defer { controller.window?.orderOut(nil) }
        let tabCount = 8
        var ids: [UUID] = []
        for n in 1...tabCount {
            let tab = try XCTUnwrap(controller.createTabStateFirst(url: url(n)))
            ids.append(tab.id)
            await waitShown(controller, tab.id, n)
        }

        // Live: each background tab hidden a moment ago.
        var live: [Sample] = []
        for round in 0..<3 {
            for n in 1...tabCount where !(round == 0 && n == tabCount) {
                live.append(await timeSwitch(controller, to: ids[n - 1], n: n) { controller.activateTabStateFirst(id: ids[n - 1]) })
                try await Task.sleep(for: .milliseconds(150))
            }
        }
        add("live background tab", live)

        // Background cost: every tab but one hidden, for ten seconds.
        let before = Self.helpers()
        try await Task.sleep(for: .seconds(10))
        let after = Self.helpers()
        report += String(format: "background %d helpers, %d tabs: footprint %.1f MB, cpu %.1f ms, wakeups %llu, energy %.2f mJ over 10 s\n",
                         after.count, tabCount, Double(after.footprint) / 1e6, Double(after.cpu - before.cpu) / 1e6,
                         after.wakeups - before.wakeups, Double(after.energy - before.energy) / 1e6)

        // Hidden past the trim: what a hidden page keeps is freed a minute after it went.
        try await Task.sleep(for: .seconds(62))
        report += String(format: "background after trim: footprint %.1f MB\n", Double(Self.helpers().footprint) / 1e6)
        var trimmed: [Sample] = []
        for n in 1..<tabCount {
            trimmed.append(await timeSwitch(controller, to: ids[n - 1], n: n) { controller.activateTabStateFirst(id: ids[n - 1]) })
        }
        add("hidden past trim", trimmed)

        // Discarded: the tab keeps its state but has no page.
        var discarded: [Sample] = []
        for n in 1..<tabCount {
            controller.activateTabStateFirst(id: ids[tabCount - 1])
            await waitShown(controller, ids[tabCount - 1], tabCount)
            controller.tabManager.stitchTabs.forget(ids[n - 1])
            discarded.append(await timeSwitch(controller, to: ids[n - 1], n: n) { controller.activateTabStateFirst(id: ids[n - 1]) })
        }
        add("discarded tab", discarded)

        // Launch: twenty tabs restored in their space, none with a page yet, the last one active.
        for n in (tabCount + 1)...20 { ids.append(try XCTUnwrap(controller.createTabStateFirst(url: url(n))).id) }
        await waitShown(controller, ids[19], 20)
        for id in ids { controller.tabManager.stitchTabs.forget(id) }
        controller.window?.orderOut(nil)
        let (second, _) = try await makeWindowShowing(spaceId)
        defer { second.window?.orderOut(nil) }
        try await Task.sleep(for: .seconds(1))
        report += String(format: "after launch, 20 tabs: %d helpers, footprint %.1f MB\n", Self.helpers().count, Double(Self.helpers().footprint) / 1e6)

        try report.write(toFile: out, atomically: true, encoding: .utf8)
    }

    /// One open or navigation in ms from the user's action, each stage -1 when it never came.
    private struct Stages {
        var call = -1.0, helper = -1.0, sent = -1.0, live = -1.0, frame = -1.0, shown = -1.0
    }

    nonisolated private static func uptime() -> UInt64 { clock_gettime_nsec_np(CLOCK_UPTIME_RAW) }

    private static func helperPids() -> Set<pid_t> {
        var pids = [pid_t](repeating: 0, count: 256)
        let count = pids.withUnsafeMutableBufferPointer { unsafe proc_listchildpids(getpid(), $0.baseAddress, Int32($0.count * MemoryLayout<pid_t>.size)) }
        return Set(pids.prefix(Int(max(count, 0))).filter { pid in
            var name = [CChar](repeating: 0, count: 256)
            unsafe proc_name(pid, &name, UInt32(name.count))
            return String(cString: name).hasPrefix("stitch-helper")
        })
    }

    /// Runs `action`, then polls the tab's stages until tab `n`'s frame is stacked on screen: a helper started, the
    /// navigation sent to the engine, its document live, its first frame drawn, that frame stacked.
    private func timeStages(_ controller: MainWindowController, n: Int, tab: () -> UUID?, _ action: () -> Void) async -> Stages {
        let pidsBefore = Self.helperPids()
        let start = Self.uptime()
        func ms(_ at: UInt64) -> Double { Double(at - start) / 1e6 }
        action()
        var stages = Stages(call: ms(Self.uptime()))
        let path = "/t\(n)"
        while ms(Self.uptime()) < 10_000 {
            let now = Self.uptime()
            if stages.helper < 0, !Self.helperPids().subtracting(pidsBefore).isEmpty { stages.helper = ms(now) }
            if let id = tab(), let view = controller.tabManager.stitchTabs.view(for: id), let page = view.page, view.url?.path == path {
                if stages.sent < 0 { stages.sent = ms(now) }
                if stages.live < 0, (try? page.state()) == UInt32(STITCH_HOSTED_LIVE.rawValue), (try? page.url())?.hasSuffix(path) == true {
                    stages.live = ms(now)
                }
                var timing = unsafe StitchPaintTiming()
                timing.size = UInt32(MemoryLayout<StitchPaintTiming>.stride)
                if stages.frame < 0, stages.live >= 0, unsafe stitch_page_paint_timing(page.handle, &timing) == STITCH_OK,
                   timing.first_paint_ns > start {
                    stages.frame = ms(timing.first_paint_ns)
                }
            }
            if let stage = controller.chromeView.embedLayers?.stage, Self.stacks(stage, n) {
                stages.shown = ms(Self.uptime())
                break
            }
            try? await Task.sleep(for: .microseconds(250))
        }
        return stages
    }

    private func add(_ name: String, _ samples: [Stages]) {
        func median(_ key: KeyPath<Stages, Double>) -> String {
            let values = samples.map { $0[keyPath: key] }.filter { $0 >= 0 }.sorted()
            return values.isEmpty ? "     -" : String(format: "%6.1f", values[values.count / 2])
        }
        report += "\(name.padding(toLength: 34, withPad: " ", startingAt: 0)) n=\(samples.count)  call \(median(\.call))  helper \(median(\.helper))"
            + "  sent \(median(\.sent))  live \(median(\.live))  frame \(median(\.frame))  shown \(median(\.shown)) ms\n"
        flush()
    }

    /// From the user's action to the page on screen, for a new tab in a profile with no Stitch page (its session made
    /// then), a new tab beside a live one, and a navigation in a live tab, interleaved; the profile holds
    /// `LILO_BENCH_COOKIES` cookies and the filter lists in `LILO_BENCH_LISTS` (a folder of easylist.txt, easyprivacy.txt).
    func testNavigationLatency() async throws {
        executionTimeAllowance = 600
        let env = ProcessInfo.processInfo.environment
        let out = try XCTUnwrap(env["LILO_TAB_SWITCH_BENCH"])
        let (controller, _) = try await makeWindow()
        defer { controller.window?.orderOut(nil) }
        let tabs = controller.tabManager.stitchTabs
        let store = try XCTUnwrap(controller.tabManager.dataStore).backingStore.httpCookieStore
        let cookieCount = Int(env["LILO_BENCH_COOKIES"] ?? "") ?? 2000
        for index in 0..<cookieCount {
            let cookie = try XCTUnwrap(HTTPCookie(properties: [
                .name: "c\(index)", .value: String(repeating: "v", count: 40), .domain: ".site\(index % 300).example.com", .path: "/",
                .expires: Date(timeIntervalSinceNow: 86_400), .secure: "TRUE",
            ]))
            await store.setCookie(cookie)
        }
        var cached: [URL] = []
        if let folder = env["LILO_BENCH_LISTS"], let cache = FilterListService.session.configuration.urlCache {
            for (name, url) in [("easylist.txt", "https://easylist.to/easylist/easylist.txt"),
                                ("easyprivacy.txt", "https://easylist.to/easylist/easyprivacy.txt")] {
                let data = try Data(contentsOf: URL(fileURLWithPath: folder).appendingPathComponent(name))
                let url = URL(string: url)!
                let response = HTTPURLResponse(url: url, statusCode: 200, httpVersion: "HTTP/1.1", headerFields: ["Cache-Control": "max-age=86400"])!
                cache.storeCachedResponse(CachedURLResponse(response: response, data: data), for: URLRequest(url: url))
                cached.append(url)
            }
        }
        defer { for url in cached { FilterListService.session.configuration.urlCache?.removeCachedResponse(for: URLRequest(url: url)) } }
        let lists = FilterListService.cachedListTexts(for: FilterListService.sources(for: try XCTUnwrap(controller.context.settingsStore).filterListSelection))
        report += "profile: \(cookieCount) cookies, \(lists.count) filter lists (\(lists.reduce(0) { $0 + $1.utf8.count } / 1000) kB)\n"

        var cold: [Stages] = [], warm: [Stages] = [], navigation: [Stages] = []
        var n = 30
        for _ in 0..<7 {
            for id in controller.tabManager.allTabs.map(\.id) { tabs.forget(id) }
            try await Task.sleep(for: .milliseconds(300))
            XCTAssertTrue(StitchSessionRef.live.isEmpty, "a session outlived its pages")
            n += 1
            var first: UUID?
            let url1 = url(n)
            cold.append(await timeStages(controller, n: n, tab: { first }) { first = controller.createTabStateFirst(url: url1)?.id })
            // The session's spare helper starts once its page presented: what a later open finds.
            try await Task.sleep(for: .milliseconds(500))
            n += 1
            var second: UUID?
            let url2 = url(n)
            warm.append(await timeStages(controller, n: n, tab: { second }) { second = controller.createTabStateFirst(url: url2)?.id })
            try await Task.sleep(for: .milliseconds(500))
            n += 1
            let url3 = url(n)
            navigation.append(await timeStages(controller, n: n, tab: { second }) { controller.tabManager.load(url3, inTab: second!) })
        }
        add("new tab, profile's first Stitch tab", cold)
        add("new tab beside a live one", warm)
        add("navigation in a live tab", navigation)
        try report.write(toFile: out, atomically: true, encoding: .utf8)
    }

    /// A second window opening `spaceId` as a launch restores it: timed from the space switch to its active tab's frame.
    private func makeWindowShowing(_ spaceId: UUID) async throws -> (MainWindowController, Sample) {
        let context = browserContext.context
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
        window.level = .statusBar
        window.orderFrontRegardless()
        var activeId: UUID?
        let sample = await timeSwitchLaunch(controller) {
            controller.switchToSpace(spaceId)
            activeId = controller.tabManager.activeTabId
        } id: { activeId }
        let ready = await pollUntil { controller.didReceiveChromeReady }
        XCTAssertTrue(ready)
        add("launch, 20 tabs", [sample])
        return (controller, sample)
    }

    private func timeSwitchLaunch(_ controller: MainWindowController, _ switching: () -> Void, id: () -> UUID?) async -> Sample {
        let start = ContinuousClock.now
        func ms(_ instant: ContinuousClock.Instant) -> Double {
            let d = instant - start
            return Double(d.components.seconds) * 1000 + Double(d.components.attoseconds) / 1e15
        }
        switching()
        var sample = Sample(swift: ms(.now), stacked: -1)
        var sentInitialState = false
        while ms(.now) < 30_000 {
            try? await Task.sleep(for: .microseconds(250))
            if !sentInitialState, controller.didReceiveChromeReady {
                controller.sendInitialState()
                sentInitialState = true
            }
            guard id() != nil else { continue }
            if let stage = controller.chromeView.embedLayers?.stage, Self.stacks(stage, 20) {
                sample.stacked = ms(.now)
                break
            }
        }
        return sample
    }
}
