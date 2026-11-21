import AppKit
import IOSurface
import OSLog
import StitchC

private let logger = Logger(liloCategory: "stitch")

/// The network of a profile's Stitch tabs: one session per website data store, made with its first tab and destroyed
/// with its last, so a profile that never opens one pays nothing. Its pages run in sandboxed `stitch-helper` processes;
/// it runs only when its descriptor is readable or at the deadline its pump gives.
@MainActor
final class StitchSessionRef {
    let handle: StitchSession
    private var source: DispatchSourceRead?
    private var timer: DispatchSourceTimer?
    /// The views of its pages, told after each pump.
    private let tabs = NSHashTable<StitchTabView>.weakObjects()
    private static var sessions: [String: Weak] = [:]

    private struct Weak { weak var session: StitchSessionRef? }

    /// The helper programs ship beside the app's executable.
    static var helperPath: String {
        Bundle.main.executableURL?.deletingLastPathComponent().appendingPathComponent("stitch-helper").path ?? ""
    }

    /// Whether this build can run Stitch tabs: a library with hosted pages, and the helper beside the app.
    static var isAvailable: Bool {
        StitchContextRef.isUsable && stitch_features() & UInt64(STITCH_FEATURE_HOSTED) != 0
            && FileManager.default.isExecutableFile(atPath: helperPath)
    }

    /// The session of the store `identifier`: on disk under `directory` for a persistent store, nil for a private one.
    static func shared(identifier: String, directory: URL?) throws -> StitchSessionRef {
        if let session = sessions[identifier]?.session { return session }
        let session = try StitchSessionRef(directory: directory)
        sessions[identifier] = Weak(session: session)
        return session
    }

    private init(directory: URL?) throws {
        guard Self.isAvailable else { throw StitchError(status: STITCH_ERROR_UNSUPPORTED, message: "no hosted Stitch in this build") }
        let helper = Self.helperPath, profile = directory?.path ?? ""
        var handle: StitchSession = 0
        let status = helper.withCString { helperText in
            profile.withCString { profileText in
                // Lilo's content blocker gives the session its lists: no filter image of the engine's own.
                var options = unsafe StitchSessionOptions(
                    size: UInt32(MemoryLayout<StitchSessionOptions>.stride),
                    helper: StitchText(text: helperText, length: helper.utf8.count),
                    profile: StitchText(text: profileText, length: profile.utf8.count),
                    policy: nil, policy_user: nil,
                    flags: UInt32(STITCH_SESSION_REMOTE) | UInt32(STITCH_SESSION_NO_FILTERS),
                    external_schemes: StitchText(), hsts_preload: StitchText()
                )
                return unsafe stitch_session_create(&options, &handle)
            }
        }
        try StitchError.check(status)
        self.handle = handle
        var fd: Int32 = -1
        try StitchError.check(unsafe stitch_session_fd(handle, &fd))
        let source = DispatchSource.makeReadSource(fileDescriptor: fd, queue: .main)
        source.setEventHandler { [weak self] in MainActor.assumeIsolated { self?.pump() } }
        source.resume()
        self.source = source
    }

    isolated deinit {
        source?.cancel()
        timer?.cancel()
        let status = stitch_session_destroy(handle)
        if status != STITCH_OK { logger.error("stitch session destroy: status \(status.rawValue)") }
    }

    func add(_ tab: StitchTabView) { tabs.add(tab) }

    /// Runs the network and the helpers' replies, then lets each page take what came; arms the deadline the pump gives.
    func pump() {
        var at: UInt64 = 0
        let status = unsafe stitch_session_pump(handle, StitchScriptPage.now, &at)
        if status != STITCH_OK { logger.error("stitch session pump: status \(status.rawValue)") }
        for tab in tabs.allObjects { tab.sessionDidPump() }
        guard at != 0 else {
            timer?.cancel()
            timer = nil
            return
        }
        if timer == nil {
            let timer = DispatchSource.makeTimerSource(queue: .main)
            timer.setEventHandler { [weak self] in MainActor.assumeIsolated { self?.pump() } }
            timer.resume()
            self.timer = timer
        }
        timer?.schedule(deadline: DispatchTime(uptimeNanoseconds: max(at, StitchScriptPage.now)), leeway: .milliseconds(2))
    }
}

