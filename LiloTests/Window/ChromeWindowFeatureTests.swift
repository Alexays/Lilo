import IOSurface
import Stitch
import XCTest
@testable import Lilo

/// Chrome features driven through a real window: images (the screenshot editor and its export, a conversation's image),
/// transitions and keyframes after idle, the cursor, DOM observers, the history view and the settings' switches.
@MainActor
final class ChromeWindowFeatureTests: XCTestCase {
    /// A booted, revealed and settled window, what the chrome posted, and a way to read its DOM.
    @MainActor
    private final class Shown {
        let browser: TemporaryBrowserContext
        let controller: MainWindowController
        var actions: [(action: String, payload: [String: Any])] = []

        init(_ browser: TemporaryBrowserContext, _ controller: MainWindowController) {
            self.browser = browser
            self.controller = controller
        }

        var chrome: ChromeView { controller.chromeView }

        /// What a probe returns in the page for `arguments`, as JSON gives it back.
        func evaluate(_ probe: Probe, _ arguments: Any...) async throws -> Any? {
            actions.removeAll { $0.action == "probeEval" }
            let message: [String: Any] = ["event": "probeEval", "probe": "\(probe)", "arguments": arguments]
            chrome.deliver(try JSONSerialization.data(withJSONObject: message))
            _ = await pollUntil { self.actions.contains { $0.action == "probeEval" } }
            return actions.last { $0.action == "probeEval" }?.payload["value"]
        }

        /// The color of the presented frame at a point of the page, in CSS pixels: (red, green, blue, alpha).
        func pixel(_ x: Double, _ y: Double) -> [Int]? {
            guard let surface = chrome.layer?.contents as? IOSurface, let scale = chrome.window?.backingScaleFactor else { return nil }
            surface.lock(options: .readOnly, seed: nil)
            defer { surface.unlock(options: .readOnly, seed: nil) }
            let offset = Int(y * scale) * surface.bytesPerRow + Int(x * scale) * 4
            guard offset >= 0, offset + 4 <= surface.allocationSize else { return nil }
            let bytes = unsafe surface.baseAddress.assumingMemoryBound(to: UInt8.self)
            return unsafe [Int(bytes[offset + 2]), Int(bytes[offset + 1]), Int(bytes[offset]), Int(bytes[offset + 3])]
        }

        /// A digest of the presented frame's pixels in `rect`, in CSS pixels.
        func region(_ rect: NSRect) -> Int? {
            guard let surface = chrome.layer?.contents as? IOSurface, let scale = chrome.window?.backingScaleFactor else { return nil }
            surface.lock(options: .readOnly, seed: nil)
            defer { surface.unlock(options: .readOnly, seed: nil) }
            let x0 = max(0, Int(rect.minX * scale)), x1 = min(surface.width, Int(rect.maxX * scale))
            let y0 = max(0, Int(rect.minY * scale)), y1 = min(surface.height, Int(rect.maxY * scale))
            guard x1 > x0, y1 > y0 else { return nil }
            var hasher = Hasher()
            for y in y0..<y1 {
                hasher.combine(bytes: unsafe UnsafeRawBufferPointer(start: surface.baseAddress + y * surface.bytesPerRow + x0 * 4, count: (x1 - x0) * 4))
            }
            return hasher.finalize()
        }

        /// How many distinct pixel values the presented frame holds in `rect`, in CSS pixels.
        func shades(_ rect: NSRect) -> Int {
            guard let surface = chrome.layer?.contents as? IOSurface, let scale = chrome.window?.backingScaleFactor else { return 0 }
            surface.lock(options: .readOnly, seed: nil)
            defer { surface.unlock(options: .readOnly, seed: nil) }
            let x0 = max(0, Int(rect.minX * scale)), x1 = min(surface.width, Int(rect.maxX * scale))
            let y0 = max(0, Int(rect.minY * scale)), y1 = min(surface.height, Int(rect.maxY * scale))
            var shades = Set<UInt32>()
            for y in y0..<max(y0, y1) {
                let row = unsafe (surface.baseAddress + y * surface.bytesPerRow).assumingMemoryBound(to: UInt32.self)
                for x in x0..<max(x0, x1) { shades.insert(unsafe row[x]) }
            }
            return shades.count
        }

        func mouse(_ type: NSEvent.EventType, x: Double, y: Double) throws {
            let window = try XCTUnwrap(chrome.window)
            window.sendEvent(try XCTUnwrap(NSEvent.mouseEvent(
                with: type, location: chrome.convert(NSPoint(x: x, y: y), to: nil), modifierFlags: [],
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil, eventNumber: 0,
                clickCount: 1, pressure: type == .leftMouseUp ? 0 : 1
            )))
        }

        func key(_ characters: String, _ keyCode: UInt16) throws {
            let window = try XCTUnwrap(chrome.window)
            for type in [NSEvent.EventType.keyDown, .keyUp] {
                window.sendEvent(try XCTUnwrap(NSEvent.keyEvent(
                    with: type, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                    windowNumber: window.windowNumber, context: nil, characters: characters, charactersIgnoringModifiers: characters,
                    isARepeat: false, keyCode: keyCode
                )))
            }
        }

        func close() {
            controller.window?.orderOut(nil)
            browser.tearDown()
        }
    }

