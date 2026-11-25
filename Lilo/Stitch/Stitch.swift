import Foundation
import IOSurface
import OSLog
import StitchC

private let logger = Logger(liloCategory: "stitch")

/// A failed Stitch call: its status and the engine's message.
struct StitchError: Error, CustomStringConvertible {
    let status: StitchStatus
    let message: String

    var description: String { "stitch status \(status.rawValue): \(message)" }

    /// Throws the thread's last error when `status` is not STITCH_OK.
    static func check(_ status: StitchStatus) throws {
        guard status != STITCH_OK else { return }
        var text: UnsafePointer<CChar>?
        var length = 0
        let message = unsafe stitch_last_error(&text, &length) == STITCH_OK
            ? unsafe text.flatMap { unsafe String(bytes: UnsafeRawBufferPointer(start: $0, count: length), encoding: .utf8) } ?? ""
            : ""
        throw StitchError(status: status, message: message)
    }
}

/// The engine's shared state (fonts, style sheets, worker threads), created with the first page and destroyed with
/// the last. Every call on it and on its pages stays on the main thread, which creates it.
@MainActor
final class StitchContextRef {
    let handle: StitchContext
    /// A context that panicked refuses every call: the window's next page makes a new one.
    static weak var shared: StitchContextRef?

    /// A library of another ABI, or one whose panics abort the process instead of returning an error, is never used.
    static let isUsable: Bool = {
        let features = stitch_features()
        let needed = UInt64(STITCH_FEATURE_PANIC_UNWIND) | UInt64(STITCH_FEATURE_BGRA8)
        let usable = stitch_abi_version() == UInt32(STITCH_ABI_VERSION) && features & needed == needed
        if !usable { logger.error("stitch library unusable: abi \(stitch_abi_version()), features \(features)") }
        return usable
    }()

    /// "major.minor.patch" of the linked library.
    static var version: String {
        let version = stitch_version()
        return "\(version >> 16).\((version >> 8) & 0xFF).\(version & 0xFF)"
    }

    static func acquire() throws -> StitchContextRef {
        if let shared { return shared }
        guard isUsable else { throw StitchError(status: STITCH_ERROR_UNSUPPORTED, message: "stitch library unusable") }
        let context = try StitchContextRef()
        shared = context
        return context
    }

    private init() throws {
        let log: StitchLogFn = { _, level, message, length in
            guard let message = unsafe message else { return }
            let text = unsafe String(bytes: UnsafeRawBufferPointer(start: message, count: length), encoding: .utf8) ?? ""
            if level == STITCH_LOG_ERROR { logger.error("\(text, privacy: .private)") } else { logger.info("\(text, privacy: .private)") }
        }
        // JIT on: the entitlements grant com.apple.security.cs.allow-jit.
        var options = unsafe StitchContextOptions(size: UInt32(MemoryLayout<StitchContextOptions>.stride), log: log, user: nil, flags: 0)
        var handle: StitchContext = 0
        try StitchError.check(unsafe stitch_context_create_with(&options, &handle))
        self.handle = handle
        timeZoneObserver = NotificationCenter.default.addObserver(forName: .NSSystemTimeZoneDidChange, object: nil, queue: .main) { _ in
            MainActor.assumeIsolated { StitchContextRef.shared?.timeZoneChanged() }
        }
    }

    private var timeZoneObserver: (any NSObjectProtocol)?

    /// The pages see the system's new zone; the next page loads ask for it, as `TimeZone.current` then gives it.
    private func timeZoneChanged() {
        NSTimeZone.resetSystemTimeZone()
        let zone = TimeZone.current.identifier
        let status = zone.withCString { unsafe stitch_context_set_time_zone(handle, StitchText(text: $0, length: zone.utf8.count)) }
        if status != STITCH_OK { logger.error("stitch time zone \(zone, privacy: .public): status \(status.rawValue)") }
    }

    isolated deinit {
        if let timeZoneObserver { NotificationCenter.default.removeObserver(timeZoneObserver) }
        let status = stitch_context_destroy(handle)
        if status != STITCH_OK { logger.error("stitch context destroy: status \(status.rawValue)") }
    }
}

/// A scripted page whose loader is the host: it runs only when the host calls it, on the main thread.
@MainActor
final class StitchScriptPage {
    let handle: StitchPage
    /// Destroying the context destroys its pages: it lives as long as they do.
    private let context: StitchContextRef