/// A web page in a helper of a session: the subset of the page calls a hosted page answers, and its navigation.
@MainActor
final class StitchHostedPage {
    let handle: StitchPage
    /// Destroying the session destroys its pages: it lives as long as they do.
    let session: StitchSessionRef

    init(session: StitchSessionRef, url: String, width: Int, height: Int, scale: CGFloat) throws {
        self.session = session
        var viewport = Self.viewport(width: width, height: height, scale: scale)
        var handle: StitchPage = 0
        try StitchError.check(unsafe stitch_page_load_hosted(session.handle, url, url.utf8.count, &viewport, &handle))
        self.handle = handle
    }

    /// Navigation `index` of the opener's last take, opened as a new page with the asking document's request and sandbox.
    init(opening index: Int, of opener: StitchHostedPage, width: Int, height: Int, scale: CGFloat) throws {
        session = opener.session
        var viewport = Self.viewport(width: width, height: height, scale: scale)
        var handle: StitchPage = 0
        try StitchError.check(unsafe stitch_page_open_hosted(opener.handle, index, &viewport, &handle))
        self.handle = handle
    }

    isolated deinit {
        let status = stitch_page_destroy(handle)
        if status != STITCH_OK { logger.error("stitch hosted page destroy: status \(status.rawValue)") }
    }

    private static func viewport(width: Int, height: Int, scale: CGFloat) -> StitchViewport {
        StitchViewport(
            size: UInt32(MemoryLayout<StitchViewport>.stride), width: UInt32(max(width, 1)), height: UInt32(max(height, 1)),
            scale: Float(scale), inset_top: 0, inset_right: 0, inset_bottom: 0, inset_left: 0
        )
    }

    private static func string(_ text: UnsafePointer<CChar>?, _ length: Int) -> String {
        guard let text = unsafe text else { return "" }
        return unsafe String(bytes: UnsafeRawBufferPointer(start: text, count: length), encoding: .utf8) ?? ""
    }

    func resize(width: Int, height: Int, scale: CGFloat) throws {
        var viewport = Self.viewport(width: width, height: height, scale: scale)
        try StitchError.check(unsafe stitch_page_resize(handle, &viewport))
    }

    func deviceSize() throws -> (width: Int, height: Int) {
        var (width, height): (UInt32, UInt32) = (0, 0)
        try StitchError.check(unsafe stitch_page_device_size(handle, &width, &height))
        return (Int(width), Int(height))
    }

    func setLifecycle(_ state: StitchLifecycle) throws { try StitchError.check(stitch_page_set_lifecycle(handle, state, StitchScriptPage.now)) }
    func setColorScheme(dark: Bool) throws { try StitchError.check(stitch_page_set_color_scheme(handle, dark ? 1 : 0)) }
    func setReducedMotion(_ reduce: Bool) throws { try StitchError.check(stitch_page_set_reduced_motion(handle, reduce ? 1 : 0)) }
    func setContrast(more: Bool) throws { try StitchError.check(stitch_page_set_contrast(handle, more ? 1 : 0)) }
    func setLowPower(_ on: Bool) throws { try StitchError.check(stitch_page_set_low_power(handle, on ? 1 : 0)) }
    func reload() throws { try StitchError.check(stitch_page_reload(handle)) }
    func stop() throws { try StitchError.check(stitch_page_stop(handle)) }

    /// The page's own zoom in percent, 0 to follow its site's.
    func setZoom(percent: Int) throws { try StitchError.check(stitch_page_set_zoom(handle, UInt32(percent))) }

    /// False past either end of the history.
    func go(_ delta: Int32) throws -> Bool {
        let status = stitch_page_go(handle, delta)
        if status == STITCH_ERROR_NOT_FOUND { return false }
        try StitchError.check(status)
        return true
    }

    func wake() throws -> StitchWake {
        var wake = StitchWake()
        wake.size = UInt32(MemoryLayout<StitchWake>.stride)
        try StitchError.check(unsafe stitch_page_wake(handle, &wake))
        return wake
    }

