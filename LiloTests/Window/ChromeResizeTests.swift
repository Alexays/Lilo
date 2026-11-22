import IOSurface
import Metal
import QuartzCore
import XCTest
@testable import Lilo

/// A window resized under the chrome: every committed transaction shows a frame of the window's size, drawn in the
/// resize callback; without one, the last frame's edges stretched over the new strip.
@MainActor
final class ChromeResizeTests: XCTestCase {
    private var cleanup: [() -> Void] = []

    override func tearDown() async throws {
        cleanup.reversed().forEach { $0() }
        cleanup = []
    }

    /// The chrome bundle filling a resizable window, shown and settled.
    private func shown() async throws -> (window: NSWindow, chrome: ChromeView) {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1000, height: 700), styleMask: [.titled, .resizable], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let content = try XCTUnwrap(window.contentView)
        let chrome = ChromeView(frame: content.bounds)
        chrome.autoresizingMask = [.width, .height]
        content.addSubview(chrome)
        cleanup.append {
            chrome.close()
            window.orderOut(nil)
        }
        try chrome.load(bootstrap: MainWindowController.buildBootstrapScript(sidebarWidth: 260, windowBackgroundColor: "", tabLayout: .default))
        window.orderFrontRegardless()
        let settled = await pollUntil { chrome.isShown && chrome.frames > 0 && !chrome.isLinkRunning && chrome.timer == nil }
        XCTAssertTrue(settled, "the chrome never settled")
        return (window, chrome)
    }

    /// The size in device pixels of what the layer shows: the part of its surface its contents rectangle selects.
    private static func shownSize(_ layer: CALayer) -> [Int] {
        guard let surface = layer.contents as? IOSurface else { return [0, 0] }
        return [Int((layer.contentsRect.width * CGFloat(surface.width)).rounded()), Int((layer.contentsRect.height * CGFloat(surface.height)).rounded())]
    }

    /// Instructions the process has retired: the steps run on the main thread alone.
    private static func instructions() -> UInt64 {
        var info = rusage_info_v6()
        _ = withUnsafeMutablePointer(to: &info) { pointer in
            unsafe pointer.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) { unsafe proc_pid_rusage(getpid(), RUSAGE_INFO_V6, $0) }
        }
        return info.ri_instructions
    }

    private static func pixelSize(_ layer: CALayer) -> [Int] {
        [Int((layer.bounds.width * layer.contentsScale).rounded(.up)), Int((layer.bounds.height * layer.contentsScale).rounded(.up))]
    }

    /// The layer as Core Animation composites it, rendered off screen: rows of BGRA pixels from the top left.
    private static func composite(_ source: CALayer) throws -> (width: Int, pixels: [UInt32]) {
        let size = pixelSize(source)
        let device = try XCTUnwrap(MTLCreateSystemDefaultDevice())
        let queue = try XCTUnwrap(device.makeCommandQueue())
        let descriptor = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .bgra8Unorm, width: size[0], height: size[1], mipmapped: false)
        descriptor.usage = [.renderTarget, .shaderRead]
        descriptor.storageMode = device.hasUnifiedMemory ? .shared : .managed
        let texture = try XCTUnwrap(device.makeTexture(descriptor: descriptor))
        let layer = CALayer()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        layer.anchorPoint = .zero
        layer.bounds = CGRect(x: 0, y: 0, width: size[0], height: size[1])
        layer.position = .zero
        layer.contents = source.contents
        layer.contentsRect = source.contentsRect
        layer.contentsCenter = source.contentsCenter
        layer.contentsGravity = source.contentsGravity
        layer.contentsScale = 1
        layer.isGeometryFlipped = source.contentsAreFlipped()
        CATransaction.commit()
        let renderer = CARenderer(mtlTexture: texture, options: [kCARendererMetalCommandQueue as String: queue])
        renderer.layer = layer
        renderer.bounds = layer.bounds
        // The renderer sees the layer from the next commit on.
        CATransaction.flush()
        renderer.beginFrame(atTime: CACurrentMediaTime(), timeStamp: nil)
        renderer.addUpdate(renderer.bounds)
        renderer.render()
        renderer.endFrame()
        let wait = try XCTUnwrap(queue.makeCommandBuffer())
        if texture.storageMode == .managed, let blit = wait.makeBlitCommandEncoder() {
            blit.synchronize(resource: texture)
            blit.endEncoding()
        }
        wait.commit()
        wait.waitUntilCompleted()
        var pixels = [UInt32](repeating: 0, count: size[0] * size[1])
        // The texture's first row is the bottom of the layer.
        for y in 0..<size[1] {
            pixels.withUnsafeMutableBytes { bytes in
                guard let base = bytes.baseAddress else { return }
                unsafe texture.getBytes(
                    base + (size[1] - 1 - y) * size[0] * 4, bytesPerRow: size[0] * 4, from: MTLRegionMake2D(0, y, size[0], 1), mipmapLevel: 0
                )
            }
        }
        return (size[0], pixels)
    }

    /// The pixels of the top left `width` by `height` of a surface, as rows from the top.
    private static func pixels(_ surface: IOSurface, width: Int, height: Int) -> [UInt32] {
        surface.lock(options: .readOnly, seed: nil)
        defer { surface.unlock(options: .readOnly, seed: nil) }
        var pixels = [UInt32](repeating: 0, count: width * height)
        for y in 0..<height {
            let row = unsafe (surface.baseAddress + y * surface.bytesPerRow).assumingMemoryBound(to: UInt32.self)
            for x in 0..<width { pixels[y * width + x] = unsafe row[x] }
        }
        return pixels
    }

    /// Channel by channel within `tolerance`: compositing may round a premultiplied value.
    private static func near(_ a: UInt32, _ b: UInt32, _ tolerance: Int32 = 3) -> Bool {
        (0..<4).allSatisfy { abs(Int32((a >> ($0 * 8)) & 0xFF) - Int32((b >> ($0 * 8)) & 0xFF)) <= tolerance }
    }

    /// How many pixels of `width` by `height` from the top left differ between two images of the given row widths.
    private static func differences(_ a: [UInt32], _ aWidth: Int, _ b: [UInt32], _ bWidth: Int, width: Int, height: Int) -> Int {
        var count = 0
        for y in 0..<height { for x in 0..<width where !near(a[y * aWidth + x], b[y * bWidth + x]) { count += 1 } }
        return count
    }

    /// A live resize growing then shrinking the window, step by step as AppKit delivers it: every transaction the main
    /// run loop commits shows a frame of the layer's size, drawn before the step returns, into surfaces made once.
    func testLiveResizeCommitsAFrameOfEachSize() async throws {
        let (window, chrome) = try await shown()
        let layer = try XCTUnwrap(chrome.layer)
        var commits: [[Int]] = []
        let observer = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.beforeWaiting.rawValue | CFRunLoopActivity.exit.rawValue, true, 2_000_001) { _, _ in
            commits.append(Self.pixelSize(layer) + Self.shownSize(layer))
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
        defer { CFRunLoopRemoveObserver(CFRunLoopGetMain(), observer, .commonModes) }
        // AppKit starts a live resize only for the user's drag: the view hears it as it would.
        chrome.viewWillStartLiveResize()
        let extended = chrome.extendedFrames
        let start = window.frame.size
        var sizes: [NSSize] = (1...12).map { NSSize(width: start.width + 37 * Double($0), height: start.height + 19 * Double($0)) }
        sizes += sizes.reversed().dropFirst()
        var made: [IOSurface] = []
        var added = 0
        var costs: [UInt64] = []
        for (step, size) in sizes.enumerated() {
            // AppKit's next step waits for the window server to take the last frame, which a loaded machine delays.
            _ = await pollUntil(timeout: 1) { chrome.surfaces.contains { $0 !== layer.contents as? IOSurface && !$0.isInUse } }
            let frames = chrome.frames
            let before = Self.instructions()
            window.setFrame(NSRect(origin: .zero, size: size), display: true)
            costs.append(Self.instructions() - before)
            XCTAssertEqual(Self.shownSize(layer), Self.pixelSize(layer), "step \(step): no frame of \(size) when the resize returns")
            XCTAssertEqual(chrome.frames, frames + 1, "step \(step): one frame per step")
            if step == 0 { made = chrome.surfaces }
            XCTAssertTrue(made.allSatisfy { surface in chrome.surfaces.contains { $0 === surface } }, "step \(step): a surface was replaced")
            added += chrome.surfaces.count - made.count
            made = chrome.surfaces
            if step == 1 || step == sizes.count - 1, let surface = layer.contents as? IOSurface {
                let size = Self.pixelSize(layer)
                let (width, shown) = try Self.composite(layer)
                let drawn = Self.pixels(surface, width: size[0], height: size[1])
                XCTAssertEqual(Self.differences(shown, width, drawn, size[0], width: size[0], height: size[1]), 0, "step \(step): the composite is not the frame at 1:1")
            }
            // AppKit delivers a live resize's steps at the display's pace.
            try await Task.sleep(for: .seconds(1 / Double(window.screen?.maximumFramesPerSecond ?? 60)))
        }
        // The window server can hold three frames at once: one surface more, made once.
        XCTAssertLessThanOrEqual(added, 1, "surfaces made during the resize")
        // A step restyles, lays out and draws the whole chrome once: about 30 M instructions on an M-series Mac.
        XCTAssertLessThan(costs.sorted()[costs.count / 2], 60_000_000, "a resize step's median instruction count")
        chrome.viewDidEndLiveResize()
        try await Task.sleep(for: .milliseconds(10))
        XCTAssertEqual(chrome.extendedFrames, extended, "a resize step went without its frame")
        let mismatched = commits.filter { $0[0] != $0[2] || $0[1] != $0[3] }
        XCTAssertTrue(mismatched.isEmpty, "\(mismatched.count) of \(commits.count) commits show a frame of another size: \(mismatched.prefix(3))")
    }

    /// A frame that misses the resize callback: the last one stays at 1:1, its last column and row stretched over the
    /// new strips, so nothing but its own edge shows there; the frame of the new size replaces it.
    func testAMissedResizeFrameExtendsTheLastFramesEdges() async throws {
        let (window, chrome) = try await shown()
        let layer = try XCTUnwrap(chrome.layer)
        let before = Self.pixelSize(layer)
        let last = Self.pixels(try XCTUnwrap(layer.contents as? IOSurface), width: before[0], height: before[1])
        chrome.defersResizeFrames = true
        defer { chrome.defersResizeFrames = false }
        let extended = chrome.extendedFrames
        window.setFrame(NSRect(origin: .zero, size: NSSize(width: window.frame.width + 60, height: window.frame.height + 30)), display: true)
        XCTAssertEqual(chrome.extendedFrames, extended + 1)
        let size = Self.pixelSize(layer)
        let (width, shown) = try Self.composite(layer)
        XCTAssertEqual(Self.differences(shown, width, last, before[0], width: before[0], height: before[1]), 0, "the last frame moved or scaled")
        var strays = 0
        for y in 0..<size[1] {
            for x in 0..<size[0] where x >= before[0] || y >= before[1] {
                let edge = last[min(y, before[1] - 1) * before[0] + min(x, before[0] - 1)]
                if !Self.near(shown[y * width + x], edge) { strays += 1 }
            }
        }
        XCTAssertEqual(strays, 0, "pixels of the new strips that are not the last frame's edge")
        let replaced = await pollUntil { Self.shownSize(layer) == Self.pixelSize(layer) && layer.contentsGravity == .topLeft }
        XCTAssertTrue(replaced, "the frame of the new size never came")

        // Shrinking: the last frame cut at 1:1, neither squeezed nor overflowing the view.
        let wide = Self.pixelSize(layer)
        let full = Self.pixels(try XCTUnwrap(layer.contents as? IOSurface), width: wide[0], height: wide[1])
        window.setFrame(NSRect(origin: .zero, size: NSSize(width: window.frame.width - 90, height: window.frame.height - 45)), display: true)
        XCTAssertEqual(chrome.extendedFrames, extended + 2)
        let narrow = Self.pixelSize(layer)
        XCTAssertEqual(Self.shownSize(layer), narrow, "the shown part is not the view's size")
        let (cutWidth, cut) = try Self.composite(layer)
        XCTAssertEqual(Self.differences(cut, cutWidth, full, wide[0], width: narrow[0], height: narrow[1]), 0, "the last frame moved or scaled")
    }
}