    /// What the page posted to a channel, copied out of the engine's borrowed storage.
    struct Message {
        let channel: Int
        let json: Data
    }

    /// The most the page's V8 heap may hold: about seven times what a long session's interface peaks at, so that a
    /// runaway script stops long before V8's own limit or the pointer cage the process's pages share, which abort.
    static let heapLimit: UInt64 = 512 << 20

    /// The host's monotonic clock: mach absolute time, as DispatchTime and CADisplayLink count it.
    static var now: UInt64 { DispatchTime.now().uptimeNanoseconds }

    /// Loads `url` with the host as its loader: every request, the document's first, comes out of `takeRequests` and
    /// waits for its `respond`. `scripts` (name, source) run in order before the document's own, `channels` become
    /// `window.webkit.messageHandlers.<name>`, `waker` is called from any thread when V8 has work.
    init(url: String, scripts: [(name: String, source: String)], channels: [String], width: Int, height: Int, scale: CGFloat,
         waker: StitchWakeFn?, wakerUser: UnsafeMutableRawPointer?) throws {
        let context = try StitchContextRef.acquire()
        self.context = context
        // Strings live for the call only: the engine copies what it keeps.
        let language = Locale.preferredLanguages.first ?? "en-US"
        let texts = [url, language, TimeZone.current.identifier] + channels + scripts.flatMap { [$0.name, $0.source] }
        let cStrings = unsafe texts.map { unsafe strdup($0) }
        defer { for unsafe pointer in unsafe cStrings { unsafe free(pointer) } }
        let stitchTexts = unsafe zip(cStrings, texts).map { unsafe StitchText(text: $0, length: $1.utf8.count) }
        var viewport = Self.viewport(width: width, height: height, scale: scale)
        var handle: StitchPage = 0
        let status = stitchTexts.withUnsafeBufferPointer { all in
            guard let base = all.baseAddress else { return STITCH_ERROR_NULL }
            var options = unsafe StitchScriptOptions(
                size: UInt32(MemoryLayout<StitchScriptOptions>.stride), clock: STITCH_CLOCK_SYSTEM, unix_origin_ms: 0,
                languages: base + 1, language_count: 1, time_zone: all[2],
                channels: base + 3, channel_count: channels.count,
                scripts: base + 3 + channels.count, script_count: scripts.count,
                console: STITCH_CONSOLE_NONE, heap_limit: Self.heapLimit, waker: waker, waker_user: wakerUser
            )
            return unsafe stitch_page_load_script_url(context.handle, all[0].text, all[0].length, &options, &viewport, Self.now, &handle)
        }
        try StitchError.check(status)
        self.handle = handle
    }

    private static func viewport(width: Int, height: Int, scale: CGFloat) -> StitchViewport {
        StitchViewport(
            size: UInt32(MemoryLayout<StitchViewport>.stride), width: UInt32(max(width, 1)), height: UInt32(max(height, 1)),
            scale: Float(scale), inset_top: 0, inset_right: 0, inset_bottom: 0, inset_left: 0
        )
    }

    isolated deinit {
        let status = stitch_page_destroy(handle)
        if status != STITCH_OK { logger.error("stitch page destroy: status \(status.rawValue)") }
    }

    func startClock() throws { try StitchError.check(stitch_page_start_clock(handle, Self.now)) }

    func resize(width: Int, height: Int, scale: CGFloat) throws {
        var viewport = Self.viewport(width: width, height: height, scale: scale)
        try StitchError.check(unsafe stitch_page_resize(handle, &viewport))
    }

    /// The size in pixels of the targets the page draws into.
    func deviceSize() throws -> (width: Int, height: Int) {
        var (width, height): (UInt32, UInt32) = (0, 0)
        try StitchError.check(unsafe stitch_page_device_size(handle, &width, &height))
        return (Int(width), Int(height))
    }

    func setLifecycle(_ state: StitchLifecycle) throws { try StitchError.check(stitch_page_set_lifecycle(handle, state, Self.now)) }

    func setColorScheme(dark: Bool) throws { try StitchError.check(stitch_page_set_color_scheme(handle, dark ? 1 : 0)) }

    func setLowPower(_ on: Bool) throws { try StitchError.check(stitch_page_set_low_power(handle, on ? 1 : 0)) }