    /// A STITCH_HOSTED_* state.
    func state() throws -> UInt32 {
        var state: UInt32 = 0
        try StitchError.check(unsafe stitch_page_state(handle, &state))
        return state
    }

    func url() throws -> String {
        var (text, length): (UnsafePointer<CChar>?, Int) = (nil, 0)
        try StitchError.check(unsafe stitch_page_url(handle, &text, &length))
        return unsafe Self.string(text, length)
    }

    func title() throws -> String {
        var (text, length): (UnsafePointer<CChar>?, Int) = (nil, 0)
        try StitchError.check(unsafe stitch_page_title(handle, &text, &length))
        return unsafe Self.string(text, length)
    }

    /// Why the helper stopped, or why the last navigation failed; empty once one commits.
    func failure() throws -> String {
        var (text, length): (UnsafePointer<CChar>?, Int) = (nil, 0)
        try StitchError.check(unsafe stitch_page_failure(handle, &text, &length))
        return unsafe Self.string(text, length)
    }

    /// The current entry, the number of entries, and whether a navigation is in flight.
    func history() throws -> (index: Int, count: Int, navigating: Bool) {
        var (index, count, navigating): (Int, Int, Int32) = (0, 0, 0)
        try StitchError.check(unsafe stitch_page_history(handle, &index, &count, &navigating))
        return (index, count, navigating != 0)
    }

    func pointerTitle() throws -> String {
        var title = unsafe StitchText()
        try StitchError.check(unsafe stitch_page_pointer_title(handle, &title))
        return unsafe Self.string(title.text, title.length)
    }

    func editState() throws -> StitchEditState {
        var state = StitchEditState()
        state.size = UInt32(MemoryLayout<StitchEditState>.stride)
        try StitchError.check(unsafe stitch_page_edit_state(handle, &state))
        return state
    }

    func input(_ input: StitchScriptPage.Input) throws { try StitchScriptPage.input(input, to: handle) }

    func takeNavigations() throws -> [StitchScriptPage.Navigation] {
        var (navigations, count): (UnsafePointer<StitchNavigation>?, Int) = (nil, 0)
        try StitchError.check(unsafe stitch_page_take_navigations(handle, &navigations, &count))
        guard let navigations = unsafe navigations, count > 0 else { return [] }
        return unsafe UnsafeBufferPointer(start: navigations, count: count).map { navigation in
            unsafe StitchScriptPage.Navigation(
                url: Self.string(navigation.url.text, navigation.url.length), kind: navigation.kind, isUser: navigation.user != 0,
                target: Self.string(navigation.target.text, navigation.target.length)
            )
        }
    }

    /// Draws the frame shown at `time` into the top left of `surface`, drawn `age` presenting draws ago (0: unknown); nil
    /// when nothing changed. The helper's frame is copied in on the engine's threads.
    func draw(into surface: IOSurface, age: UInt32, time: UInt64) throws -> StitchRect? {
        let size = try deviceSize()
        guard surface.width >= size.width, surface.height >= size.height else {
            throw StitchError(status: STITCH_ERROR_TARGET, message: "surface \(surface.width)x\(surface.height), page \(size.width)x\(size.height)")
        }
        let locked = unsafe surface.lock(options: [], seed: nil)
        guard locked == kIOReturnSuccess else { throw StitchError(status: STITCH_ERROR_TARGET, message: "IOSurfaceLock \(locked)") }
        defer { unsafe surface.unlock(options: [], seed: nil) }
        var target = unsafe StitchTarget(
            size: UInt32(MemoryLayout<StitchTarget>.stride), width: UInt32(size.width), height: UInt32(size.height),
            format: STITCH_FORMAT_BGRA8, pixels: surface.baseAddress.assumingMemoryBound(to: UInt8.self), stride: surface.bytesPerRow, age: age
        )
        try StitchError.check(unsafe stitch_page_draw_deferred(handle, time, &target))
        var (damage, count) = (StitchRect(), 0)
        try StitchError.check(unsafe stitch_page_finish_draw(handle, &damage, 1, &count))
        guard count > 0 else { return nil }
        return count == 1 ? damage : StitchRect(x: 0, y: 0, width: UInt32(size.width), height: UInt32(size.height))
    }
}
