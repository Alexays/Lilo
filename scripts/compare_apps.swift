// Compares builds of Lilo from outside, on made-up data folders with the same tabs. NOTES.md, "Rust and Swift apps compared", says how.
// swift -O scripts/compare_apps.swift rust=PATH.app swift=PATH.app [--passes N=5] [--switches N=20] [--settle SECONDS=30] [--idle SECONDS=60]
import AppKit
import Network
import ScreenCaptureKit

setvbuf(stdout, nil, _IOLBF, 0)
let tabCount = 20
var apps: [(name: String, url: URL)] = []
var options = ["passes": 5, "switches": 20, "settle": 30, "idle": 60]
var words = CommandLine.arguments.dropFirst()
while let word = words.popFirst() {
    if word.hasPrefix("--"), options[String(word.dropFirst(2))] != nil, let value = words.popFirst().flatMap(Int.init), value > 0 {
        options[String(word.dropFirst(2))] = value
    } else if let split = word.firstIndex(of: "="), !word.hasPrefix("--") {
        apps.append((String(word[..<split]), URL(fileURLWithPath: String(word[word.index(after: split)...])).resolvingSymlinksInPath()))
    } else {
        print("unknown argument: \(word)")
        exit(2)
    }
}
guard !apps.isEmpty, Set(apps.map(\.name)).count == apps.count else {
    print("usage: swift -O scripts/compare_apps.swift rust=PATH.app swift=PATH.app [--passes N] [--switches N] [--settle S] [--idle S]")
    exit(2)
}

let files = FileManager.default
let work = files.temporaryDirectory.resolvingSymlinksInPath().appendingPathComponent("lilo-compare-\(getpid())")
var running: NSRunningApplication?

func finish(_ code: Int32, _ message: String? = nil) -> Never {
    if let message { FileHandle.standardError.write(Data((message + "\n").utf8)) }
    if let running {
        let left = tree(running.processIdentifier)
        running.forceTerminate()
        left.forEach { kill($0, SIGKILL) }
    }
    try? files.removeItem(at: work)
    exit(code)
}

/// Runs the main loop until `done`, or `seconds` have passed.
@discardableResult func wait(_ seconds: Double, until done: () -> Bool = { false }) -> Bool {
    let end = Date(timeIntervalSinceNow: seconds)
    while !done() {
        guard Date() < end else { return false }
        RunLoop.main.run(until: min(end, Date(timeIntervalSinceNow: 0.005)))
    }
    return true
}

// The installed Lilo holds the user's profile, and a link opened for a bundle id already running would reach that copy.
for app in apps {
    guard let id = Bundle(url: app.url)?.bundleIdentifier else { finish(1, "\(app.url.path) is not an app") }
    if app.url.path.contains("/Applications/") || ["fr.arouillard.lilo", "fr.arouillard.lilo.nightly"].contains(id) {
        finish(1, "\(app.name): \(id) at \(app.url.path) may be the installed Lilo; give a build with its own bundle id")
    }
    if !NSRunningApplication.runningApplications(withBundleIdentifier: id).isEmpty { finish(1, "\(id) is running: quit it first") }
}
guard CGPreflightScreenCaptureAccess() else { finish(1, "Allow Screen Recording for the app that runs this script.") }
let session = CGSessionCopyCurrentDictionary() as? [String: Any] ?? [:]
guard session["CGSSessionScreenIsLocked"] == nil else { finish(1, "The screen is locked.") }

var timebase = mach_timebase_info_data_t()
mach_timebase_info(&timebase)
func milliseconds(_ ticks: UInt64) -> Double { Double(ticks) * Double(timebase.numer) / Double(timebase.denom) / 1e6 }

// Pages: each fills its tab with a color of its own, so a frame says which page it shows.

typealias Color = (r: Int, g: Int, b: Int)
let backdropColor: Color = (255, 0, 255)
let levels = [60, 130, 200]
let colors: [Color] = (0..<27).filter { $0 % 13 != 0 }.prefix(tabCount).map { (levels[$0 / 9], levels[$0 / 3 % 3], levels[$0 % 3]) }