    func setReducedMotion(_ reduce: Bool) throws { try StitchError.check(stitch_page_set_reduced_motion(handle, reduce ? 1 : 0)) }

    func setContrast(more: Bool) throws { try StitchError.check(stitch_page_set_contrast(handle, more ? 1 : 0)) }

    /// The system's accent and selection colors, each 0xRRGGBBAA in sRGB.
    func setSystemColors(accent: UInt32, highlight: UInt32, inactiveHighlight: UInt32) throws {
        try StitchError.check(stitch_page_set_system_colors(handle, accent, highlight, inactiveHighlight))
    }

    /// The `title` under the pointer, empty for none.
    func pointerTitle() throws -> String {
        var title = unsafe StitchText()
        try StitchError.check(unsafe stitch_page_pointer_title(handle, &title))
        return unsafe title.text.map { unsafe String(bytes: UnsafeRawBufferPointer(start: $0, count: title.length), encoding: .utf8) ?? "" } ?? ""
    }

    /// What the Edit menu validates against: a selection, an editable focus, undo and redo.
    func editState() throws -> StitchEditState {
        var state = StitchEditState()
        state.size = UInt32(MemoryLayout<StitchEditState>.stride)
        try StitchError.check(unsafe stitch_page_edit_state(handle, &state))
        return state
    }

    /// Whether the page takes the point, in CSS pixels, or lets it through to what is under it.
    func takesPoint(x: Float, y: Float) throws -> Bool {
        var kind = STITCH_HIT_NONE
        try StitchError.check(unsafe stitch_page_hit_kind(handle, x, y, &kind))
        return kind == STITCH_HIT_CONTENT
    }

    /// The page's keyboard focus now; `changed` says whether it moved since the last take.
    func takeFocus() throws -> StitchFocus {
        var focus = StitchFocus()
        focus.size = UInt32(MemoryLayout<StitchFocus>.stride)
        try StitchError.check(unsafe stitch_page_take_focus(handle, &focus))
        return focus
    }

    /// When the page next needs the host: a frame, a task at a time, or nothing.
    func wake() throws -> StitchWake {
        var wake = StitchWake()
        wake.size = UInt32(MemoryLayout<StitchWake>.stride)
        try StitchError.check(unsafe stitch_page_wake(handle, &wake))
        return wake
    }

    func runTasks() throws { try StitchError.check(stitch_page_run_tasks(handle, Self.now)) }

    /// With `on`, the host composites the page's retained layers over the frame (`hostLayers`, `hostTiles`).
    func setHostLayers(_ on: Bool) throws { try StitchError.check(stitch_page_set_host_layers(handle, on ? 1 : 0)) }

    /// Lends the next draw `surfaces`, locked, in the frame's format, to draw the host layers' tiles into.
    func lendSurfaces(_ surfaces: [IOSurface]) throws {
        let targets = unsafe surfaces.map { surface in
            unsafe StitchTarget(
                size: UInt32(MemoryLayout<StitchTarget>.stride), width: UInt32(surface.width), height: UInt32(surface.height),
                format: STITCH_FORMAT_BGRA8, pixels: surface.baseAddress.assumingMemoryBound(to: UInt8.self), stride: surface.bytesPerRow, age: 0
            )
        }
        try targets.withUnsafeBufferPointer { try StitchError.check(unsafe stitch_page_lend_surfaces(handle, $0.baseAddress, $0.count)) }
    }

    /// Writes the host layers of the last draw into `layers`, as many as fit; returns how many there are.
    func hostLayers(into layers: inout [StitchHostLayer]) throws -> Int {
        var count = 0
        try layers.withUnsafeMutableBufferPointer { try StitchError.check(unsafe stitch_page_host_layers(handle, $0.baseAddress, $0.count, &count)) }
        return count
    }

    /// Writes the kept tiles of the host layer at `layer` into `tiles`, as many as fit; returns how many there are.
    func hostTiles(layer: Int, into tiles: inout [StitchHostTile]) throws -> Int {
        var count = 0
        try tiles.withUnsafeMutableBufferPointer { try StitchError.check(unsafe stitch_page_host_tiles(handle, layer, $0.baseAddress, $0.count, &count)) }
        return count
    }

    /// Shows `tab`, a hosted page, in the first `stitch-surface` element of the page named `name`.
    func embed(_ name: String, tab: StitchHostedPage) throws {
        try StitchError.check(unsafe stitch_page_embed(handle, name, name.utf8.count, tab.handle, Self.now))
    }

