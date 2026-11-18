import Foundation
import OSLog
import QuartzCore
import StitchC

/// `defaults write ~/Library/Preferences/<bundle id> ChromeFrameTrace -bool YES` (the path form: the bare domain can land in an
/// old container's preferences the app does not read), read at launch: logs the chrome's late frames, those after a gesture
/// begins or a Space switches, those carrying wheels (with their deltas) and display link starts, to the chrome-frames
/// category and ChromeFrameTrace.log in the caches.
@MainActor
final class ChromeFrameTrace {
    static let isEnabled = UserDefaults.standard.bool(forKey: "ChromeFrameTrace")

    private static let logger = Logger(liloCategory: "chrome-frames")
    private let file: FileHandle? = {
        guard let caches = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first else { return nil }
        let folder = caches.appendingPathComponent(Bundle.main.bundleIdentifier ?? "Lilo", isDirectory: true)
        let url = folder.appendingPathComponent("ChromeFrameTrace.log")
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        if !FileManager.default.fileExists(atPath: url.path) { FileManager.default.createFile(atPath: url.path, contents: nil) }
        let handle = try? FileHandle(forWritingTo: url)
        _ = try? handle?.seekToEnd()
        return handle
    }()

    /// The target time of the last presented frame, while the link has run since it; nil after an idle gap.
    private var lastPresented: CFTimeInterval?
    /// When the display link was made or resumed, until its first callback.
    private var linkStart: UInt64?
    /// What the next presented frame follows: a gesture's beginning or a Space switch.
    private var mark: String?
    private var phase = "none"
    private var inputNs: UInt64 = 0
    private var hostNs: UInt64 = 0
    private var hostCalls = 0
    /// The wheels since the last presented frame and their deltas, in device pixels as the page gets them.
    private var wheels: [String] = []
    /// The bridge events of those host messages, with each message's size.
    private var events: [String] = []
    /// Ticks since the last presented frame that presented nothing: the page had no change, or no surface was free.
    private var emptyTicks = 0

    /// The time of each step of a piece of work, in microseconds, for the mark it leaves.
    @MainActor struct Laps {
        private var last = StitchScriptPage.now
        private(set) var text = ""

        mutating func lap(_ name: String) {
            let now = StitchScriptPage.now
            text += " \(name) \((now - last) / 1000)"
            last = now
        }
    }

    func linkStarted() {
        linkStart = StitchScriptPage.now
    }

    func linkStopped() {
        lastPresented = nil
        linkStart = nil
        emptyTicks = 0
    }

    func wheel(_ phase: StitchWheelPhase, dx: Float, dy: Float) {
        let name = [STITCH_WHEEL_PHASE_BEGAN: "began", STITCH_WHEEL_PHASE_CHANGED: "changed", STITCH_WHEEL_PHASE_ENDED: "ended",
                    STITCH_WHEEL_PHASE_MOMENTUM_BEGAN: "momentum began", STITCH_WHEEL_PHASE_MOMENTUM_CHANGED: "momentum",
                    STITCH_WHEEL_PHASE_MOMENTUM_ENDED: "momentum ended"][phase] ?? "other"
        if phase == STITCH_WHEEL_PHASE_BEGAN, self.phase != "began" { mark = "gesture began" }
        self.phase = name
        wheels.append(dy == 0 ? "\(dx)" : "\(dx),\(dy)")
    }

    func marks(_ event: String) { mark = event }

    func input(since start: UInt64) { inputNs += StitchScriptPage.now - start }

    func hostEvents(_ names: [String], bytes: Int) { events.append("\(names.joined(separator: "+")) \(bytes) B") }

    func hostMessage(since start: UInt64) {
        hostNs += StitchScriptPage.now - start
        hostCalls += 1
    }

    /// After a tick: `start` when its callback began, `drawn` when the draw returned.
    /// `copied`: the bytes the host layers copied into their surfaces, nil on a single surface.
    func tick(_ link: CADisplayLink, start: UInt64, drawn: UInt64, presented: Bool, page: StitchPage?, copied: Int?) {
        let end = StitchScriptPage.now
        let period = link.targetTimestamp - link.timestamp
        let callbackLate = Double(start) / 1e9 - link.timestamp
        var first: String?
        if let linkStart {
            first = "display link started, first callback \(ms(start - linkStart)) ms after"
            self.linkStart = nil
        }
        defer { if presented { lastPresented = link.targetTimestamp; mark = nil; inputNs = 0; hostNs = 0; hostCalls = 0; events = []; wheels = []; emptyTicks = 0 } }
        guard presented else { emptyTicks += 1; return }
        let interval = lastPresented.map { link.targetTimestamp - $0 }
        let late = interval.map { $0 > period * 1.5 } ?? false
        guard late || mark != nil || first != nil || !wheels.isEmpty else { return }
        var stats = StitchStats()
        stats.size = UInt32(MemoryLayout<StitchStats>.stride)
        if let page { _ = unsafe stitch_page_stats(page, &stats) }
        var line = "frame interval \(interval.map { ms($0) } ?? "-") ms, period \(ms(period)) ms"
        line += ", \(emptyTicks) empty ticks before, callback \(ms(callbackLate)) ms after its vsync"
        line += ", input \(ms(inputNs)) host messages \(hostCalls) in \(ms(hostNs)) draw \(ms(drawn - start)) drain \(ms(end - drawn)) ms"
        line += " (style \(stats.draw_style_us) layout \(stats.draw_layout_us) paint \(stats.draw_paint_us) render \(stats.draw_render_us) us"
        line += ", restyled \(stats.elements_restyled), damaged \(stats.damaged_pixels / 1000)k px"
        line += ", layers \(stats.layers) bands \(stats.layer_bands_drawn) refusal \(stats.layer_refusal)"
        line += copied.map { ", host layers copied \($0 / 1024) KB)" } ?? ")"
        line += ", phase \(phase)"
        if !wheels.isEmpty { line += ", wheels \(wheels.count) dx \(wheels.joined(separator: " "))" }
        if !events.isEmpty { line += ", host events \(events.joined(separator: ", "))" }
        if let mark { line += ", after \(mark)" }
        if let first { line += ", \(first)" }
        Self.logger.log("\(line, privacy: .public)")
        file?.write(Data("\(Date().timeIntervalSince1970) \(line)\n".utf8))
    }

    private func ms(_ ns: UInt64) -> String { "\((Double(ns) / 1e4).rounded() / 100)" }
    private func ms(_ seconds: Double) -> String { "\((seconds * 1e5).rounded() / 100)" }
}
