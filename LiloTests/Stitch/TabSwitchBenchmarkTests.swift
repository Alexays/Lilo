import AppKit
import Darwin
import IOSurface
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
            let n = Int(path.dropFirst(2)) ?? 0
            // `/lN` is a page whose whole viewport is a link opening tab N's page in a new tab.
            let html = path.hasPrefix("/l") ? "<body style='margin:0'><a href='/t\(n)' target=_blank style='display:block;height:100vh'>open</a>" : Self.page(n)
            return ("200 OK", ["Content-Type: text/html"], Data(html.utf8))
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

    /// Whether the stage composites tab `n`'s color (red `n`, green 20) at its center.
    private static func stacks(_ stage: CALayer, _ n: Int) -> Bool {
        composited(stage, CGPoint(x: stage.bounds.midX, y: stage.bounds.midY)).map { $0.red == n && $0.green == 20 } == true
    }

    /// The red and green of the topmost content covering `point` (in `layer`'s coordinates): a surface's pixel unless
    /// transparent, else a background color, as a solid-color page is presented.
    private static func composited(_ layer: CALayer, _ point: CGPoint) -> (red: Int, green: Int)? {
        guard !layer.isHidden, layer.opacity > 0, layer.bounds.contains(point) else { return nil }
        for sublayer in (layer.sublayers ?? []).reversed() {
            if let color = composited(sublayer, layer.convert(point, to: sublayer)) { return color }
        }
        if let surface = layer.contents as? IOSurface, surface.width > 0, surface.height > 0 {
            let bounds = layer.bounds
            let fromTop = layer.contentsAreFlipped() ? point.y - bounds.minY : bounds.maxY - point.y
            let x = min(Int((point.x - bounds.minX) / bounds.width * CGFloat(surface.width)), surface.width - 1)
            let y = min(Int(fromTop / bounds.height * CGFloat(surface.height)), surface.height - 1)
            unsafe surface.lock(options: .readOnly, seed: nil)
            defer { unsafe surface.unlock(options: .readOnly, seed: nil) }
            let pixel = unsafe surface.baseAddress.advanced(by: y * surface.bytesPerRow + x * 4).assumingMemoryBound(to: UInt8.self)
            if unsafe pixel[3] > 0 { return unsafe (Int(pixel[2]), Int(pixel[1])) }
        }
        if let srgb = CGColorSpace(name: CGColorSpace.sRGB),
           let components = layer.backgroundColor?.converted(to: srgb, intent: .defaultIntent, options: nil)?.components,
           components.count == 4, components[3] > 0 {
            return (Int((components[0] * 255).rounded()), Int((components[1] * 255).rounded()))
        }
        return nil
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
            if let stage = chrome.embedLayers?.stage.layer, Self.stacks(stage, n) {
                sample.stacked = ms(.now)
                break
            }
        }
        return sample
    }

    private func waitShown(_ controller: MainWindowController, _ id: UUID, _ n: Int) async {
        let shown = await pollUntil(timeout: 5) {
            controller.chromeView.embedLayers?.stage.layer.map { Self.stacks($0, n) } == true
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
            guard String(cString: name) == "Lilo Web Content" else { continue }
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

        // Background cost: every tab but one hidden, for thirty seconds, so its few wakeups are a count, not chance.
        let before = Self.helpers()
        try await Task.sleep(for: .seconds(30))
        let after = Self.helpers()
        report += String(format: "background %d helpers, %d tabs: footprint %.1f MB, cpu %.1f ms, wakeups %llu, energy %.2f mJ over 30 s\n",
                         after.count, tabCount, Double(after.footprint) / 1e6, Double(after.cpu - before.cpu) / 1e6,
                         after.wakeups - before.wakeups, Double(after.energy - before.energy) / 1e6)

        // Hidden past the trim: what a hidden page keeps is freed a minute after it went.
        try await Task.sleep(for: .seconds(42))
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
            return String(cString: name) == "Lilo Web Content"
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
                // The update's URL is the committed document's.
                if stages.live < 0, page.url.hasSuffix(path) { stages.live = ms(now) }
                if stages.frame < 0, stages.live >= 0, page.paint.first > start { stages.frame = ms(page.paint.first) }
            }
            if let stage = controller.chromeView.embedLayers?.stage.layer, Self.stacks(stage, n) {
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
            for session in StitchSessionRef.live { StitchSessionRef.end(session.identifier) }
            let ended = await pollUntil(timeout: 60) { StitchSessionRef.live.isEmpty }
            XCTAssertTrue(ended, "a session outlived its pages")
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

    /// One open in ms from the person's action: Lilo asks Stitch for the page, its navigation starts, its first frame is
    /// presented, that frame is stacked on screen; -1 when it never came.
    private struct OpenStages { var asked = -1.0, start = -1.0, frame = -1.0, shown = -1.0 }

    /// Polls tab `n`'s view until its frame is stacked on screen, from `start` on the uptime clock.
    private func timeOpen(_ controller: MainWindowController, n: Int, from start: UInt64, tab: () -> UUID?) async -> OpenStages {
        func ms(_ at: UInt64) -> Double { Double(Int64(bitPattern: at &- start)) / 1e6 }
        var stages = OpenStages()
        while ms(Self.uptime()) < 15_000 {
            if let id = tab(), let view = controller.tabManager.stitchTabs.view(for: id), let page = view.page, page.paint.start > start {
                if view.asked.start == page.paint.start { stages.asked = ms(view.asked.at) }
                stages.start = ms(page.paint.start)
                if page.paint.first > 0 { stages.frame = ms(page.paint.first) }
            }
            if let stage = controller.chromeView.embedLayers?.stage.layer, Self.stacks(stage, n) {
                stages.shown = ms(Self.uptime())
                break
            }
            try? await Task.sleep(for: .microseconds(250))
        }
        return stages
    }

    private func add(_ name: String, _ samples: [OpenStages]) {
        func median(_ key: KeyPath<OpenStages, Double>) -> String {
            let values = samples.map { $0[keyPath: key] }.filter { $0 >= 0 }.sorted()
            return values.isEmpty ? "     -" : String(format: "%7.1f", values[values.count / 2])
        }
        report += "\(name.padding(toLength: 40, withPad: " ", startingAt: 0)) n=\(samples.count)  asked \(median(\.asked))"
            + "  nav start \(median(\.start))  first frame \(median(\.frame))  on screen \(median(\.shown)) ms\n"
        flush()
    }

    /// A left click at `point` of the chrome view, as the window delivers it.
    private func click(_ controller: MainWindowController, at point: NSPoint) throws {
        let chrome = controller.chromeView
        let window = try XCTUnwrap(controller.window)
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            let event = try XCTUnwrap(NSEvent.mouseEvent(
                with: type, location: chrome.convert(point, to: nil), modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: type == .leftMouseDown ? 1 : 0
            ))
            if type == .leftMouseDown { chrome.mouseDown(with: event) } else { chrome.mouseUp(with: event) }
        }
    }

    /// The center of the chrome's element named `label`, in the chrome view's points, as an assistive app finds it.
    private func center(of label: String, in controller: MainWindowController) async -> NSPoint? {
        func find(_ element: Any) -> NSAccessibilityElement? {
            guard let element = element as? NSAccessibilityElement else { return nil }
            if element.accessibilityLabel() == label { return element }
            for child in element.accessibilityChildren() ?? [] { if let found = find(child) { return found } }
            return nil
        }
        let chrome = controller.chromeView
        var found: NSAccessibilityElement?
        _ = await pollUntil(timeout: 5) {
            found = (chrome.accessibilityChildren() ?? []).lazy.compactMap(find).first
            return found.map { !$0.accessibilityFrame().isEmpty } == true
        }
        guard let frame = found?.accessibilityFrame(), let window = controller.window, !frame.isEmpty else { return nil }
        return chrome.convert(window.convertPoint(fromScreen: NSPoint(x: frame.midX, y: frame.midY)), from: nil)
    }

    /// The helper's footprint as the site drawer reads it, beside what else the kernel tells of it.
    private func memoryProbe(_ view: StitchTabView?) -> String {
        guard let pid = view?.page?.helperPid, pid > 0 else { return "no helper pid" }
        var usage = rusage_info_v6()
        let status = withUnsafeMutablePointer(to: &usage) {
            unsafe $0.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) { unsafe proc_pid_rusage(Int32(pid), RUSAGE_INFO_V6, $0) }
        }
        let task = ProcessTaskInfoSampler.taskInfo(pid: pid)
        var name = [CChar](repeating: 0, count: 256)
        unsafe proc_name(Int32(pid), &name, UInt32(name.count))
        let child = Self.helperPids().contains(Int32(pid))
        return "helper \(pid) '\(String(cString: name))' child \(child): rusage \(status) footprint \(usage.ri_phys_footprint)"
            + " resident \(usage.ri_resident_size) lifetime max \(usage.ri_lifetime_max_phys_footprint), task resident \(task?.pti_resident_size ?? 0)"
            + " cpu \(task.map { ProcessTaskInfoSampler.cpuNanoseconds($0) / 1_000_000 } ?? 0) ms"
    }

    /// From the person's action to the page on screen: a click on a pinned tab without a page, in a profile with a live
    /// Stitch page and in one with none, a click on a link opening a new tab, and a launch restoring its active tab.
    func testOpenLatencyFromTheUsersAction() async throws {
        executionTimeAllowance = 600
        let out = try XCTUnwrap(ProcessInfo.processInfo.environment["LILO_TAB_SWITCH_BENCH"])
        let (controller, spaceId) = try await makeWindow()
        defer { controller.window?.orderOut(nil) }
        let tabs = controller.tabManager.stitchTabs
        let pinnedN = 50
        let pinned = try XCTUnwrap(controller.createTabStateFirst(url: url(pinnedN)))
        try controller.applyBrowserCommand(.setPinned(spaceId: spaceId, tabId: pinned.id, isPinned: true))
        await waitShown(controller, pinned.id, pinnedN)
        let other = try XCTUnwrap(controller.createTabStateFirst(url: url(51)))
        await waitShown(controller, other.id, 51)
        let point = await center(of: "T\(pinnedN)", in: controller)
        report += point == nil ? "pinned tab: not found in the chrome's accessibility tree, switched by its bridge message\n" : ""

        var warm: [OpenStages] = [], cold: [OpenStages] = [], link: [OpenStages] = []
        for round in 0..<7 {
            for coldRun in [false, true] {
                controller.activateTabStateFirst(id: other.id)
                await waitShown(controller, other.id, 51)
                if coldRun {
                    for id in controller.tabManager.allTabs.map(\.id) { tabs.forget(id) }
                    for session in StitchSessionRef.live { StitchSessionRef.end(session.identifier) }
                    let ended = await pollUntil(timeout: 60) { StitchSessionRef.live.isEmpty }
                    XCTAssertTrue(ended, "a session outlived its pages")
                } else {
                    tabs.forget(pinned.id)
                    // The session's spare helper starts once a page presented.
                    try await Task.sleep(for: .milliseconds(500))
                }
                let start = Self.uptime()
                if let point {
                    try click(controller, at: point)
                } else {
                    controller.receiveSidebarAction("switchTab", try XCTUnwrap(BridgeMessage(dictionary: ["action": "switchTab", "payload": ["id": pinned.id.uuidString]])).json)
                }
                let stages = await timeOpen(controller, n: pinnedN, from: start) { pinned.id }
                if coldRun { cold.append(stages) } else { warm.append(stages) }
                if round == 0, !coldRun { report += memoryProbe(tabs.view(for: pinned.id)) + "\n" }
            }

            // A link filling the page opens tab n's page in a new tab.
            let n = 60 + round
            let opener = try XCTUnwrap(controller.createTabStateFirst(url: URL(string: "http://127.0.0.1:\(server.port)/l\(n)")!))
            _ = await pollUntil { tabs.view(for: opener.id)?.page?.paint.first ?? 0 > 0 }
            try await Task.sleep(for: .milliseconds(500))
            let before = Set(controller.tabManager.openTabs.map(\.id))
            let content = controller.chromeView.convert(controller.contentContainerView.bounds, from: controller.contentContainerView)
            let start = Self.uptime()
            try click(controller, at: NSPoint(x: content.midX, y: content.midY))
            link.append(await timeOpen(controller, n: n, from: start) { controller.tabManager.openTabs.first { !before.contains($0.id) }?.id })
            for tab in controller.tabManager.openTabs where tab.id != pinned.id && tab.id != other.id {
                controller.closeTabStateFirst(id: tab.id, undoable: false, askingPage: false)
            }
        }
        add("pinned tab click, profile session live", warm)
        add("pinned tab click, profile's first page", cold)
        add("link opening a new tab", link)

        // Launch: a tab restored active without a page, the profile's first Stitch page.
        controller.activateTabStateFirst(id: other.id)
        await waitShown(controller, other.id, 51)
        for id in controller.tabManager.allTabs.map(\.id) { tabs.forget(id) }
        controller.window?.orderOut(nil)
        try await Task.sleep(for: .milliseconds(300))
        let context = browserContext.context
        let start = Self.uptime()
        let second = MainWindowController(context: context)
        let window = try XCTUnwrap(second.window)
        defer { window.orderOut(nil) }
        window.setFrame(NSRect(x: 0, y: 0, width: 1200, height: 800), display: false)
        second.setupBridgeEarly()
        second.setupBridgeLate()
        try second.chromeView.load(bootstrap: MainWindowController.buildBootstrapScript(
            sidebarWidth: second.sidebarExpandedWidth, windowBackgroundColor: "", tabLayout: second.shownTabLayout
        ))
        second.setupViews()
        context.windows.add(second)
        window.level = .statusBar
        window.orderFrontRegardless()
        second.switchToSpace(spaceId)
        let ready = await pollUntil { second.didReceiveChromeReady }
        XCTAssertTrue(ready)
        second.sendInitialState()
        let visual = Double(Self.uptime() - start) / 1e6
        let restored = await timeOpen(second, n: 51, from: start) { other.id }
        add("launch restoring the active tab", [restored])
        report += String(format: "  (its chrome ready %.1f ms after the window was made)\n", visual)
        try report.write(toFile: out, atomically: true, encoding: .utf8)
    }

    /// A launch restoring its active Stitch tab, the profile's first Stitch page, in ms from the window's creation: the
    /// chrome's first paint, the tab's view, its navigation start, first byte, load and frame on screen. Each round is a
    /// relaunch of the profile: its extensions restored anew, its WebKit cookies changed since the last import, its
    /// `LILO_BENCH_COOKIES` cookies, `LILO_BENCH_EXTENSIONS` extensions and ~8.7 MB of filter lists.
    func testLaunchRestoringTheActiveStitchTab() async throws {
        executionTimeAllowance = 600
        let env = ProcessInfo.processInfo.environment
        let out = try XCTUnwrap(env["LILO_TAB_SWITCH_BENCH"])
        let (setup, spaceId) = try await makeWindow()
        let context = browserContext.context
        let tabs = setup.tabManager.stitchTabs
        let profileId = try XCTUnwrap(setup.profileContext?.profileId)
        let space = try XCTUnwrap(context.spaceManager?.space(with: spaceId))
        let store = try XCTUnwrap(setup.tabManager.dataStore).backingStore.httpCookieStore
        for index in 0..<(Int(env["LILO_BENCH_COOKIES"] ?? "") ?? 2000) {
            await store.setCookie(try XCTUnwrap(HTTPCookie(properties: [
                .name: "c\(index)", .value: String(repeating: "v", count: 40), .domain: ".site\(index % 300).example.com", .path: "/",
                .expires: Date(timeIntervalSinceNow: 86_400), .secure: "TRUE",
            ])))
        }
        let cache = try XCTUnwrap(FilterListService.session.configuration.urlCache)
        let sources = FilterListService.sources(for: try XCTUnwrap(context.settingsStore).filterListSelection)
        let perList = 8_700_000 / max(sources.count, 1)
        for (index, source) in sources.enumerated() {
            var list = "[Adblock Plus 2.0]\n"
            var rule = 0
            while list.utf8.count < perList {
                list += "||tracker\(index)-\(rule).example.net^$third-party\n"
                rule += 1
            }
            let response = try XCTUnwrap(HTTPURLResponse(url: source, statusCode: 200, httpVersion: "HTTP/1.1", headerFields: nil))
            cache.storeCachedResponse(CachedURLResponse(response: response, data: Data(list.utf8)), for: URLRequest(url: source))
        }
        defer { cache.removeAllCachedResponses() }
        let registry = try XCTUnwrap(setup.tabManager.extensionRegistry)
        var folders: [URL] = []
        defer { folders.forEach { try? FileManager.default.removeItem(at: $0) } }
        for index in 0..<(Int(env["LILO_BENCH_EXTENSIONS"] ?? "") ?? 5) {
            let folder = FileManager.default.temporaryDirectory.appendingPathComponent("bench-extension-\(UUID().uuidString)")
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try """
            {"manifest_version": 3, "name": "Bench \(index)", "version": "1.0", "permissions": ["storage"],
             "host_permissions": ["<all_urls>"], "background": {"service_worker": "background.js"},
             "content_scripts": [{"matches": ["<all_urls>"], "js": ["content.js"]}]}
            """.write(to: folder.appendingPathComponent("manifest.json"), atomically: true, encoding: .utf8)
            try "chrome.storage.local.set({seen: Date.now()})".write(to: folder.appendingPathComponent("content.js"), atomically: true, encoding: .utf8)
            try "chrome.runtime.onInstalled.addListener(() => {})".write(to: folder.appendingPathComponent("background.js"), atomically: true, encoding: .utf8)
            try await registry.load(from: folder)
            folders.append(folder)
        }
        let n = 70
        let tab = try XCTUnwrap(setup.createTabStateFirst(url: url(n)))
        await waitShown(setup, tab.id, n)
        setup.window?.orderOut(nil)

        struct Launch { var newSession = false, visual = -1.0, view = -1.0, start = -1.0, firstByte = -1.0, load = -1.0, shown = -1.0 }
        var launches: [Launch] = []
        for _ in 0..<(Int(env["LILO_BENCH_ROUNDS"] ?? "") ?? 7) {
            // The last window's fallback activation (a second after its initial state) lands before the next launch.
            try await Task.sleep(for: .milliseconds(1500))
            for id in context.browserState.allTabIds() { tabs.forget(id) }
            for session in StitchSessionRef.live { StitchSessionRef.end(session.identifier) }
            // A session running extensions outlives its pages: the launch then finds it live.
            let ended = await pollUntil(timeout: 60) { StitchSessionRef.live.isEmpty }
            context.profileContexts.removeContext(for: profileId)
            // WebKit tabs changed cookies since the last import, as most launches find.
            await store.setCookie(try XCTUnwrap(HTTPCookie(properties: [.name: "w", .value: UUID().uuidString, .domain: "webkit.example.com", .path: "/"])))
            try await Task.sleep(for: .milliseconds(500))

            let start = Self.uptime()
            func ms(_ at: UInt64) -> Double { Double(Int64(bitPattern: at &- start)) / 1e6 }
            let controller = MainWindowController(context: context)
            let window = try XCTUnwrap(controller.window)
            defer { window.orderOut(nil) }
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
            try controller.restoreSpaceContext(space)
            controller.finishSessionRestore()
            var launch = Launch(newSession: ended)
            while ms(Self.uptime()) < 15_000 {
                let now = Self.uptime()
                if launch.visual < 0, controller.didChromeVisualReady { launch.visual = ms(now) }
                if let view = tabs.view(for: tab.id) {
                    if launch.view < 0 { launch.view = ms(now) }
                    if let paint = view.page?.paint, paint.start > start {
                        launch.start = ms(paint.start)
                        if paint.firstByte > 0 { launch.firstByte = ms(paint.firstByte) }
                        if paint.load > 0 { launch.load = ms(paint.load) }
                    }
                }
                if launch.shown < 0, let stage = controller.chromeView.embedLayers?.stage.layer, Self.stacks(stage, n) { launch.shown = ms(Self.uptime()) }
                if launch.shown >= 0, launch.load >= 0 { break }
                try? await Task.sleep(for: .microseconds(250))
            }
            launches.append(launch)
            await controller.profileContext?.extensions.restore()
        }
        // Extensions keep their session live: the next test ends every session and expects none.
        let extensions = try context.profileContexts.context(for: profileId).extensions
        for loaded in extensions.loadedExtensions { await extensions.unload(extensionId: loaded.id) }
        func median(_ key: KeyPath<Launch, Double>) -> String {
            let values = launches.map { $0[keyPath: key] }.filter { $0 >= 0 }.sorted()
            return values.isEmpty ? "     -" : String(format: "%7.1f", values[values.count / 2])
        }
        report += "launch restoring its active Stitch tab, n=\(launches.count) (median ms from the window's creation): chrome painted \(median(\.visual))"
            + "  view \(median(\.view))  nav start \(median(\.start))  first byte \(median(\.firstByte))  load \(median(\.load))  on screen \(median(\.shown))\n"
        for launch in launches {
            report += String(format: "  painted %7.1f  view %7.1f  start %7.1f  first byte %7.1f  load %7.1f  shown %7.1f%@\n",
                             launch.visual, launch.view, launch.start, launch.firstByte, launch.load, launch.shown,
                             launch.newSession ? "" : "  (session still live)")
        }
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
            if let stage = controller.chromeView.embedLayers?.stage.layer, Self.stacks(stage, 20) {
                sample.stacked = ms(.now)
                break
            }
        }
        return sample
    }
}