/// The loaded pages: each keeps a request open that is never answered.
var held: [ObjectIdentifier: Int] = [:]
func hold(_ page: Int, _ connection: NWConnection) {
    DispatchQueue.main.async { held[ObjectIdentifier(connection)] = page }
    connection.receive(minimumIncompleteLength: 1, maximumLength: 1) { _, _, _, _ in
        connection.cancel()
        DispatchQueue.main.async { held[ObjectIdentifier(connection)] = nil }
    }
}

let loopback = NWParameters.tcp
loopback.requiredInterfaceType = .loopback
let server = try NWListener(using: loopback)
server.newConnectionHandler = { connection in
    connection.start(queue: .global())
    connection.receive(minimumIncompleteLength: 1, maximumLength: 65536) { data, _, _, _ in
        let path = String(decoding: data ?? Data(), as: UTF8.self).split(separator: " ").dropFirst().first ?? "/"
        if path.hasPrefix("/held/"), let page = Int(path.dropFirst(6)) { return hold(page, connection) }
        var status = "404 Not Found", body = ""
        if let page = Int(path.dropFirst()), colors.indices.contains(page) {
            let text = String(repeating: "<p>Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor.</p>", count: 200)
            let color = colors[page]
            status = "200 OK"
            body = "<!doctype html><meta charset=utf-8><title>Page \(page)</title><style>body{margin:0;background:rgb(\(color.r),\(color.g),\(color.b))}main{padding:100vh 2em 2em}</style><h1>Page \(page)</h1><main>\(text)</main><script>onload=()=>fetch('/held/\(page)').catch(()=>{})</script>"
        }
        let head = "HTTP/1.1 \(status)\r\nContent-Type: text/html\r\nContent-Length: \(body.utf8.count)\r\nConnection: close\r\n\r\n"
        connection.send(content: Data((head + body).utf8), completion: .contentProcessed { _ in connection.cancel() })
    }
}
server.start(queue: .global())
guard wait(5, until: { server.port.map { $0 != 0 } ?? false }), let port = server.port else { finish(1, "the page server did not start") }
// A site per page, as in use: an engine may keep the pages of one site in one process.
func address(_ page: Int) -> URL { URL(string: "http://page\(page).localhost:\(port)/\(page)")! }

// Screen: a backdrop under the app, and every frame the display shows, reduced to what covers it.

NSApplication.shared.setActivationPolicy(.accessory)
let screen = NSScreen.screens[0]
let area = screen.visibleFrame
func sRGB(_ color: Color) -> NSColor { NSColor(srgbRed: Double(color.r) / 255, green: Double(color.g) / 255, blue: Double(color.b) / 255, alpha: 1) }
let backdrop = NSWindow(contentRect: area, styleMask: .borderless, backing: .buffered, defer: false)
backdrop.backgroundColor = sRGB(backdropColor)
backdrop.collectionBehavior = [.canJoinAllSpaces, .stationary]

struct Frame { var shown: Double, backdrop: Double, page: Int?, share: Double }

final class Observer: NSObject, SCStreamOutput, SCStreamDelegate {
    private let lock = NSLock()
    private var frames: [Frame] = []
    private var stream: SCStream?

    func start() {
        var failure: String?, started = false
        Task {
            do {
                let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
                guard let display = content.displays.first(where: { $0.displayID == CGMainDisplayID() }) else { throw CocoaError(.featureUnsupported) }
                let shape = SCStreamConfiguration()
                shape.sourceRect = CGRect(x: area.minX, y: screen.frame.maxY - area.maxY, width: area.width, height: area.height)
                (shape.width, shape.height) = (Int(area.width / 4), Int(area.height / 4))
                shape.minimumFrameInterval = CMTime(value: 1, timescale: CMTimeScale(screen.maximumFramesPerSecond))
                shape.pixelFormat = kCVPixelFormatType_32BGRA
                shape.colorSpaceName = CGColorSpace.sRGB
                shape.showsCursor = false
                shape.queueDepth = 8
                let made = SCStream(filter: SCContentFilter(display: display, excludingWindows: []), configuration: shape, delegate: self)
                try made.addStreamOutput(self, type: .screen, sampleHandlerQueue: DispatchQueue(label: "frames", qos: .userInteractive))
                try await made.startCapture()
                stream = made
            } catch { failure = "\(error)" }
            started = true
        }
        wait(15) { started }
        if !started || failure != nil { finish(1, "the screen cannot be recorded: \(failure ?? "timed out")") }
    }