    /// Lets the element named `name` go: it shows no tab.
    func unembed(_ name: String) throws {
        try StitchError.check(unsafe stitch_page_unembed(handle, name, name.utf8.count, Self.now))
    }

    /// Gives the keys to the tab shown under `name`, or to the page itself for an empty name.
    func focusEmbedded(_ name: String) throws {
        try StitchError.check(unsafe stitch_page_focus_embedded(handle, name, name.utf8.count, Self.now))
    }

    /// Writes the tabs the host stacks over the last draw into `embeds`, as many as fit; returns how many there are.
    func embeds(into embeds: inout [StitchEmbed]) throws -> Int {
        var count = 0
        try embeds.withUnsafeMutableBufferPointer { try StitchError.check(unsafe stitch_page_embeds(handle, $0.baseAddress, $0.count, &count)) }
        return count
    }

    /// Draws the frame shown at `time` into the top left of `surface`, drawn `age` presenting draws ago (0: unknown).
    /// Nil when there is nothing to present; an empty damage when only the host layers changed and the surface caught up
    /// with the frame shown.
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
            format: STITCH_FORMAT_BGRA8, pixels: surface.baseAddress.assumingMemoryBound(to: UInt8.self),
            stride: surface.bytesPerRow, age: age
        )
        var (damage, count) = (StitchRect(), 0)
        try StitchError.check(unsafe stitch_page_draw(handle, time, &target, &damage, 1, &count))
        guard count > 0 else { return nil }
        // Over the capacity of one: the whole target.
        return count == 1 ? damage : StitchRect(x: 0, y: 0, width: UInt32(size.width), height: UInt32(size.height))
    }

    /// Draws the page whole, its host layers composed in, into the top left of `surface` at `scale`, outside the frames shown.
    func capture(into surface: IOSurface, scale: CGFloat) throws {
        let locked = unsafe surface.lock(options: [], seed: nil)
        guard locked == kIOReturnSuccess else { throw StitchError(status: STITCH_ERROR_TARGET, message: "IOSurfaceLock \(locked)") }
        defer { unsafe surface.unlock(options: [], seed: nil) }
        var target = unsafe StitchTarget(
            size: UInt32(MemoryLayout<StitchTarget>.stride), width: UInt32(surface.width), height: UInt32(surface.height),
            format: STITCH_FORMAT_BGRA8, pixels: surface.baseAddress.assumingMemoryBound(to: UInt8.self), stride: surface.bytesPerRow, age: 0
        )
        try StitchError.check(unsafe stitch_page_capture(handle, &target, Float(scale)))
    }

    /// A user event as the DOM sees it: positions in CSS pixels from the viewport's top left, wheel deltas in device
    /// pixels, `key` and `code` for key events.
    struct Input {
        var kind: StitchInputKind
        var x: Float = 0
        var y: Float = 0
        var dx: Float = 0
        var dy: Float = 0
        /// A wheel's place in the user's gesture.
        var wheelPhase = STITCH_WHEEL_PHASE_UNKNOWN
        var button: UInt32 = 0
        var clickCount: UInt32 = 0
        var buttons: UInt32 = 0
        var modifiers: UInt32 = 0
        var isRepeat = false
        var timestamp: UInt64
        var key = ""
        var code = ""
        /// Made by the host, not the user: it grants no user activation.
        var isHost = false
        /// A key down's editor commands from the system's key bindings, as Chrome names them, joined by ','.
        var commands = ""
    }

    func input(_ input: Input, swipingIn view: AnyObject? = nil) throws { try Self.input(input, to: handle, swipingIn: view) }

    /// Sends `input` to `page`, in this process or hosted. A hosted page's trackpad wheels shown in `view`, an NSView, may
    /// swipe through its history.
    static func input(_ input: Input, to page: StitchPage, swipingIn view: AnyObject? = nil) throws {
        let status = input.key.withCString { key in
            input.code.withCString { code in input.commands.withCString { commands in
                var event = unsafe StitchInputEvent(
                    size: UInt32(MemoryLayout<StitchInputEvent>.stride), kind: input.kind, x: input.x, y: input.y,
                    dx: input.dx, dy: input.dy, button: input.button, click_count: input.clickCount, buttons: input.buttons,
                    modifiers: input.modifiers, key: StitchText(text: key, length: input.key.utf8.count),
                    code: StitchText(text: code, length: input.code.utf8.count), location: 0, repeat: input.isRepeat ? 1 : 0,
                    timestamp_ns: input.timestamp, flags: input.isHost ? UInt32(STITCH_INPUT_FLAG_HOST) : 0,
                    commands: StitchText(text: commands, length: input.commands.utf8.count), wheel_phase: input.wheelPhase.rawValue,
                    html: StitchText()
                )
                guard let view else { return unsafe stitch_page_input(page, &event) }
                return unsafe stitch_page_swipe_input(page, Unmanaged.passUnretained(view).toOpaque(), &event)
            } }
        }
        try StitchError.check(status)
    }

    /// A drag item: a MIME type and its UTF-8 data.
    struct DragItem { var type: String; var data: String }

    /// A drag the page started: its data, the STITCH_DRAG_* operations it allows, the element's rect for the image
    /// (empty for none) and the pointer's offset in it, in CSS pixels.
    struct DragRequest { var operations: UInt32; var items: [DragItem]; var image: CGRect; var offset: CGPoint }

    /// One step of the drag session over the page; the STITCH_DRAG_* operation the page takes, 0 to refuse.
    /// `items` and `files` are read at ENTER (types, data may be empty) and DROP (with data) only.
    func drag(_ kind: StitchDragKind, x: Float, y: Float, modifiers: UInt32, operations: UInt32,
              items: [DragItem] = [], files: [String] = []) throws -> UInt32 {
        // One buffer for every string: the views below point into it for the call.
        var bytes = Data()
        var spans: [(Int, Int)] = []
        for text in items.flatMap({ [$0.type, $0.data] }) + files {
            spans.append((bytes.count, text.utf8.count))
            bytes.append(contentsOf: text.utf8)
        }
        var operation: UInt32 = 0
        let status = unsafe bytes.withUnsafeBytes { (raw: UnsafeRawBufferPointer) in
            let base = unsafe raw.baseAddress?.assumingMemoryBound(to: CChar.self)
            let texts = unsafe spans.map { span in unsafe StitchText(text: base.map { unsafe $0 + span.0 }, length: span.1) }
            let list = unsafe items.indices.map { unsafe StitchDragItem(type: texts[2 * $0], data: texts[2 * $0 + 1]) }
            let paths = unsafe Array(texts[(2 * items.count)...])
            return unsafe list.withUnsafeBufferPointer { list in
                unsafe paths.withUnsafeBufferPointer { paths in
                    var event = unsafe StitchDragEvent(
                        size: UInt32(MemoryLayout<StitchDragEvent>.stride), kind: kind, x: x, y: y, modifiers: modifiers,
                        operations: operations, items: list.baseAddress, item_count: list.count,
                        files: paths.baseAddress, file_count: paths.count, timestamp_ns: Self.now
                    )
                    return unsafe stitch_page_drag(handle, &event, &operation)
                }
            }
        }
        try StitchError.check(status)
        return operation
    }

    /// The drag the page started, once: `wake().drag` says one waits.
    func takeDrag() throws -> DragRequest? {
        var request = unsafe StitchDragRequest()
        unsafe request.size = UInt32(MemoryLayout<StitchDragRequest>.stride)
        let status = unsafe stitch_page_take_drag(handle, &request)
        if status == STITCH_ERROR_NOT_FOUND { return nil }
        try StitchError.check(status)
        let string = { (text: StitchText) in
            unsafe text.text.map { unsafe String(bytes: UnsafeRawBufferPointer(start: $0, count: text.length), encoding: .utf8) ?? "" } ?? ""
        }
        let items = unsafe (0..<request.item_count).map { unsafe DragItem(type: string(request.items[$0].type), data: string(request.items[$0].data)) }
        let image = unsafe CGRect(x: CGFloat(request.image.x), y: CGFloat(request.image.y),
                                  width: CGFloat(request.image.width), height: CGFloat(request.image.height))
        return unsafe DragRequest(operations: request.operations, items: items, image: image,
                                  offset: CGPoint(x: CGFloat(request.offset_x), y: CGFloat(request.offset_y)))
    }

    /// An input method's marked text, shown in the focused field until committed with a `STITCH_INPUT_TEXT` input or
    /// ended empty; `selected` is the input method's selection in it, in UTF-16 code units.
    func markText(_ text: String, selected: NSRange) throws {
        let status = text.withCString { pointer in
            unsafe stitch_page_mark_text(
                handle, StitchText(text: pointer, length: text.utf8.count), UInt32(selected.location),
                UInt32(selected.location + selected.length), Self.now
            )
        }
        try StitchError.check(status)
    }

    /// What the page asked of the system clipboard since the last take: a write of `text` when `read` is 0, else a
    /// read waiting for `answerClipboard`.
    /// The page's clipboard requests: a read to answer, or a write with whether a user gesture allows it.
    func takeClipboard() throws -> [(read: UInt64, text: String, activated: Bool)] {
        var (requests, count): (UnsafePointer<StitchClipboardRequest>?, Int) = (nil, 0)
        try StitchError.check(unsafe stitch_page_take_clipboard(handle, &requests, &count))
        guard let requests = unsafe requests, count > 0 else { return [] }
        return try (0..<count).map { index in
            let request = unsafe requests[index]
            let text = unsafe request.text.text.map { unsafe String(bytes: UnsafeRawBufferPointer(start: $0, count: request.text.length), encoding: .utf8) ?? "" } ?? ""
            var detail = unsafe StitchClipboardDetail()
            unsafe detail.size = UInt32(MemoryLayout<StitchClipboardDetail>.stride)
            try StitchError.check(unsafe stitch_page_clipboard_detail(handle, index, &detail))
            return unsafe (request.read, text, detail.activated != 0)
        }
    }

    /// The focused text field's value, selection and marked range, in UTF-16 code units; nil without one.
    func textInput() throws -> (text: String, selected: NSRange, marked: NSRange?)? {
        var state = unsafe StitchTextInput()
        unsafe state.size = UInt32(MemoryLayout<StitchTextInput>.stride)
        try StitchError.check(unsafe stitch_page_text_input(handle, &state))
        guard unsafe state.editable != 0 else { return nil }
        let text = unsafe state.text.text.map { unsafe String(bytes: UnsafeRawBufferPointer(start: $0, count: state.text.length), encoding: .utf8) ?? "" } ?? ""
        let selected = unsafe NSRange(location: Int(state.selected_start), length: Int(state.selected_end) - Int(state.selected_start))
        let marked = unsafe state.marked != 0 ? NSRange(location: Int(state.marked_start), length: Int(state.marked_end) - Int(state.marked_start)) : nil
        return (text, selected, marked)
    }

    /// `range` as the engine's code unit bounds; nil for NSNotFound or a range past them, which AppKit and assistive apps send.
    private static func bounds(_ range: NSRange) -> (UInt32, UInt32)? {
        guard let start = UInt32(exactly: range.location), let length = UInt32(exactly: range.length) else { return nil }
        let (end, overflow) = start.addingReportingOverflow(length)
        return overflow ? nil : (start, end)
    }

    /// The part on its first line of `range` of the focused field's value, in CSS pixels, and where that part ends;
    /// nil without a focused field showing text.
    func textRect(_ range: NSRange) throws -> (rect: CGRect, lineEnd: Int)? {
        guard let (start, end) = Self.bounds(range) else { return nil }
        var (rect, lineEnd) = (StitchRectF(), UInt32(0))
        let status = unsafe stitch_page_text_rect(handle, start, end, &rect, &lineEnd)
        if status == STITCH_ERROR_NOT_FOUND { return nil }
        try StitchError.check(status)
        return (CGRect(x: CGFloat(rect.x), y: CGFloat(rect.y), width: CGFloat(rect.width), height: CGFloat(rect.height)), Int(lineEnd))
    }

    /// The code unit of the focused field's value nearest to a point in CSS pixels inside the field; nil elsewhere.
    func textIndex(x: Float, y: Float) throws -> Int? {
        var index: UInt32 = 0
        let status = unsafe stitch_page_text_index(handle, x, y, &index)
        if status == STITCH_ERROR_NOT_FOUND { return nil }
        try StitchError.check(status)
        return Int(index)
    }

    /// Selects `range` of the focused field's value for the next text or marked text to replace.
    func selectText(_ range: NSRange) throws {
        guard let (start, end) = Self.bounds(range) else { return }
        try StitchError.check(stitch_page_select_text(handle, start, end, Self.now))
    }

    /// Answers the clipboard read `read` with `text`, or refuses it when `text` is nil.
    func answerClipboard(read: UInt64, text: String?) throws {
        let answer = text ?? ""
        let status = answer.withCString { pointer in
            unsafe stitch_page_answer_clipboard(handle, read, text == nil ? 0 : 1, StitchText(text: pointer, length: answer.utf8.count), Self.now)
        }
        if status == STITCH_ERROR_NOT_FOUND { return }
        try StitchError.check(status)
    }

    /// Runs `function` (a dotted path from the global) with `json` parsed as its one argument, as a task of its own, now:
    /// a transition or a timer it starts counts from the call, not from the page's last.
    func callGlobal(_ function: String, json: Data) throws {
        let status = unsafe json.withUnsafeBytes { bytes in
            unsafe stitch_page_call_global_at(
                handle, function, function.utf8.count, bytes.baseAddress?.assumingMemoryBound(to: CChar.self), bytes.count, Self.now
            )
        }
        try StitchError.check(status)
    }

    func takeMessages() throws -> [Message] {
        var (messages, count): (UnsafePointer<StitchMessage>?, Int) = (nil, 0)
        try StitchError.check(unsafe stitch_page_take_messages(handle, &messages, &count))
        guard let messages = unsafe messages, count > 0 else { return [] }
        return unsafe UnsafeBufferPointer(start: messages, count: count).map { message in
            unsafe Message(channel: Int(message.channel), json: Data(bytes: message.json.text, count: message.json.length))
        }
    }

    /// A navigation the page asked for and did not make: the host follows it, or not.
    struct Navigation {
        let url: String
        let kind: StitchNavigationKind
        /// Asked while an input the host sent was being dispatched.
        let isUser: Bool
        /// The browsing context it names: empty for the page itself, "_blank" for a new one, or a name.
        var target = ""
    }

    func takeNavigations() throws -> [Navigation] {
        var (navigations, count): (UnsafePointer<StitchNavigation>?, Int) = (nil, 0)
        try StitchError.check(unsafe stitch_page_take_navigations(handle, &navigations, &count))
        guard let navigations = unsafe navigations, count > 0 else { return [] }
        return unsafe UnsafeBufferPointer(start: navigations, count: count).map { navigation in
            let url = unsafe navigation.url.text.map { unsafe String(bytes: UnsafeRawBufferPointer(start: $0, count: navigation.url.length), encoding: .utf8) ?? "" } ?? ""
            return unsafe Navigation(url: url, kind: navigation.kind, isUser: navigation.user != 0)
        }
    }

    /// The URLs the page asked for since the last take, by request id.
    func takeRequests() throws -> [(id: UInt64, url: String)] {
        var (requests, count): (UnsafePointer<StitchRequest>?, Int) = (nil, 0)
        try StitchError.check(unsafe stitch_page_take_requests(handle, &requests, &count))
        guard let requests = unsafe requests, count > 0 else { return [] }
        return unsafe UnsafeBufferPointer(start: requests, count: count).map { request in
            let url = unsafe request.url.text.map { unsafe String(bytes: UnsafeRawBufferPointer(start: $0, count: request.url.length), encoding: .utf8) ?? "" } ?? ""
            return unsafe (request.id, url)
        }
    }

    /// Answers request `id` with `body`, or fails it when `body` is nil. False when the page no longer waits for it.
    func respond(id: UInt64, contentType: String, body: Data?) throws -> Bool {
        let status = contentType.withCString { type in
            unsafe (body ?? Data()).withUnsafeBytes { bytes in
                var response = unsafe StitchResponse(
                    size: UInt32(MemoryLayout<StitchResponse>.stride), status: 200, id: id, failed: body == nil ? 1 : 0,
                    content_type: StitchText(text: type, length: contentType.utf8.count),
                    body: bytes.baseAddress?.assumingMemoryBound(to: UInt8.self), body_length: bytes.count, headers: nil, header_count: 0
                )
                return unsafe stitch_page_respond(handle, &response)
            }
        }
        if status == STITCH_ERROR_NOT_FOUND { return false }
        try StitchError.check(status)
        return true
    }

    /// A node of the page's accessibility tree, copied out of the engine's borrowed storage. Bounds are in CSS pixels
    /// from the border box of `container` (the document's origin for 0), its scroll left out.
    struct AxNode {
        var role: StitchAxRole
        var parent: StitchNode
        var children: [StitchNode]
        var ignored: Bool
        var states: UInt32
        var name: String
        var description: String
        var value: String
        var level: Int
        var position: Int
        var setSize: Int
        /// UTF-16 code units of a focused field's value.
        var selection: NSRange
        var controls: [StitchNode]
        var activeDescendant: StitchNode
        var container: StitchNode
        var bounds: CGRect
        var scroll: CGPoint
    }

    /// Brings the accessibility tree up to date, starting it on the first call, which lists every node as changed.
    func axUpdate() throws -> (removed: [StitchNode], changed: [StitchNode]) {
        var update = unsafe StitchAxUpdate()
        unsafe update.size = UInt32(MemoryLayout<StitchAxUpdate>.stride)
        try StitchError.check(unsafe stitch_page_ax_update(handle, &update))
        let removed = unsafe update.removed.map { unsafe Array(UnsafeBufferPointer(start: $0, count: update.removed_count)) } ?? []
        let changed = unsafe update.changed.map { unsafe Array(UnsafeBufferPointer(start: $0, count: update.changed_count)) } ?? []
        return (removed, changed)
    }

    /// The node as the last `axUpdate` left it; nil outside the tree.
    func axNode(_ node: StitchNode) throws -> AxNode? {
        var ax = unsafe StitchAxNode()
        unsafe ax.size = UInt32(MemoryLayout<StitchAxNode>.stride)
        let status = unsafe stitch_page_ax_node(handle, node, &ax)
        if status == STITCH_ERROR_NOT_FOUND { return nil }
        try StitchError.check(status)
        let string = { (text: StitchText) in
            unsafe text.text.map { unsafe String(bytes: UnsafeRawBufferPointer(start: $0, count: text.length), encoding: .utf8) ?? "" } ?? ""
        }
        let list = { (nodes: UnsafePointer<StitchNode>?, count: Int) in
            unsafe nodes.map { unsafe Array(UnsafeBufferPointer(start: $0, count: count)) } ?? []
        }
        return unsafe AxNode(
            role: ax.role, parent: ax.parent, children: list(ax.children, ax.child_count), ignored: ax.ignored != 0,
            states: ax.states, name: string(ax.name), description: string(ax.description), value: string(ax.value),
            level: Int(ax.level), position: Int(ax.position), setSize: Int(ax.set_size),
            selection: NSRange(location: Int(ax.selection_start), length: Int(ax.selection_end) - Int(ax.selection_start)),
            controls: list(ax.controls, ax.control_count), activeDescendant: ax.active_descendant, container: ax.container,
            bounds: CGRect(x: CGFloat(ax.bounds.x), y: CGFloat(ax.bounds.y), width: CGFloat(ax.bounds.width), height: CGFloat(ax.bounds.height)),
            scroll: CGPoint(x: CGFloat(ax.scroll_x), y: CGFloat(ax.scroll_y))
        )
    }

    /// Performs an assistive app's action on `node`; false when the node does not take it.
    func axAction(_ node: StitchNode, _ action: StitchAxAction, value: String = "", range: NSRange = NSRange()) throws -> Bool {
        guard let (start, end) = Self.bounds(range) else { return false }
        let status = value.withCString { text in
            unsafe stitch_page_ax_action(
                handle, node, action, text, value.utf8.count, start, end, Self.now
            )
        }
        if status == STITCH_ERROR_ARGUMENT || status == STITCH_ERROR_NOT_FOUND { return false }
        try StitchError.check(status)
        return true
    }

    /// Drops the accessibility tree: the page keeps nothing for it until the next `axUpdate`.
    func axStop() throws { try StitchError.check(stitch_page_ax_stop(handle)) }

    /// The uncaught errors of the page's script since the last take.
    func takeErrors() throws -> [String] {
        var (errors, count): (UnsafePointer<StitchText>?, Int) = (nil, 0)
        try StitchError.check(unsafe stitch_page_take_errors(handle, &errors, &count))
        guard let errors = unsafe errors, count > 0 else { return [] }
        return unsafe UnsafeBufferPointer(start: errors, count: count).map { text in
            guard let pointer = unsafe text.text else { return "" }
            return unsafe String(bytes: UnsafeRawBufferPointer(start: pointer, count: text.length), encoding: .utf8) ?? ""
        }
    }
}