    /// The page's DOM as the tests read it: functions compiled with the probe, as the interface's policy refuses code
    /// made from strings.
    enum Probe: String, CaseIterable {
        case exists = "(selector) => document.querySelector(selector) !== null"
        case text = "(selector) => document.querySelector(selector)?.textContent"
        case rect = """
            (selector) => {
              const rect = document.querySelector(selector)?.getBoundingClientRect();
              return rect ? { x: rect.x, y: rect.y, width: rect.width, height: rect.height } : null;
            }
            """
        case rectList = """
            (selector) => { const r = document.querySelector(selector)?.getBoundingClientRect(); return r ? [r.x, r.y, r.width, r.height] : null; }
            """
        case center = """
            (selector) => {
              const rect = document.querySelector(selector)?.getBoundingClientRect();
              return rect ? { x: rect.x + rect.width / 2, y: rect.y + rect.height / 2 } : null;
            }
            """
        case editorImage = """
            () => {
              const image = document.querySelector(".screenshot-editor img.base");
              if (!image?.complete || !image.naturalWidth) return null;
              const rect = image.getBoundingClientRect();
              const layer = document.querySelector(".screenshot-editor .anno-layer");
              return { x: rect.x, y: rect.y, width: rect.width, height: rect.height, naturalWidth: image.naturalWidth,
                       naturalHeight: image.naturalHeight, viewBox: layer?.getAttribute("viewBox") ?? "" };
            }
            """
        case annotationCount = "() => document.querySelectorAll('.screenshot-editor .anno-layer > *').length"
        case copyButtonCenter = """
            () => {
              const button = [...document.querySelectorAll("button")].find((button) => button.textContent.trim() === "Copy");
              const rect = button?.getBoundingClientRect();
              return rect ? { x: rect.x + rect.width / 2, y: rect.y + rect.height / 2 } : null;
            }
            """
        case exportFailed = "() => document.body.innerText.includes('Could not export')"
        case annotationRect = """
            () => { const r = document.querySelector(".screenshot-editor .anno-layer rect"); return r ? [+r.getAttribute("x"), +r.getAttribute("y"), +r.getAttribute("width")] : null; }
            """
        case threadImages = """
            () => [...document.querySelectorAll(".thread .thumb, .thread .unavailable")].map((element) => {
              const rect = (element.querySelector("img") ?? element).getBoundingClientRect();
              let moving = false;
              for (let e = element; e; e = e.parentElement) moving ||= e.getAnimations().some((animation) => animation.playState === "running");
              return { sized: element.matches(".sized"), failed: element.matches(".unavailable"), moving, x: rect.x, y: rect.y, width: rect.width, height: rect.height };
            })
            """
        case plusGlyphCenter = """
            () => { const rect = document.querySelector(".new-tab-row .plus-glyph")?.getBoundingClientRect(); return rect ? [rect.x + rect.width / 2, rect.y + rect.height / 2] : null; }
            """
        case rowAndSpaceIcons = """
            (tabId) => {
              const row = document.querySelector(`[data-tab-id="${tabId}"]`)?.getBoundingClientRect();
              const zone = document.querySelector(".space-icons")?.getBoundingClientRect();
              return row && zone?.width ? { x: row.x + row.width / 2, y: row.y + row.height / 2,
                                            zone: [zone.x, zone.y, zone.width, zone.height] } : null;
            }
            """
        case labelRect = """
            (text) => {
              const label = [...document.querySelectorAll(".row .title")].find((label) => label.textContent.includes(text));
              const rect = label?.getBoundingClientRect();
              return rect?.width ? { x: rect.x, y: rect.y, width: rect.width, height: rect.height } : null;
            }
            """
        case openDialog = """
            () => {
              const dialog = document.querySelector("dialog[open]");
              const rect = dialog?.getBoundingClientRect();
              return rect?.width ? { modal: dialog.matches(":modal"), x: rect.x, y: rect.y, width: rect.width, height: rect.height } : null;
            }
            """
        case fetchReleaseNotes = """
            () => void fetch("/release-notes.json").then((response) => response.json())
              .then((notes) => { globalThis.probeNotes = String(notes.version); }, (error) => { globalThis.probeNotes = "error: " + error; })
            """
        case releaseNotesVersion = "() => globalThis.probeNotes"
        case toggles = """
            () => [...document.querySelectorAll(".ui-toggle")].map((toggle) => {
              const rect = toggle.querySelector(".ui-toggle-track").getBoundingClientRect();
              return { checked: toggle.querySelector("input").matches(":checked"), x: rect.x, y: rect.y, width: rect.width, height: rect.height };
            }).filter((track) => track.width > 0 && track.y > 0 && track.y < 680)
            """
        case elementAt = """
            (x, y) => {
              const element = document.elementFromPoint(x, y);
              const editable = element.isContentEditable || (element.localName === "input" && !["button", "checkbox", "radio", "submit"].includes(element.type)) || element.localName === "textarea";
              return [element.localName + "." + (element.classList[0] ?? ""), getComputedStyle(element).cursor, editable];
            }
            """
        case activeElementName = "() => document.activeElement?.localName"
        case activeElementRect = """
            () => {
              const element = document.activeElement;
              const rect = element && element !== document.body ? element.getBoundingClientRect() : null;
              return rect ? [rect.x, rect.y, rect.width, rect.height] : null;
            }
            """
        case observeToolbar = """
            () => {
              const toolbar = document.querySelector(".page-toolbar");
              if (!toolbar?.querySelector(".url-trigger")) return false;
              window.__mutations = 0;
              new MutationObserver((records) => { window.__mutations += records.length; })
                .observe(toolbar, { childList: true, subtree: true, characterData: true });
              return true;
            }
            """
        case mutations = "() => window.__mutations"
        case exhaustHeap = "() => { const kept = []; for (;;) kept.push(new Array(100000).fill(1)); }"
    }