    func stop() {
        var stopped = false
        Task { try? await stream?.stopCapture(); stopped = true }
        wait(5) { stopped }
        stream = nil
        lock.withLock { frames = [] }
    }

    func stream(_ stream: SCStream, didOutputSampleBuffer sample: CMSampleBuffer, of type: SCStreamOutputType) {
        guard let info = (CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]])?.first,
              info[.status] as? Int == SCFrameStatus.complete.rawValue, let shown = info[.displayTime] as? UInt64,
              let pixels = sample.imageBuffer else { return }
        CVPixelBufferLockBaseAddress(pixels, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(pixels, .readOnly) }
        let (width, height) = (CVPixelBufferGetWidth(pixels), CVPixelBufferGetHeight(pixels))
        let row = CVPixelBufferGetBytesPerRow(pixels)
        let bytes = CVPixelBufferGetBaseAddress(pixels)!.assumingMemoryBound(to: UInt8.self)
        // Red, green and blue on 5 bits each.
        var counts = [Int](repeating: 0, count: 1 << 15)
        for y in 0..<height {
            for x in 0..<width {
                let at = y * row + x * 4
                counts[Int(bytes[at + 2] >> 3) << 10 | Int(bytes[at + 1] >> 3) << 5 | Int(bytes[at] >> 3)] += 1
            }
        }
        func share(_ color: Color) -> Double {
            func near(_ value: Int) -> ClosedRange<Int> { max(0, value - 10) >> 3...min(255, value + 10) >> 3 }
            var count = 0
            for r in near(color.r) { for g in near(color.g) { for b in near(color.b) { count += counts[r << 10 | g << 5 | b] } } }
            return Double(count) / Double(width * height)
        }
        let shares = colors.map(share), best = shares.indices.max { shares[$0] < shares[$1] }!
        let frame = Frame(shown: milliseconds(shown), backdrop: share(backdropColor), page: shares[best] > 0.15 ? best : nil, share: shares[best])
        lock.withLock { frames.append(frame) }
    }

    func stream(_ stream: SCStream, didStopWithError error: Error) { FileHandle.standardError.write(Data("screen recording stopped: \(error)\n".utf8)) }

    /// The first frame displayed after `start` that `matches`, once there is one.
    func first(after start: Double, within seconds: Double, _ matches: (Frame) -> Bool) -> Frame? {
        var found: Frame?
        wait(seconds) {
            found = lock.withLock { frames.first { $0.shown > start && matches($0) } }
            return found != nil
        }
        return found
    }

    var last: Frame? { lock.withLock { frames.last } }
}
let observer = Observer()
func now() -> Double { milliseconds(mach_absolute_time()) }

// Processes: an app's own, their children, and the XPC services macOS runs for it, as WebKit's pages.

typealias Responsible = @convention(c) (pid_t) -> pid_t
let responsible = unsafeBitCast(dlsym(UnsafeMutableRawPointer(bitPattern: -2), "responsibility_get_pid_responsible_for_pid")!, to: Responsible.self)

func tree(_ root: pid_t) -> Set<pid_t> {
    var all = [pid_t](repeating: 0, count: Int(proc_listallpids(nil, 0)) + 100)
    let count = Int(proc_listallpids(&all, Int32(all.count * MemoryLayout<pid_t>.size)))
    var parents: [pid_t: pid_t] = [:]
    for pid in all.prefix(count) where pid > 0 {
        var info = proc_bsdshortinfo()
        let size = Int32(MemoryLayout<proc_bsdshortinfo>.size)
        if proc_pidinfo(pid, PROC_PIDT_SHORTBSDINFO, 0, &info, size) == size { parents[pid] = pid_t(info.pbsi_ppid) }
    }
    var found = Set(parents.keys.filter { $0 == root || responsible($0) == root })
    while true {
        let more = parents.filter { found.contains($0.value) && !found.contains($0.key) }.keys
        if more.isEmpty { return found }
        found.formUnion(more)
    }
}

/// Each process's CPU time (ms) and memory footprint (MB), the one Activity Monitor shows.
func usage(_ pids: Set<pid_t>) -> [pid_t: (cpu: Double, memory: Double)] {
    var all: [pid_t: (cpu: Double, memory: Double)] = [:]
    for pid in pids {
        var info = rusage_info_v4()
        let read = withUnsafeMutablePointer(to: &info) {
            $0.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) { proc_pid_rusage(pid, RUSAGE_INFO_V4, $0) }
        }
        if read == 0 {
            all[pid] = (milliseconds(info.ri_user_time + info.ri_system_time), Double(info.ri_phys_footprint) / 1_048_576)
        } else if kill(pid, 0) == 0 || errno == EPERM {
            finish(1, "process \(pid) of the app cannot be read: its totals would be short")
        }
    }
    return all
}

// Runs.

func copy(_ from: URL, _ to: URL) {
    try? files.removeItem(at: to)
    do { try files.copyItem(at: from, to: to) } catch { finish(1, "\(error)") }
}

let home = work.appendingPathComponent("run")

/// Opens `app` on the folder at `home`, and says when.
func launch(_ app: URL) -> Double {
    let configuration = NSWorkspace.OpenConfiguration()
    configuration.createsNewApplicationInstance = true
    configuration.addsToRecentItems = false
    configuration.promptsUserIfNeeded = false
    // The Swift app reads LILO_APP_SUPPORT_DIR, lilo-app LILO_PROFILE. The two homes move preferences and caches too.
    let support = home.appendingPathComponent("support").path
    configuration.environment = ["HOME": home.path, "CFFIXED_USER_HOME": home.path, "LILO_APP_SUPPORT_DIR": support, "LILO_PROFILE": support]
    var failure: Error?
    let start = now()
    NSWorkspace.shared.openApplication(at: app, configuration: configuration) { opened, error in
        DispatchQueue.main.async { (running, failure) = (opened, error) }
    }
    wait(60) { running != nil || failure != nil }
    if running == nil { finish(1, "\(app.path) did not open: \(failure.map { "\($0)" } ?? "timed out")") }
    return start
}

/// Opens a page as a link clicked in another app, and waits until it is on screen.
func open(_ page: Int, in app: URL) {
    let start = now()
    var reached: pid_t?, failure: Error?
    NSWorkspace.shared.open([address(page)], withApplicationAt: app, configuration: NSWorkspace.OpenConfiguration()) { opened, error in
        DispatchQueue.main.async { (reached, failure) = (opened?.processIdentifier ?? 0, error) }
    }
    wait(30) { reached != nil }
    guard failure == nil, reached == running?.processIdentifier else { finish(1, "the link did not reach the app under test: \(failure.map { "\($0)" } ?? "another copy took it")") }
    if observer.first(after: start, within: 30, { $0.page == page }) == nil { finish(1, "page \(page) did not show within 30 s") }
}

func quit() {
    guard let app = running else { return }
    let left = tree(app.processIdentifier)
    app.terminate()
    if !wait(15, until: { left.allSatisfy { kill($0, 0) != 0 } }) {
        print("  still running 15 s after quitting, killed: \(left.filter { kill($0, 0) == 0 }.count) processes")
        left.forEach { kill($0, SIGKILL) }
        wait(2)
    }
    running = nil
}

/// Shows the backdrop, starts recording it and says how much of it other windows leave visible.
@discardableResult func cover() -> Double {
    backdrop.orderFrontRegardless()
    observer.start()
    // The app that takes over from the one that quit may come forward late.
    for _ in 0..<10 where !wait(0.3, until: { observer.last.map { $0.backdrop > 0.97 } ?? false }) { backdrop.orderFrontRegardless() }
    let visible = observer.last?.backdrop ?? 0
    if visible < 0.7 { finish(1, "the backdrop is covered (\(Int(visible * 100)) % visible): close what stays above other windows") }
    if visible <= 0.97 { print("  something stays above other windows (backdrop \(Int(visible * 100)) % visible)") }
    return visible
}