    /// An opaque PNG of `width` by `height` pixels in one color.
    private static func png(width: Int, height: Int, color: NSColor) throws -> Data {
        let rep = try XCTUnwrap(NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: width, pixelsHigh: height, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true,
            isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
        ))
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
        color.setFill()
        NSRect(x: 0, y: 0, width: width, height: height).fill()
        NSGraphicsContext.restoreGraphicsState()
        return try XCTUnwrap(rep.representation(using: .png, properties: [:]))
    }

    private static func isRed(_ pixel: [Int]?) -> Bool {
        guard let pixel else { return false }
        return pixel[0] > 200 && pixel[1] < 60 && pixel[2] < 60
    }

    private func show(layout: TabLayout = .default, url: URL? = URL(string: "about:blank"), agents: Bool = false) async throws -> Shown {
        let browser = try await TemporaryBrowserContext()
        let context = browser.context
        if agents { context.settingsStore?.set("agentsEnabled", value: "true") }
        let profileId = try XCTUnwrap(context.profileManager).createProfile(name: "P").id
        let space = try XCTUnwrap(context.spaceManager).createSpace(name: "S", profileId: profileId)
        let controller = MainWindowController(context: context)
        controller.tabLayout = layout
        let shown = Shown(browser, controller)
        let window = try XCTUnwrap(controller.window)
        // At the screen's origin window and screen points agree.
        window.setFrame(NSRect(x: 0, y: 0, width: 1000, height: 700), display: false)
        controller.setupBridgeEarly()
        controller.setupBridgeLate()
        let route = shown.chrome.onMessage
        shown.chrome.onMessage = { [weak shown] json in
            if let message = try? JSONSerialization.jsonObject(with: json) as? [String: Any], let action = message["action"] as? String {
                shown?.actions.append((action, message["payload"] as? [String: Any] ?? [:]))
            }
            route?(json)
        }
        let probe = """
            (() => {
              const probes = { \(Probe.allCases.map { "\($0): \($0.rawValue)" }.joined(separator: ",\n")) };
              const host = window.__liloHost, receive = host.receive;
              host.receive = (message) => {
                if (message?.event !== "probeEval") return receive(message);
                let value;
                try { value = probes[message.probe](...message.arguments); } catch (error) { value = "error: " + error; }
                webkit.messageHandlers.lilo.postMessage({ action: "probeEval", payload: { value: value ?? null } });
              };
            })();
            """
        try shown.chrome.load(bootstrap: MainWindowController.buildBootstrapScript(
            sidebarWidth: controller.sidebarExpandedWidth, windowBackgroundColor: "", tabLayout: controller.shownTabLayout
        ) + probe)
        controller.setupViews()
        context.windows.add(controller)
        controller.switchToSpace(space.id)
        _ = controller.createTabStateFirst(url: url)
        let ready = await pollUntil { controller.didReceiveChromeReady }
        XCTAssertTrue(ready, "the bootstrap never posted ready")
        controller.sendInitialState()
        // Above other apps' windows and overlays: a covered window draws nothing and holds the events sent to it.
        window.level = .statusBar
        window.orderFrontRegardless()
        let revealed = await pollUntil { controller.didChromeVisualReady && shown.chrome.isShown }
        XCTAssertTrue(revealed, "the chrome never revealed itself")
        _ = await pollUntil { !shown.chrome.isLinkRunning }
        return shown
    }

    /// The initial state reaches the chrome page as one message, each tab with its runtime fields: no patch follows it.
    func testTheInitialStateReachesTheChromeAsOneMessage() async throws {
        let browser = try await TemporaryBrowserContext()
        defer { browser.tearDown() }
        let context = browser.context
        let profileId = try XCTUnwrap(context.profileManager).createProfile(name: "P").id
        let space = try XCTUnwrap(context.spaceManager).createSpace(name: "S", profileId: profileId)
        let controller = MainWindowController(context: context)
        defer { controller.window?.orderOut(nil) }
        controller.setupBridgeEarly()
        var events: [(event: String, json: String)] = []
        let route = controller.chromeView.onMessage
        controller.chromeView.onMessage = { json in
            let message = try? JSONSerialization.jsonObject(with: json) as? [String: Any]
            if message?["action"] as? String == "probeEvent", let payload = message?["payload"] as? [String: Any] {
                events.append((payload["event"] as? String ?? "", payload["json"] as? String ?? ""))
                return
            }
            route?(json)
        }
        let probe = """
            (() => {
              const host = window.__liloHost, receive = host.receive;
              host.receive = (message) => {
                webkit.messageHandlers.lilo.postMessage({ action: "probeEvent",
                  payload: { event: message?.event ?? "", json: JSON.stringify(message) } });
                receive(message);
              };
            })();
            """
        try controller.chromeView.load(bootstrap: MainWindowController.buildBootstrapScript(
            sidebarWidth: controller.sidebarExpandedWidth, windowBackgroundColor: "", tabLayout: controller.shownTabLayout
        ) + probe)
        let ready = await pollUntil { controller.didReceiveChromeReady }
        XCTAssertTrue(ready, "the bootstrap never posted ready")
        controller.setupViews()
        controller.setupBridgeLate()
        context.windows.add(controller)
        controller.switchToSpace(space.id)
        var tab = try XCTUnwrap(controller.createTabStateFirst(url: URL(string: "https://example.com/"), activate: false))
        tab.isAudioPlaying = true
        controller.tabManager.runtimeOverlay.setRuntimeState(from: tab)

        controller.sendInitialState()
        controller.bridgeRouter.send(event: "probeMarker")
        controller.window?.orderFrontRegardless()

        let delivered = await pollUntil { events.contains { $0.event == "probeMarker" } }
        XCTAssertTrue(delivered, "the chrome never got the events")
        let start = try XCTUnwrap(events.lastIndex { $0.event == "initialState" })
        let following = events[(start + 1)...].prefix { $0.event != "probeMarker" }
        XCTAssertFalse(following.contains { $0.json.contains(tab.id.uuidString) }, "a message about the tab followed: \(following.map(\.event))")
        let state = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(events[start].json.utf8)) as? [String: Any])
        let row = (state["tabs"] as? [[String: Any]])?.first { $0["id"] as? String == tab.id.uuidString }
        XCTAssertEqual(row?["isAudioPlaying"] as? Bool, true, "the tab's runtime fields are in the initial state")
    }

    /// The chrome boots before the window's database opens, as at launch: the stored settings it asks for then reach it
    /// before its initial state, so its first frame with tabs already follows them.
    func testStoredSettingsReachTheChromeBeforeItsInitialState() async throws {
        let browser = try await TemporaryBrowserContext()
        defer { browser.tearDown() }
        let context = browser.context
        context.settingsStore?.set("hideSpaceNames", value: "true")
        let profileId = try XCTUnwrap(context.profileManager).createProfile(name: "P").id
        let space = try XCTUnwrap(context.spaceManager).createSpace(name: "S", profileId: profileId)
        let controller = MainWindowController(context: context)
        defer { controller.window?.orderOut(nil) }
        controller.setupBridgeEarly()
        var events: [(event: String, hideSpaceNames: String?)] = []
        var early: [String] = []
        let route = controller.chromeView.onMessage
        controller.chromeView.onMessage = { json in
            let message = try? JSONSerialization.jsonObject(with: json) as? [String: Any]
            if message?["action"] as? String == "probeEvent", let payload = message?["payload"] as? [String: Any] {
                events.append((payload["event"] as? String ?? "", payload["hide"] as? String))
                return
            }
            if let action = message?["action"] as? String, controller.bridgeRouter.handlers[action] == nil { early.append(action) }
            route?(json)
        }
        let probe = """
            (() => {
              const host = window.__liloHost, receive = host.receive;
              const note = (message) => webkit.messageHandlers.lilo.postMessage({ action: "probeEvent",
                payload: { event: message?.event ?? "", hide: message?.settings?.hideSpaceNames ?? null } });
              host.receive = (message) => { note(message); receive(message); };
            })();
            """
        try controller.chromeView.load(bootstrap: MainWindowController.buildBootstrapScript(
            sidebarWidth: controller.sidebarExpandedWidth, windowBackgroundColor: "", tabLayout: controller.shownTabLayout
        ) + probe)
        let ready = await pollUntil { controller.didReceiveChromeReady }
        XCTAssertTrue(ready, "the bootstrap never posted ready")
        // The page's boot requests are out before the late handlers exist.
        try await Task.sleep(for: .milliseconds(300))
        controller.setupViews()
        controller.setupBridgeLate()
        context.windows.add(controller)
        controller.switchToSpace(space.id)
        _ = controller.createTabStateFirst(url: URL(string: "about:blank"))
        controller.sendInitialState()
        // A hidden page holds the host's events, in order, until it shows.
        controller.window?.orderFrontRegardless()
        let applied = await pollUntil { events.contains { $0.event == "initialState" } }
        XCTAssertTrue(applied, "the chrome never got its initial state")
        let first = events.firstIndex { $0.event == "initialState" } ?? 0
        XCTAssertTrue(events[..<first].contains { $0.event == "settingsLoaded" && $0.hideSpaceNames == "true" },
                      "the stored settings came after the initial state: \(events.map(\.event))")
        // Asked before the late handlers existed, each still gets its answer.
        for (action, answer) in [("getDefaultBrowserStatus", "defaultBrowserStatusLoaded"), ("getOnboardingState", "onboardingState"),
                                 ("requestDownloadsSnapshot", "downloadsSnapshot")] where early.contains(action) {
            let answered = await pollUntil(timeout: 3) { events.contains { $0.event == answer } }
            XCTAssertTrue(answered, "\(action), asked at boot, never got \(answer)")
        }
    }

    /// Opens the editor on a copied 400 by 300 red capture, as the capture card's Edit does.
    private func openEditor(_ shown: Shown) async throws -> [String: Any] {
        let capture = ChromeUIResources.publishScreenshot(try Self.png(width: 400, height: 300, color: .red))
        shown.controller.copiedCaptures[capture.id] = (capture.url, "capture.png")
        shown.controller.editCopiedCapture(captureId: capture.id)
        var image: [String: Any]?
        let opened = await pollUntil {
            image = try? await shown.evaluate(.editorImage) as? [String: Any]
            return image?["viewBox"] as? String == "0 0 400 300"
        }
        XCTAssertTrue(opened, "the editor never sized its layer to the capture: \(String(describing: image))")
        _ = await pollUntil { !shown.chrome.isLinkRunning }
        return try XCTUnwrap(image)
    }

    func testScreenshotEditorShowsTheCaptureAtItsShape() async throws {
        let shown = try await show()
        defer { shown.close() }
        let image = try await openEditor(shown)
        XCTAssertEqual(image["naturalWidth"] as? Int, 400)
        XCTAssertEqual(image["naturalHeight"] as? Int, 300)
        let x = try XCTUnwrap(image["x"] as? Double), y = try XCTUnwrap(image["y"] as? Double)
        let width = try XCTUnwrap(image["width"] as? Double), height = try XCTUnwrap(image["height"] as? Double)
        XCTAssertGreaterThan(width, 100)
        XCTAssertEqual(width / height, 4.0 / 3.0, accuracy: 0.02, "the capture shows out of its shape: \(width) x \(height)")
        let painted = await pollUntil { Self.isRed(shown.pixel(x + width / 2, y + height / 2)) }
        XCTAssertTrue(painted, "the capture's box shows \(String(describing: shown.pixel(x + width / 2, y + height / 2)))")
    }

    /// A rectangle drawn over the capture, then Copy: the PNG handed to the host is the capture's size, red, with the
    /// rectangle baked in.
    func testScreenshotExportBakesTheAnnotations() async throws {
        let shown = try await show()
        defer { shown.close() }
        let image = try await openEditor(shown)
        let x = try XCTUnwrap(image["x"] as? Double), y = try XCTUnwrap(image["y"] as? Double)
        let width = try XCTUnwrap(image["width"] as? Double), height = try XCTUnwrap(image["height"] as? Double)
        shown.controller.focusChrome()
        try shown.key("r", 15)
        try shown.mouse(.leftMouseDown, x: x + width / 4, y: y + height / 4)
        try shown.mouse(.leftMouseDragged, x: x + width / 2, y: y + height / 2)
        try shown.mouse(.leftMouseDragged, x: x + width * 3 / 4, y: y + height * 3 / 4)
        try shown.mouse(.leftMouseUp, x: x + width * 3 / 4, y: y + height * 3 / 4)
        let drawn = await pollUntil { (try? await shown.evaluate(.annotationCount)) as? Int ?? 0 > 0 }
        XCTAssertTrue(drawn, "the drag drew no rectangle")

        let button = try await shown.evaluate(.copyButtonCenter)
        let copy = try XCTUnwrap(button as? [String: Any], "no Copy button")
        let copyX = try XCTUnwrap(copy["x"] as? Double), copyY = try XCTUnwrap(copy["y"] as? Double)
        try shown.mouse(.leftMouseDown, x: copyX, y: copyY)
        try shown.mouse(.leftMouseUp, x: copyX, y: copyY)
        // The editor says when it cannot flatten the capture: no wait for a copy that never comes.
        let settled = await pollUntil {
            if shown.actions.contains(where: { $0.action == "screenshot.copy" }) { return true }
            return (try? await shown.evaluate(.exportFailed)) as? Bool == true
        }
        XCTAssertTrue(settled, "the copy neither reached the host nor failed")
        let url = shown.actions.last { $0.action == "screenshot.copy" }?.payload["dataURL"] as? String
        let rep = url?.split(separator: ",", maxSplits: 1).last.flatMap { Data(base64Encoded: String($0)) }.flatMap(NSBitmapImageRep.init(data:))
        let color = { (x: Int, y: Int) -> [Int]? in
            guard let pixel = rep?.colorAt(x: x, y: y)?.usingColorSpace(.deviceRGB) else { return nil }
            return [pixel.redComponent, pixel.greenComponent, pixel.blueComponent].map { Int($0 * 255) }
        }
        XCTAssertNotNil(rep, "the copy holds no flattened image")
        XCTAssertEqual(rep?.pixelsWide, 400)
        XCTAssertEqual(rep?.pixelsHigh, 300)
        XCTAssertTrue(Self.isRed(color(200, 150)), "the export's middle is \(String(describing: color(200, 150))), not the capture")
        // The rectangle as the editor holds it, in the capture's pixels.
        let held = try await shown.evaluate(.annotationRect)
        let box = try XCTUnwrap(held as? [Double], "no rectangle in the annotation layer")
        XCTAssertFalse(Self.isRed(color(Int(box[0] + box[2] / 2), Int(box[1]))), "the rectangle's top edge is not in the export")
    }

    /// Images an agent replies with take their natural size and shape in the thread: a file of its project, and one
    /// inline as a data: URL.
    func testConversationImageTakesItsNaturalSize() async throws {
        let shown = try await show(agents: true)
        defer { shown.close() }
        let project = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        try FileManager.default.createDirectory(at: project, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: project) }
        let file = project.appending(path: "chart.png")
        try Self.png(width: 240, height: 120, color: .red).write(to: file)
        let started = await shown.controller.startConversation(agentId: "test", cwd: project.path, activate: true)
        let tab = try XCTUnwrap(started)
        // The thread the chrome receives when it shows the conversation, as a restored one.
        let data = try Self.png(width: 90, height: 60, color: .red).base64EncodedString()
        try XCTUnwrap(shown.browser.context.conversations.conversations[tab.id]).log = [
            ["type": "resource_link", "uri": file.absoluteString, "name": "chart.png"],
            ["type": "image", "data": data, "mimeType": "image/png"],
        ].map { ACPConnection.Payload(value: ["sessionUpdate": "agent_message_chunk", "messageId": "m1", "content": $0]) }
        var images: [[String: Any]] = []
        let settled = await pollUntil {
            images = (try? await shown.evaluate(.threadImages)) as? [[String: Any]] ?? []
            // The conversation card's entrance scales it: its boxes are measured once it settles.
            return images.count == 2 && images.allSatisfy { ($0["sized"] as? Bool == true || $0["failed"] as? Bool == true) && $0["moving"] as? Bool == false }
        }
        XCTAssertTrue(settled, "the thread never showed both images: \(images)")
        let fileImage = try XCTUnwrap(images.first)
        XCTAssertEqual(fileImage["sized"] as? Bool, true, "the project's image never took its natural size")
        let width = try XCTUnwrap(fileImage["width"] as? Double), height = try XCTUnwrap(fileImage["height"] as? Double)
        // Its box is 240 px wide, its 1 px border included.
        XCTAssertEqual(width, 238, accuracy: 1)
        XCTAssertEqual(width / height, 2, accuracy: 0.02)
        let x = try XCTUnwrap(fileImage["x"] as? Double), y = try XCTUnwrap(fileImage["y"] as? Double)
        _ = await pollUntil { !shown.chrome.isLinkRunning }
        let painted = await pollUntil { Self.isRed(shown.pixel(x + width / 2, y + height / 2)) }
        XCTAssertTrue(painted, "the image's box shows \(String(describing: shown.pixel(x + width / 2, y + height / 2)))")
        XCTAssertEqual(images.last?["sized"] as? Bool, true, "the inline image never took its natural size")
        XCTAssertEqual(images.last?["width"] as? Double ?? 0, 88, accuracy: 1)
    }

    /// A hover transition started after a long idle plays: after a second with no frame, the pointer onto the new-tab
    /// row's plus and onto the library button's arrow, each turning over 280 ms, keeps frames coming for that long, draws
    /// the glyph at several points between its two ends, then stops the display link.
    func testHoverTransitionsPlayAfterAnIdleSecond() async throws {
        let shown = try await show()
        defer { shown.close() }
        // A finished download puts the library button, with its arrow, in the bottom bar.
        shown.controller.bridgeRouter.send(event: "downloadsSnapshot", data: ["items": [[
            "id": 1, "url": "https://a.example/file.zip", "filename": "file.zip", "bytesReceived": 10, "totalBytes": 10,
            "state": "complete", "startedAt": 1, "endedAt": 2, "fileMissing": false, "source": "url",
        ]]])
        // The default browser invitation covers the top of the tab list in a test host.
        shown.controller.bridgeRouter.send(event: "defaultBrowserStatusLoaded", data: ["isDefault": true, "shouldInvite": false])
        let window = try XCTUnwrap(shown.controller.window)
        for selector in [".new-tab-row .plus-glyph", ".download-btn-wrap .download-arrow"] {
            var found: [String: Any]?
            _ = await pollUntil {
                found = try? await shown.evaluate(.rect, selector) as? [String: Any]
                return found != nil
            }
            let box = try XCTUnwrap(found, "nothing matches \(selector)")
            let glyph = NSRect(
                x: try XCTUnwrap(box["x"] as? Double), y: try XCTUnwrap(box["y"] as? Double),
                width: try XCTUnwrap(box["width"] as? Double), height: try XCTUnwrap(box["height"] as? Double)
            ).insetBy(dx: -3, dy: -3)
            try await idle(shown)
            let start = ContinuousClock.now
            let event = try XCTUnwrap(NSEvent.mouseEvent(
                with: .mouseMoved, location: shown.chrome.convert(NSPoint(x: glyph.midX, y: glyph.midY), to: nil), modifierFlags: [],
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil, eventNumber: 0,
                clickCount: 0, pressure: 0
            ))
            NSApp.sendEvent(event)
            shown.chrome.mouseMoved(with: event)
            // The move's wake asks for a task due at once (the restyle), whose own wake asks for frames.
            let played = try await sample(shown, glyph, since: start)
            let started = try XCTUnwrap(played.started, "\(selector): the move started no display link")
            XCTAssertLessThan(started, .milliseconds(20), "\(selector): the display link started late")
            let running = try XCTUnwrap(played.ended, "\(selector): the display link outlives its transition")
            XCTAssertGreaterThan(running, .milliseconds(250), "\(selector): frames stopped before the 280 ms transition ended")
            // The first look is the glyph at rest under the hover's first frame, the last the turned one.
            XCTAssertGreaterThanOrEqual(played.looks - 2, 3, "\(selector): \(played.looks) distinct looks of the glyph, no transition between")
            XCTAssertEqual(played.gaps, 0, "\(selector): the display link stopped in the middle of the transition")
        }
    }

    /// Waits until nothing in the page has moved for a second, so its clock is left a second behind.
    private func idle(_ shown: Shown) async throws {
        var idle = false
        for _ in 0..<8 where !idle {
            let before = shown.chrome.frames
            try await Task.sleep(for: .seconds(1))
            idle = shown.chrome.frames == before && !shown.chrome.isLinkRunning
        }
        XCTAssertTrue(idle, "the page never stayed a second without a frame")
    }

    /// Watches the frames until 900 ms after `start`: when the display link started and last stopped, counted from
    /// `start`, how many times it stopped for less than 40 ms, and how many distinct looks of `rect` were drawn.
    private func sample(_ shown: Shown, _ rect: NSRect, since start: ContinuousClock.Instant)
        async throws -> (started: Duration?, ended: Duration?, gaps: Int, looks: Int) {
        var started: Duration? = shown.chrome.isLinkRunning ? .zero : nil
        var ended: Duration?
        var gaps = 0
        var looks: [Int] = []
        var lastFrame = -1
        while ContinuousClock.now - start < .milliseconds(900) {
            if shown.chrome.frames != lastFrame {
                lastFrame = shown.chrome.frames
                if let look = shown.region(rect), look != looks.last { looks.append(look) }
            }
            if started == nil, shown.chrome.isLinkRunning { started = ContinuousClock.now - start }
            if started != nil, ended == nil, !shown.chrome.isLinkRunning { ended = ContinuousClock.now - start }
            // Started again within a few frames: stopped in the middle of what it drew, rather than started for something new.
            if let stop = ended, shown.chrome.isLinkRunning {
                if ContinuousClock.now - start - stop < .milliseconds(40) { gaps += 1 }
                ended = nil
            }
            try await Task.sleep(for: .milliseconds(2))
        }
        return (started, ended, gaps, looks.count)
    }

    /// After a while without frames the view swaps its drawn back surfaces for undrawn ones: the next frames, drawn
    /// whole into them, show the same page.
    func testFramesAfterAnIdleWhileDrawTheWholePage() async throws {
        let shown = try await show()
        defer { shown.close() }
        shown.controller.bridgeRouter.send(event: "defaultBrowserStatusLoaded", data: ["isDefault": true, "shouldInvite": false])
        let found = try await shown.evaluate(.plusGlyphCenter)
        let plus = try XCTUnwrap(found as? [Double], "no new-tab row")
        try await idle(shown)
        // Everything but the top rows, where the hover shows.
        let still = NSRect(x: 0, y: plus[1] + 40, width: 1000, height: 700 - plus[1] - 40)
        let before = try XCTUnwrap(shown.region(still))
        // Held, so that no new surface can take an old one's address.
        let drawn = shown.chrome.surfaces
        let swapped = await pollUntil(timeout: 8) { shown.chrome.surfaces.contains { surface in !drawn.contains { $0 === surface } } }
        XCTAssertTrue(swapped, "the idle view keeps its drawn back surfaces")

        let window = try XCTUnwrap(shown.controller.window)
        let frames = shown.chrome.frames
        shown.chrome.mouseMoved(with: try XCTUnwrap(NSEvent.mouseEvent(
            with: .mouseMoved, location: shown.chrome.convert(NSPoint(x: plus[0], y: plus[1]), to: nil), modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil, eventNumber: 0,
            clickCount: 0, pressure: 0
        )))
        let settled = await pollUntil { shown.chrome.frames > frames + 2 && !shown.chrome.isLinkRunning }
        XCTAssertTrue(settled, "the hover drew no frames")
        XCTAssertEqual(shown.region(still), before, "the page drawn into the new surfaces differs from the one before")
    }

    /// A notice slides in over the page after a second without a frame: its keyframes play to the end, then frames stop.
    func testPopoverKeyframesPlayAfterAnIdleSecond() async throws {
        let shown = try await show()
        defer { shown.close() }
        try await idle(shown)
        let start = ContinuousClock.now
        shown.controller.bridgeRouter.send(event: "sessionRestoreDegraded", data: ["spaceName": "S"])
        // The notice sits over the top of the page.
        let played = try await sample(shown, NSRect(x: 0, y: 0, width: 1000, height: 160), since: start)
        let capsule = (try await shown.evaluate(.exists, ".notice-capsule")) as? Bool
        XCTAssertEqual(capsule, true, "the notice never showed")
        let started = try XCTUnwrap(played.started, "the notice started no display link")
        XCTAssertLessThan(started, .milliseconds(100), "the display link started late")
        let ended = try XCTUnwrap(played.ended, "the display link outlives the notice's keyframes")
        XCTAssertGreaterThan(ended, .milliseconds(180), "frames stopped before the 220 ms keyframes ended: link \(started) to \(ended)")
        XCTAssertGreaterThanOrEqual(played.looks - 2, 3, "\(played.looks) distinct looks of the notice, no keyframes between")
        XCTAssertEqual(played.gaps, 0, "the display link stopped in the middle of the keyframes")
    }

    /// A tab dragged after a second without a frame opens the bottom bar's spaces as a drop zone: its keyframes play.
    func testDropZoneOpensWhenATabIsDragged() async throws {
        let shown = try await show()
        defer { shown.close() }
        // The default browser invitation covers the top of the tab list in a test host.
        shown.controller.bridgeRouter.send(event: "defaultBrowserStatusLoaded", data: ["isDefault": true, "shouldInvite": false])
        let tabId = try XCTUnwrap(shown.controller.tabManager.activeOpenTabId)
        let space = try XCTUnwrap(shown.controller.tabManager.currentSpaceId)
        // A second space puts the spaces, the tab's drop zone, in the bottom bar.
        try shown.controller.createSpace(name: "T", icon: "", color: "#5865f2", isPrivate: false, targetProfileId: nil)
        shown.controller.switchToSpace(space)
        // Measured once the space switch has settled: the rows move while it plays.
        try await idle(shown)
        var found: [String: Any]?
        _ = await pollUntil {
            found = try? await shown.evaluate(.rowAndSpaceIcons, tabId.uuidString) as? [String: Any]
            return found != nil
        }
        let row = try XCTUnwrap(found, "no row for the tab, or no spaces in the bottom bar")
        let x = try XCTUnwrap(row["x"] as? Double), y = try XCTUnwrap(row["y"] as? Double)
        let zone = try XCTUnwrap(row["zone"] as? [Double])
        let start = ContinuousClock.now
        try shown.mouse(.leftMouseDown, x: x, y: y)
        for step in [3.0, 8, 14, 20] { try shown.mouse(.leftMouseDragged, x: x, y: y + step) }
        defer { try? shown.mouse(.leftMouseUp, x: x, y: y + 20) }
        let played = try await sample(shown, NSRect(x: zone[0], y: zone[1], width: zone[2], height: zone[3]).insetBy(dx: -2, dy: -2), since: start)
        let opened = (try await shown.evaluate(.exists, ".space-icons.drag-active")) as? Bool
        XCTAssertEqual(opened, true, "the drag opened no drop zone")
        let started = try XCTUnwrap(played.started, "the drag started no display link")
        XCTAssertLessThan(started, .milliseconds(100), "the display link started late")
        XCTAssertGreaterThanOrEqual(played.looks - 2, 3, "\(played.looks) distinct looks of the drop zone, no keyframes between")
        XCTAssertEqual(played.gaps, 0, "the display link stopped in the middle of the keyframes")
    }

    /// The history view lists the profile's visits, and draws them.
    func testHistoryShowsItsVisits() async throws {
        let shown = try await show()
        defer { shown.close() }
        let history = try XCTUnwrap(shown.controller.profileContext?.history)
        try history.recordVisit(url: "https://a.example/one", title: "Alpha page")
        try history.recordVisit(url: "https://b.example/two", title: "Beta page")
        shown.controller.bridgeRouter.send(event: "openHistory", data: [:])
        var label: [String: Any]?
        let listed = await pollUntil {
            label = try? await shown.evaluate(.labelRect, "Alpha page") as? [String: Any]
            return label != nil
        }
        XCTAssertTrue(listed, "the history view never listed the visit")
        let box = try XCTUnwrap(label)
        let rect = NSRect(
            x: try XCTUnwrap(box["x"] as? Double), y: try XCTUnwrap(box["y"] as? Double),
            width: try XCTUnwrap(box["width"] as? Double), height: try XCTUnwrap(box["height"] as? Double)
        )
        // Text drawn in the row's label leaves many shades; a blank view leaves one.
        _ = await pollUntil { shown.shades(rect) > 8 }
        let shades = shown.shades(rect)
        XCTAssertGreaterThan(shades, 8, "the visit's label is blank: \(shades) shades in \(rect)")
    }

    /// Clear browsing data opens as the window's modal dialog, and draws.
    func testClearBrowsingDataOpensAsAModal() async throws {
        let shown = try await show()
        defer { shown.close() }
        shown.controller.bridgeRouter.send(event: "openClearBrowsingData", data: [:])
        var found: [String: Any]?
        let opened = await pollUntil {
            found = try? await shown.evaluate(.openDialog) as? [String: Any]
            return found != nil
        }
        XCTAssertTrue(opened, "no open dialog")
        let box = try XCTUnwrap(found)
        XCTAssertEqual(box["modal"] as? Bool, true, "the dialog is not modal")
        let rect = NSRect(
            x: try XCTUnwrap(box["x"] as? Double), y: try XCTUnwrap(box["y"] as? Double),
            width: try XCTUnwrap(box["width"] as? Double), height: try XCTUnwrap(box["height"] as? Double)
        )
        let drawn = await pollUntil { shown.shades(rect) > 8 }
        XCTAssertTrue(drawn, "the dialog is blank: \(shown.shades(rect)) shades in \(rect)")
    }

    /// What's New reads the bundled release notes with fetch, through the view's loader, and opens with their version.
    func testWhatsNewReadsItsReleaseNotes() async throws {
        let shown = try await show()
        defer { shown.close() }
        _ = try await shown.evaluate(.fetchReleaseNotes)
        var version: String?
        _ = await pollUntil {
            version = try? await shown.evaluate(.releaseNotesVersion) as? String
            return version != nil
        }
        let notes = try XCTUnwrap(version, "the fetch never settled")
        XCTAssertFalse(notes.isEmpty || notes.hasPrefix("error"), "the release notes did not load: \(notes)")
        shown.controller.bridgeRouter.send(event: "openWhatsNew", data: ["version": notes, "automatic": false])
        var shownVersion: String?
        _ = await pollUntil {
            shownVersion = try? await shown.evaluate(.text, ".release-version") as? String
            return shownVersion != nil
        }
        XCTAssertTrue(shownVersion?.contains(notes) == true, "the sheet shows \(String(describing: shownVersion)), not \(notes)")
    }

    /// The settings' switches show the state script gives them: a checked one fills with the accent, an unchecked one
    /// stays grey. The general section opens with switches on.
    func testSettingsSwitchesShowTheirState() async throws {
        let shown = try await show()
        defer { shown.close() }
        shown.controller.bridgeRouter.send(event: "openSettings", data: [:])
        var tracks: [[String: Any]] = []
        let opened = await pollUntil {
            tracks = (try? await shown.evaluate(.toggles)) as? [[String: Any]] ?? []
            return tracks.contains { $0["checked"] as? Bool == true }
        }
        XCTAssertTrue(opened, "the settings show no checked switch: \(tracks)")
        _ = await pollUntil { !shown.chrome.isLinkRunning }
        for track in tracks {
            let checked = try XCTUnwrap(track["checked"] as? Bool)
            let x = try XCTUnwrap(track["x"] as? Double), y = try XCTUnwrap(track["y"] as? Double)
            let height = try XCTUnwrap(track["height"] as? Double)
            // Beside the knob: on the left when checked, on the right when not.
            let fill = try XCTUnwrap(shown.pixel(checked ? x + 4 : x + 28, y + height / 2))
            let saturation = max(fill[0], fill[1], fill[2]) - min(fill[0], fill[1], fill[2])
            if checked {
                XCTAssertGreaterThan(saturation, 60, "a checked switch at \(x), \(y) is not filled with the accent: \(fill)")
            } else {
                XCTAssertLessThan(saturation, 30, "an unchecked switch at \(x), \(y) shows a color: \(fill)")
            }
        }
    }

    /// The pointer over a tab, a button, the sidebar's resize handle, the content, then the command bar's field: the view
    /// takes the cursor the CSS of the element under the pointer asks for, `auto` read as Chrome does (an I-beam over a
    /// field), and gives the content's back. A test host is not the active app, so tracking areas stay off: the moves go to
    /// the window, then to the view as its tracking area would.
    func testCursorFollowsThePointer() async throws {
        let shown = try await show()
        defer { shown.close() }
        var tabs: [UUID] = []
        for _ in 0..<12 { tabs += [try XCTUnwrap(shown.controller.createTabStateFirst(url: URL(string: "about:blank"), activate: false)?.id)] }
        // Below the default browser drawer, which covers the first rows of the list in a test host.
        let row = "[data-tab-id=\"\(tabs[10].uuidString)\"]"
        _ = await pollUntil { (try? await shown.evaluate(.exists, row)) as? Bool == true }
        _ = await pollUntil { !shown.chrome.isLinkRunning }
        let window = try XCTUnwrap(shown.controller.window)
        func point(_ selector: String) async throws -> NSPoint {
            let found = try await shown.evaluate(.center, selector)
            let rect = try XCTUnwrap(found as? [String: Any], "nothing matches \(selector)")
            return NSPoint(x: try XCTUnwrap(rect["x"] as? Double), y: try XCTUnwrap(rect["y"] as? Double))
        }
        /// Moves the pointer to `point`: the cursor the view set, and the one Chrome shows for the element under it.
        func move(to point: NSPoint) async throws -> (shown: NSCursor, expected: NSCursor, element: String) {
            let event = try XCTUnwrap(NSEvent.mouseEvent(
                with: .mouseMoved, location: shown.chrome.convert(point, to: nil), modifierFlags: [],
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil, eventNumber: 0,
                clickCount: 0, pressure: 0
            ))
            NSApp.sendEvent(event)
            shown.chrome.mouseMoved(with: event)
            // The move's cursor comes with the frame or the task due now it waits for, not with a later timer's.
            _ = await pollUntil { !shown.chrome.isLinkRunning && (shown.chrome.timer == nil || shown.chrome.timerDeadline > StitchPageRef.now + 50_000_000) }
            guard shown.chrome.takesPoint(point) else { return (NSCursor.current, .arrow, "content") }
            let hit = try await shown.evaluate(.elementAt, point.x, point.y) as? [Any]
            let css = hit?[1] as? String ?? ""
            let expected: NSCursor = switch css {
            case "pointer": .pointingHand
            case "text": .iBeam
            case "col-resize", "ew-resize": .columnResize
            case "auto": hit?[2] as? Bool == true ? .iBeam : .arrow
            default: .arrow
            }
            return (NSCursor.current, expected, "\(hit?[0] ?? "nothing") \(css)")
        }

        for selector in [row, "button.nav-btn", ".sidebar-resize-handle"] {
            let step = try await move(to: try await point(selector))
            XCTAssertEqual(step.shown, step.expected, "over \(selector), \(step.element)")
        }
        let content = try await move(to: NSPoint(x: 900, y: 650))
        XCTAssertEqual(content.element, "content")
        XCTAssertEqual(content.shown, .arrow, "the chrome's cursor stays over the content")

        shown.controller.openLocation(nil)
        let opened = await pollUntil { (try? await shown.evaluate(.activeElementName)) as? String == "input" }
        XCTAssertTrue(opened, "the command bar has no field")
        // The window is not key in a test host: the field holds the focus, but `:focus` does not match.
        let field = try await move(to: try await point("input.command-bar-input"))
        XCTAssertEqual(field.expected, .iBeam, "over the command bar's field, \(field.element)")
        XCTAssertEqual(field.shown, .iBeam, "over the command bar's field, \(field.element)")
    }

    /// A pointer resting on a closed favorite opens its glance: the card in the chrome, the tab's page woken over the
    /// card's slot once its intro ends, and both stay while the pointer stays.
    func testGlanceShowsAClosedFavoritesPageWhileThePointerRests() async throws {
        let shown = try await show()
        defer { shown.close() }
        shown.controller.bridgeRouter.send(event: "defaultBrowserStatusLoaded", data: ["isDefault": true, "shouldInvite": false])
        // The window's full setup wires these; the harness boots without it.
        shown.controller.setupTabDock()
        shown.controller.setupTabGlance()
        let favorite = try XCTUnwrap(shown.controller.tabManager.activeOpenTabId)
        shown.controller.bookmarkCurrentTab(nil)
        _ = shown.controller.createTabStateFirst(url: URL(string: "about:blank"))
        shown.controller.closeTabStateFirst(id: favorite)
        func rect(_ selector: String) async throws -> NSRect? {
            let found = try await shown.evaluate(.rectList, selector) as? [Double]
            return found.map { NSRect(x: $0[0], y: $0[1], width: $0[2], height: $0[3]) }
        }
        var tile: NSRect?
        _ = await pollUntil {
            tile = try? await rect(".bookmark-tile.closed")
            return tile != nil
        }
        // Hovered once the sidebar settled: a row still moving would carry the tile from under the pointer.
        try await idle(shown)
        tile = try await rect(".bookmark-tile.closed")
        let point = try XCTUnwrap(tile, "no closed favorite tile")
        let window = try XCTUnwrap(shown.controller.window)
        let event = try XCTUnwrap(NSEvent.mouseEvent(
            with: .mouseMoved, location: shown.chrome.convert(NSPoint(x: point.midX, y: point.midY), to: nil), modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil, eventNumber: 0,
            clickCount: 0, pressure: 0
        ))
        NSApp.sendEvent(event)
        shown.chrome.mouseMoved(with: event)
        let opened = await pollUntil(timeout: 3) { shown.controller.tabGlance.engineId == favorite }
        XCTAssertTrue(opened, "no glance of the favorite; the chrome asked: \(shown.actions.map(\.action).filter { $0.contains("Glance") || $0.contains("Zone") })")
        try await Task.sleep(for: .seconds(1))
        XCTAssertEqual(shown.controller.tabGlance.engineId, favorite, "the glance closed under a resting pointer: \(shown.actions.map(\.action).filter { $0.contains("Glance") })")
        let card = (try await shown.evaluate(.exists, ".tab-preview-card.glance")) as? Bool
        XCTAssertEqual(card, true, "the chrome shows no glance card")
        let page = try XCTUnwrap(shown.controller.tabManager.engineTab(for: favorite)?.view.superview)
        XCTAssertFalse(page.isHidden, "the favorite's page is not shown over the card")
        let slotRect = try await rect(".tab-glance-page")
        let slot = try XCTUnwrap(slotRect, "no page slot in the card")
        let shownSlot = shown.chrome.convert(page.frame, from: page.superview)
        XCTAssertEqual(shownSlot.minX, slot.minX, accuracy: 1, "the page sits off its slot: \(shownSlot) for \(slot)")
        XCTAssertEqual(shownSlot.minY, slot.minY, accuracy: 1, "the page sits off its slot: \(shownSlot) for \(slot)")
    }

    /// The address in the page toolbar changes: the mutations reach an observer of the toolbar, as they reach the one
    /// that balances the address against the buttons beside it.
    func testToolbarMutationsReachAnObserver() async throws {
        let shown = try await show(layout: TabLayout(position: .right, address: .page), url: URL(string: "about:blank"))
        defer { shown.close() }
        let observing = await pollUntil {
            (try? await shown.evaluate(.observeToolbar)) as? Bool == true
        }
        XCTAssertTrue(observing, "no page toolbar")
        // The balance lands with the observer's first callback, after the frame that laid the toolbar out.
        let balanced = await pollUntil {
            (try? await shown.evaluate(.exists, ".page-toolbar [style*=\"--address-balance\"]")) as? Bool == true
        }
        XCTAssertTrue(balanced, "the toolbar never balanced its address")
        let tabId = try XCTUnwrap(shown.controller.tabManager.activeOpenTabId)
        shown.controller.enqueueVisibleTabUpdate(shown.controller.updateRuntimeTab(id: tabId) { $0.url = URL(string: "https://a.example/") })
        let observed = await pollUntil {
            let text = try? await shown.evaluate(.text, ".page-toolbar .url-trigger") as? String
            let count = try? await shown.evaluate(.mutations) as? Int
            return text?.contains("a.example") == true && (count ?? 0) > 0
        }
        XCTAssertTrue(observed, "the address changed without a mutation record, or did not change")
    }

    /// A chrome page that fails, here destroyed under the view, gives way to a new one, which boots with the window's
    /// state and draws: the window never stays frozen on its last frame.
    func testAFailedChromePageLoadsAgainWithTheWindowState() async throws {
        let shown = try await show()
        defer { shown.close() }
        shown.controller.didCompleteSessionRestore = true
        let failed = try XCTUnwrap(shown.chrome.page).handle
        XCTAssertEqual(stitch_page_destroy(failed), StitchStatus.ok)
        shown.actions.removeAll()
        shown.chrome.schedule()
        let booted = await pollUntil { shown.actions.contains { $0.action == "initialStateApplied" } }
        XCTAssertTrue(booted, "the new page never applied the window's state")
        XCTAssertNotEqual(shown.chrome.page?.handle, failed)
        XCTAssertFalse(shown.chrome.failed)
        let frames = shown.chrome.frames
        let drawn = await pollUntil { shown.chrome.frames > frames && !shown.chrome.isLinkRunning }
        XCTAssertTrue(drawn, "the new page drew no frame")
        XCTAssertEqual(shown.controller.chromeReloadAttempts.count, 1)
    }

    /// A chrome script that grows without bound is stopped at the page's heap limit, the app goes on, and a new page
    /// takes the stopped one's place with the window's state.
    func testAChromeScriptOutOfMemoryLoadsTheChromeAgain() async throws {
        let shown = try await show()
        defer { shown.close() }
        shown.controller.didCompleteSessionRestore = true
        let stopped = try XCTUnwrap(shown.chrome.page).handle
        shown.actions.removeAll()
        let message: [String: Any] = ["event": "probeEval", "probe": "\(Probe.exhaustHeap)", "arguments": []]
        shown.chrome.deliver(try JSONSerialization.data(withJSONObject: message))
        let booted = await pollUntil { shown.actions.contains { $0.action == "initialStateApplied" } }
        XCTAssertTrue(booted, "no new page applied the window's state")
        XCTAssertNotEqual(shown.chrome.page?.handle, stopped)
        XCTAssertEqual(shown.controller.chromeReloadAttempts.count, 1)
    }

    /// Every element of the chrome's accessibility tree under `element`, the ignored ones left out as AppKit hands them.
    private static func accessibilityTree(_ element: NSAccessibilityElement) -> [NSAccessibilityElement] {
        [element] + (element.accessibilityChildren() ?? []).compactMap { $0 as? NSAccessibilityElement }.flatMap(accessibilityTree)
    }

    /// An assistive app reads and drives the chrome through the macOS accessibility API as it did the WebKit chrome:
    /// no tree is kept until one asks; then every control shown has a role and a name, the sidebar's tabs are an
    /// outline whose active row is selected, the element with the keyboard focus follows Tab, a hit test finds the
    /// control under a point, and a press acts.
    func testAssistiveAppsReadAndDriveTheChrome() async throws {
        let shown = try await show()
        defer { shown.close() }
        try shown.mouse(.mouseMoved, x: 120, y: 200)
        _ = await pollUntil { !shown.chrome.isLinkRunning }
        XCTAssertNil(shown.chrome.accessibility, "the chrome kept an accessibility tree before any assistive app asked")

        let root = try XCTUnwrap(shown.chrome.accessibilityChildren()?.first as? NSAccessibilityElement)
        XCTAssertEqual(root.accessibilityRole()?.rawValue, "AXWebArea")
        XCTAssertTrue(root.accessibilityParent() as? ChromeView === shown.chrome)
        let window = try XCTUnwrap(shown.chrome.window)
        let elements = Self.accessibilityTree(root)
        let controls: Set<NSAccessibility.Role> = [.button, .checkBox, .radioButton, .textField, .popUpButton, .link, .menuItem, .comboBox]
        let shownControls = elements.filter { element in
            element.accessibilityRole().map(controls.contains) == true && element.accessibilityFrame().intersects(window.frame)
                && element.accessibilityFrame().width > 1
        }
        XCTAssertGreaterThan(shownControls.count, 5, "the chrome shows its controls")
        let unnamed = shownControls.filter { ($0.accessibilityLabel() ?? "").trimmingCharacters(in: .whitespaces).isEmpty }
        XCTAssertEqual(unnamed.map { "\($0.accessibilityRole()?.rawValue ?? "") at \($0.accessibilityFrame())" }, [], "controls with no name")

        // The sidebar's outlines (pinned and open tabs) hold the tab rows; the active one is selected.
        let rows = elements.filter { $0.accessibilityRole() == .outline }
            .flatMap { ($0.accessibilityRows() ?? []).compactMap { $0 as? NSAccessibilityElement } }
        XCTAssertTrue(rows.contains { $0.accessibilitySubrole() == .outlineRow && $0.isAccessibilitySelected() }, "no selected tab row")

        // The press of the new tab row, found by a hit test at its center, creates a tab.
        let centerValue = try await shown.evaluate(.center, ".new-tab-row")
        let center = try XCTUnwrap(centerValue as? [String: Double])
        let point = window.convertPoint(toScreen: shown.chrome.convert(NSPoint(x: center["x"] ?? 0, y: center["y"] ?? 0), to: nil))
        var hit = shown.chrome.accessibilityHitTest(point) as? NSAccessibilityElement
        while let element = hit, element.accessibilityRole() != .button { hit = element.accessibilityParent() as? NSAccessibilityElement }
        let button = try XCTUnwrap(hit, "the hit test found no button under the new tab row")
        XCTAssertTrue(button.accessibilityFrame().contains(point))
        shown.actions.removeAll()
        XCTAssertTrue(button.accessibilityPerformPress())
        let created = await pollUntil { shown.actions.contains { $0.action == "createTab" } }
        XCTAssertTrue(created, "the press created no tab")
        // The command bar the new tab opens comes as a host event, a frame after the press: Escape waits for its focus.
        let opened = await pollUntil { (try? await shown.evaluate(.activeElementRect)) as? [Double] != nil }
        XCTAssertTrue(opened, "the new tab opened no command bar")
        try shown.key("\u{1b}", 53)
        // Closing the command bar hands the focus to the tab's content, a frame later.
        let handedOff = await pollUntil { window.firstResponder !== shown.chrome }
        XCTAssertTrue(handedOff, "Escape left the focus in the chrome")

        // The focused element is the page's focused element, and follows Tab.
        window.makeFirstResponder(shown.chrome)
        var focusedFrames: [NSRect] = []
        for _ in 0..<2 {
            try shown.key("\t", 48)
            let followed = await pollUntil {
                guard let rect = try? await shown.evaluate(.activeElementRect) as? [Double],
                      let focused = shown.chrome.accessibilityFocusedUIElement as? NSAccessibilityElement, focused.isAccessibilityFocused()
                else { return false }
                let expected = window.convertToScreen(shown.chrome.convert(NSRect(x: rect[0], y: rect[1], width: rect[2], height: rect[3]), to: nil))
                let frame = focused.accessibilityFrame()
                guard abs(frame.minX - expected.minX) < 1, abs(frame.minY - expected.minY) < 1, abs(frame.width - expected.width) < 1 else { return false }
                focusedFrames.append(frame)
                return true
            }
            XCTAssertTrue(followed, "the focused element did not follow the page's focus")
        }
        XCTAssertEqual(Set(focusedFrames.map { "\($0)" }).count, 2, "Tab did not move the focused element")
    }
}