func uncover() {
    observer.stop()
    backdrop.orderOut(nil)
}

func press(_ key: CGKeyCode, _ flags: CGEventFlags) -> Double {
    let events = [true, false].map { CGEvent(keyboardEventSource: nil, virtualKey: key, keyDown: $0)! }
    let start = now()
    for event in events {
        event.flags = flags
        event.postToPid(running!.processIdentifier)
    }
    return start
}

let canPress = CGPreflightPostEventAccess()
var results: [String: [String: [Double]]] = [:]
func record(_ app: String, _ metric: String, _ value: Double) { results[metric, default: [:]][app, default: []].append(value) }

func measure(_ app: (name: String, url: URL), pass: Int) {
    copy(work.appendingPathComponent(app.name), home)
    let visible = cover()
    let start = launch(app.url)
    guard let window = observer.first(after: start, within: 60, { $0.backdrop < visible - 0.08 }) else { finish(1, "\(app.name) showed no window within 60 s") }
    guard let page = observer.first(after: start, within: 60, { $0.page == tabCount - 1 }) else { finish(1, "\(app.name) did not show its page within 60 s") }
    record(app.name, "window", window.shown - start)
    record(app.name, "page", page.shown - start)
    print(String(format: "pass %d %@: window %.0f ms, page %.0f ms (over %.0f %% of the screen)", pass, app.name, window.shown - start, page.shown - start, page.share * 100))
    wait(3)
    for page in 0..<tabCount - 1 { open(page, in: app.url) }
    wait(2)
    if canPress {
        var shown = observer.last?.page, times: [Double] = []
        // The first two load the neighbor when it is not one of the pages just opened.
        for index in 0..<options["switches"]! + 2 {
            let pressed = press(index % 2 == 0 ? 124 : 123, [.maskCommand, .maskAlternate, .maskNumericPad, .maskSecondaryFn])
            guard let frame = observer.first(after: pressed, within: 10, { $0.page != nil && $0.page != shown }) else { finish(1, "\(app.name) did not switch tabs within 10 s") }
            if index > 1 { times.append(frame.shown - pressed) }
            shown = frame.page
            wait(0.4)
        }
        record(app.name, "switch", median(times))
        print(String(format: "  tab switch: median %.1f ms of %d (%.1f to %.1f)", median(times), times.count, times.min()!, times.max()!))
    }
    observer.stop()
    wait(Double(options["settle"]!))
    let loaded = Set(held.values).count
    let before = usage(tree(running!.processIdentifier)), from = now()
    let memory = before.values.reduce(0) { $0 + $1.memory }
    record(app.name, "memory", memory)
    record(app.name, "loaded", Double(loaded))
    record(app.name, "processes", Double(before.count))
    let front = { NSWorkspace.shared.frontmostApplication?.processIdentifier == running!.processIdentifier }
    let wasFront = front()
    wait(Double(options["idle"]!))
    let after = usage(tree(running!.processIdentifier)), elapsed = now() - from
    let cpu = after.reduce(0) { $0 + $1.value.cpu - (before[$1.key]?.cpu ?? 0) } / elapsed * 100
    record(app.name, "cpu", cpu)
    print(String(format: "  memory %.0f MB in %d processes with %d pages loaded, idle CPU %.3f %%%@", memory, before.count, loaded, cpu, wasFront && front() ? "" : " (NOT in front the whole time)"))
    quit()
    uncover()
}

func median(_ values: [Double]) -> Double {
    let sorted = values.sorted(), middle = sorted.count / 2
    return sorted.count % 2 == 1 ? sorted[middle] : (sorted[middle - 1] + sorted[middle]) / 2
}

signal(SIGINT, SIG_IGN)
let interrupt = DispatchSource.makeSignalSource(signal: SIGINT, queue: .main)
interrupt.setEventHandler { finish(130) }
interrupt.resume()
let awake = ProcessInfo.processInfo.beginActivity(options: [.idleDisplaySleepDisabled, .userInitiated], reason: "measuring")

var load = [0.0, 0, 0]
getloadavg(&load, 3)
print("\(ProcessInfo.processInfo.operatingSystemVersionString), \(screen.maximumFramesPerSecond) Hz, load \(String(format: "%.1f", load[0]))")
for app in apps {
    let info = Bundle(url: app.url)!.infoDictionary!
    print("\(app.name): \(info["CFBundleIdentifier"]!) \(info["CFBundleShortVersionString"] ?? "") at \(app.url.path)")
}
if !canPress { print("Tab switches are left out: they need Accessibility allowed for the app that runs this script, to press the keys.") }

// Each app makes its folder by the same steps, as two versions may keep it in two formats: a folder in use, no lists to
// download, and the preset that keeps 20 tabs awake. What it converts or caches at first is no part of a pass.
let settings = ["onboardingCompleted": "true", "whatsNewVersion": "9999.0.0", "sessionCleanShutdown": "true", "contentBlockerEnabled": "false",
                "lifecyclePreset": "conservative"]
let support = home.appendingPathComponent("support")
for app in apps {
    try? files.removeItem(at: home)
    try files.createDirectory(at: support, withIntermediateDirectories: true)
    // lilo-store's settings log: key and value lengths as little-endian u32, then both.
    var log = Data()
    for (key, value) in settings {
        for text in [key, value] { withUnsafeBytes(of: UInt32(text.utf8.count).littleEndian) { log.append(contentsOf: $0) } }
        log.append(Data((key + value).utf8))
    }
    try log.write(to: support.appendingPathComponent("settings.log"))
    // Kept in the folder, the key of its cookies stays out of the keychain.
    try Data(repeating: 42, count: 32).write(to: support.appendingPathComponent("stitch-cookie-key"))
    cover()
    _ = launch(app.url)
    wait(5)
    // A Lilo older than lilo-store keeps its settings in a database that its first launch creates.
    let database = support.appendingPathComponent("global.db").path
    if files.fileExists(atPath: database) {
        quit()
        let rows = settings.map { "INSERT OR REPLACE INTO settings(key, value) VALUES ('\($0)', '\($1)');" }.joined()
        let sqlite = try Process.run(URL(fileURLWithPath: "/usr/bin/sqlite3"), arguments: [database, rows])
        sqlite.waitUntilExit()
        guard sqlite.terminationStatus == 0 else { finish(1, "the settings of \(app.name) cannot be written") }
        backdrop.orderFrontRegardless()
        _ = launch(app.url)
        wait(5)
    }
    for page in 0..<tabCount { open(page, in: app.url) }
    wait(5)
    quit()
    uncover()
    copy(home, work.appendingPathComponent(app.name))
}
for pass in 1...options["passes"]! {
    // The order turns, so a drift of the machine reaches each app alike.
    for index in apps.indices { measure(apps[(index + pass - 1) % apps.count], pass: pass) }
}

let rows = [
    ("window", "start to first drawn window (ms)"), ("page", "start to first page shown (ms)"), ("switch", "tab switch to drawn (ms)"),
    ("memory", "memory, \(tabCount) loaded tabs (MB)"), ("loaded", "pages still loaded then"), ("processes", "processes, \(tabCount) loaded tabs"), ("cpu", "idle CPU over \(options["idle"]!) s (% of a core)")
]
func column(_ text: String, _ width: Int) -> String { text.padding(toLength: max(width, text.count), withPad: " ", startingAt: 0) }
print("\nMedian (lowest to highest) of \(options["passes"]!) passes\n" + column("", 36) + apps.map { column($0.name, 28) }.joined())
for (key, title) in rows {
    guard let row = results[key] else { continue }
    let digits = key == "cpu" ? 3 : key == "switch" ? 1 : 0
    func text(_ value: Double) -> String { String(format: "%.\(digits)f", value) }
    print(column(title, 36) + apps.map { app in column("\(text(median(row[app.name]!))) (\(text(row[app.name]!.min()!)) to \(text(row[app.name]!.max()!)))", 28) }.joined())
}
finish(0)
