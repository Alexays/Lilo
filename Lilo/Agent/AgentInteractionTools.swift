import AppKit
import ImageIO
import UniformTypeIdentifiers
import WebKit

/// Input, screenshots, capture and the other tools beyond tabs and page reading.
@MainActor
enum AgentInteractionTools {
    static let definitions: [[String: Any]] = [
        AgentTools.tool("computer", """
            Mouse and keyboard in a tab, plus screenshots. Coordinates are pixels of a plain screenshot, the viewport \
            at one pixel per point, origin top left; a fullPage, fullResolution or element screenshot keeps that frame \
            and says how its own pixels map to it. Click on an element's center: take a screenshot first to find it, \
            or pass `ref` instead. Lilo's agent cursor never shows in screenshots.
            Actions: left_click, right_click, double_click, triple_click, type, insert_text, key, screenshot, wait, \
            scroll, left_click_drag, zoom, scroll_to, hover. insert_text puts text at the caret in one go, as the text \
            system does, with no key presses and the clipboard left alone: the way for long or multi-line text in a \
            rich editor; type sends real keys, for pages that listen to them. Both need a focused text field: click it \
            first. key presses keys wherever the focus is. A click or hover says what it landed on.
            A click or Enter on a control that sends, pays, buys, orders, deletes, transfers, publishes or signs up \
            first waits up to 45 s for the user's approval in Lilo; refused or unanswered, it fails with [needs_user]: \
            ask the user to do it or allow it. A click or key returns once the requests it started end, up to 10 s, and \
            names those still running: leaving the page then may cancel them. An action that can change the page \
            ends its reply with what changed: the page's new URL, or a diff of its elements added, removed and \
            changed, so read_page is only needed for detail.
            """, [
                "action": ["type": "string", "enum": ["left_click", "right_click", "double_click", "triple_click", "type", "insert_text", "key",
                                                      "screenshot", "wait", "scroll", "left_click_drag", "zoom", "scroll_to", "hover"]],
                "coordinate": ["type": "array", "items": ["type": "number"], "description": "(x, y) for clicks, scroll, hover, and the end of a drag."],
                "ref": AgentTools.prop("string", "An element ref from read_page or find, instead of coordinate; for screenshot, the element to capture."),
                "selector": AgentTools.prop("string", "screenshot: a CSS selector of the element to capture, instead of ref."),
                "margin": AgentTools.prop("number", "screenshot of an element: CSS pixels kept around it, 0 by default."),
                "fullPage": AgentTools.prop("boolean", "screenshot: the whole page, lazy content loaded, without resizing the viewport."),
                "fullResolution": AgentTools.prop("boolean", "screenshot: at the page's device pixel ratio instead of one pixel per point."),
                "savePath": AgentTools.prop("string", "screenshot: an absolute .png path to write it to, folders created; the reply gives the path, not the image."),
                "text": AgentTools.prop("string", "The text to type or insert, or for key the keys: space separated, modifiers joined by + (cmd+a, Return)."),
                "modifiers": AgentTools.prop("string", "Modifier keys held during a click, joined by + (cmd, shift, alt, ctrl)."),
                "scroll_direction": ["type": "string", "enum": ["up", "down", "left", "right"]],
                "scroll_amount": AgentTools.prop("number", "Wheel ticks, 3 by default."),
                "start_coordinate": ["type": "array", "items": ["type": "number"], "description": "(x, y) where a drag starts."],
                "region": ["type": "array", "items": ["type": "number"], "description": "(x0, y0, x1, y1) to zoom on."],
                "duration": AgentTools.prop("number", "Seconds to wait, at most 10."),
                "repeat": AgentTools.prop("number", "How many times to press the keys of a key action."),
                "tabId": AgentTools.prop("number", "The tab.")
            ], required: ["action", "tabId"]),
        AgentTools.tool("resize_window", """
            Set the size of a tab's viewport, to test a layout at another width (1280x800 until set). Lilo's own window \
            does not change. The size stays through navigations until the tab leaves your group.
            """, [
                "width": AgentTools.prop("number", "Width in pixels."), "height": AgentTools.prop("number", "Height in pixels."),
                "tabId": AgentTools.prop("number", "The tab.")
            ], required: ["width", "height", "tabId"]),
        AgentTools.tool("read_console_messages", "Console output of the tab's current page: logs, warnings, errors and uncaught exceptions.", [
            "tabId": AgentTools.prop("number", "The tab."),
            "onlyErrors": AgentTools.prop("boolean", "Only errors."),
            "pattern": AgentTools.prop("string", "Only messages containing this text."),
            "limit": AgentTools.prop("number", "Most recent messages to return, 50 by default, at most 200.")
        ], required: ["tabId"]),
        AgentTools.tool("read_network_requests", """
            Network requests of the tab, newest last: id, method, status, URL, then type, size and duration. Once a \
            devtools tool ran on the tab, they are the inspector's, under a line for each page load: the same ids, sizes \
            and timings as network_response, and requestId gives one in full, body included. Before, the size is the \
            Content-Length header.
            """, [
            "tabId": AgentTools.prop("number", "The tab."),
            "urlPattern": AgentTools.prop("string", "Only requests whose URL contains this text, as is: not a regex, unlike network_mock's."),
            "exclude": [
                "type": "array", "items": ["type": "string"],
                "description": "Leave out requests whose URL contains any of these texts, like [\"/node_modules/\", \"/@vite/\", \"/src/\"] for a dev server's modules."
            ],
            "requestId": AgentTools.prop("string", "One request in full, its id as a string: \"0.16620\"."),
            "limit": AgentTools.prop("number", "Most recent requests to return, 50 by default.")
        ], required: ["tabId"]),
        AgentTools.tool("file_upload", "Choose files for a file input, without a file panel. The user allows each file first.", [
            "paths": ["type": "array", "items": ["type": "string"], "description": "Absolute paths of the files."],
            "ref": AgentTools.prop("string", "The file input's ref."),
            "tabId": AgentTools.prop("number", "The tab.")
        ], required: ["paths", "ref", "tabId"]),
        AgentTools.tool("upload_image", "Drop an image on an element or set it on a file input: a screenshot by imageId, or a file by path.", [
            "imageId": AgentTools.prop("string", "The id of a screenshot taken with computer."),
            "path": AgentTools.prop("string", "An absolute path to an image file, which the user allows first."),
            "ref": AgentTools.prop("string", "The target element's ref."),
            "coordinate": ["type": "array", "items": ["type": "number"], "description": "(x, y) of the target instead of ref."],
            "filename": AgentTools.prop("string", "The file name the page sees."),
            "tabId": AgentTools.prop("number", "The tab.")
        ], required: ["tabId"]),
        AgentTools.tool("gif_creator", """
            Record the actions in a tab as an animated GIF: start_recording, then act, then stop_recording and export, \
            which saves it to the Downloads folder and ends the recording, freeing its frames. clear drops the frames.
            """, [
                "action": ["type": "string", "enum": ["start_recording", "stop_recording", "export", "clear"]],
                "filename": AgentTools.prop("string", "File name for export."),
                "tabId": AgentTools.prop("number", "The tab.")
            ], required: ["action", "tabId"]),
        AgentTools.tool("browser_batch", "Run several tool calls in order in one round trip, stopping at the first error.", [
            "actions": ["type": "array", "description": "Each item is {name, input}: a tool name and its arguments.",
                        "items": ["type": "object", "properties": ["name": ["type": "string"], "input": ["type": "object"]], "required": ["name", "input"]]]
        ], required: ["actions"]),
        AgentTools.tool("run", """
            Run a JavaScript program that calls the other tools itself: loops and branches over many steps in one \
            round trip. `await tool(name, input)` returns that tool's text (JSON.parse it where the tool answers JSON) \
            and throws its error. The program runs in a blank page of its own, apart from your tabs, so it outlives \
            their navigations: reach a page with tool("javascript_tool", ...), tool("get_page_text", ...) and the like. \
            At most 200 tool calls, and 55 s unless timeout says otherwise. Returns the program's return value, as \
            JSON for an object, and how many tools it called; images are left out. The tools it calls ask the user as \
            they would alone; its own code is not asked about, so never use it to do what the user denied.
            """, [
                "code": AgentTools.prop("string", """
                    The body of an async function: await and return work. For example: for (const u of urls) \
                    { await tool('navigate', {tabId: 1, url: u}); out.push(await tool('get_page_text', {tabId: 1})) } return out
                    """),
                "timeout": AgentTools.prop("number", "Seconds before the run is stopped, 55 by default, up to 600. Past 60 s your MCP client may stop waiting first, unless it takes progress notifications.")
            ], required: ["code"]),
        AgentTools.tool("list_profiles", """
            Lilo's profiles, each with its own cookies and sign-ins. Your tabs run in the one marked current: by default \
            the ephemeral Agents profile, signed in nowhere and wiped after the last agent in it. usedByUser marks the \
            profile the user works in now, where their sign-ins are.
            """, [:]),
        AgentTools.tool("switch_profile", """
            Move your tabs to another profile, to act with its sign-ins: they reload there. Other agents stay in \
            their own profile. The user allows each profile once.
            """, ["profile": AgentTools.prop("string", "The profile's name or id, from list_profiles.")], required: ["profile"]),
        AgentTools.tool("reset_profile", """
            Start over signed in nowhere: wipes the ephemeral Agents profile (cookies, storage, cache, history) and reloads \
            your tabs. Only that profile, never one of the user's; refused while another agent has tabs in it, unless wait \
            lets it finish first.
            """, ["wait": AgentTools.prop("number", "Seconds to wait for other agents to close their tabs, up to 600 (default 0).")])
    ]

    static func call(
        _ name: String, arguments: [String: Any], session: AgentSession, control: AgentControl
    ) async throws -> [AgentContent]? {
        switch name {
        case "file_upload":
            let (tab, view, _) = try await control.agentTab(arguments["tabId"], session: session)
            let urls = (arguments["paths"] as? [String] ?? []).map { URL(fileURLWithPath: $0) }
            guard !urls.isEmpty else { throw AgentToolError("paths is required") }
            if let missing = urls.first(where: { !FileManager.default.fileExists(atPath: $0.path) }) {
                throw AgentToolError("No file at \(missing.path)")
            }
            var files: [[String: Any]] = []
            for url in urls {
                let file = try await control.approveUpload(url, tabId: tab.id, view: view, session: session)
                guard let data = FileManager.default.contents(atPath: file.path) else { throw AgentToolError("Cannot read \(file.path)") }
                files.append(["name": file.lastPathComponent, "type": UTType(filenameExtension: file.pathExtension)?.preferredMIMEType ?? "", "base64": data.base64EncodedString()])
            }
            var target: [String: Any] = ["files": files, "input": true]
            if let ref = arguments["ref"] as? String { target["ref"] = ref } else { target.merge(try await cssPoint(arguments, view: view)) { $1 } }
            return [.text(try await AgentStitch.withDelta(view) { try await $0.page("dropFile", target) as? String ?? "" })]
        case "upload_image":
            let (tab, view, _) = try await control.agentTab(arguments["tabId"], session: session)
            let data: Data
            if let id = arguments["imageId"] as? String {
                guard let shot = control.screenshots.first(where: { $0.id == id }) else { throw AgentToolError("No screenshot \(id)") }
                data = shot.png
            } else if let path = arguments["path"] as? String, FileManager.default.fileExists(atPath: path) {
                let file = try await control.approveUpload(URL(fileURLWithPath: path), tabId: tab.id, view: view, session: session)
                guard let contents = FileManager.default.contents(atPath: file.path) else { throw AgentToolError("Cannot read \(path)") }
                data = contents
            } else {
                throw AgentToolError("Pass imageId or a readable path")
            }
            let filename = arguments["filename"] as? String ?? (arguments["path"] as? String).map { ($0 as NSString).lastPathComponent } ?? "image.png"
            let type = UTType(filenameExtension: (filename as NSString).pathExtension)?.preferredMIMEType ?? "image/png"
            var target: [String: Any] = ["files": [["name": filename, "type": type, "base64": data.base64EncodedString()]]]
            if let ref = arguments["ref"] as? String { target["ref"] = ref } else { target.merge(try await cssPoint(arguments, view: view)) { $1 } }
            return [.text(try await AgentStitch.withDelta(view) { try await $0.page("dropFile", target) as? String ?? "" })]
        case "gif_creator":
            let (tab, view, _) = try await control.agentTab(arguments["tabId"], session: session)
            switch arguments["action"] as? String {
            case "start_recording":
                control.recordings[tab.id] = []
                control.recordingTabs.insert(tab.id)
                await recordFrame(view, tabId: tab.id, control: control)
                return [.text("Recording started")]
            case "stop_recording":
                control.recordingTabs.remove(tab.id)
                return [.text("Recording stopped with \(control.recordings[tab.id]?.count ?? 0) frames")]
            case "clear":
                control.recordings[tab.id] = nil
                control.recordingTabs.remove(tab.id)
                return [.text("Frames cleared")]
            case "export":
                guard let frames = control.recordings[tab.id], !frames.isEmpty else { throw AgentToolError("Nothing recorded: start_recording first") }
                let filename = arguments["filename"] as? String
                let url = try await Task.detached { try exportGIF(frames, filename: filename) }.value
                control.recordings[tab.id] = nil
                control.recordingTabs.remove(tab.id)
                return [.text("Saved \(frames.count) frames to \(url.path)")]
            default:
                throw AgentToolError("action must be start_recording, stop_recording, export or clear")
            }
        case "browser_batch":
            var content: [AgentContent] = []
            for (index, action) in (arguments["actions"] as? [[String: Any]] ?? []).enumerated() {
                let tool = action["name"] as? String ?? ""
                guard tool != "browser_batch" else { throw AgentToolError("browser_batch cannot be nested") }
                try Task.checkCancellation()
                do {
                    content += try await AgentTools.call(tool, arguments: action["input"] as? [String: Any] ?? [:], session: session, control: control)
                } catch {
                    let done = content.compactMap { if case .text(let text) = $0 { text } else { nil } }.joined(separator: "\n")
                    throw AgentToolError("\(done)\nAction \(index + 1) (\(tool)) failed: \(error.localizedDescription)", code: (error as? AgentToolError)?.code, consent: (error as? AgentToolError)?.consent)
                }
            }
            return content
        case "run":
            return [.text(try await run(arguments["code"] as? String ?? "", session: session, control: control))]
        case "list_profiles":
            return [.text(AgentTools.json(try control.profileList(for: session)))]
        case "reset_profile":
            return [.text(try await control.resetProfile(for: session, wait: arguments["wait"]))]
        case "switch_profile":
            return [.text(try await control.switchProfile(arguments["profile"] as? String ?? "", for: session))]
        // Claude in Chrome's browser pickers: not listed (Lilo is the one browser), answered for a client that calls them anyway.
        case "list_connected_browsers":
            return [.text(AgentTools.json([["deviceId": "lilo", "name": "Lilo", "isCurrent": true]]))]
        case "select_browser", "switch_browser":
            return [.text("Connected to Lilo")]
        default:
            return nil
        }
    }

    /// How long a click or key waits for the requests it started to end.
    static var requestWait = Duration.seconds(10)

    /// The computer actions that can change the page, whose replies carry the structure delta.
    static let deltaActions: Set<String> = ["left_click", "right_click", "double_click", "triple_click", "hover",
        "type", "insert_text", "key", "scroll", "left_click_drag", "scroll_to"]

    /// The program runs in a blank web view of its own: a runaway loop stalls only that page's process, killed
    /// when the run is stopped.
    private static func run(_ code: String, session: AgentSession, control: AgentControl) async throws -> String {
        let tools = RunTools(session: session, control: control)
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .nonPersistent()
        configuration.userContentController.addScriptMessageHandler(tools, contentWorld: .page, name: "liloRun")
        let webView = WKWebView(frame: .zero, configuration: configuration)
        defer { configuration.userContentController.removeAllScriptMessageHandlers() }
        let script = """
            const tool = (name, input = {}) => window.webkit.messageHandlers.liloRun.postMessage({ name, input })
            const value = await (async () => { \(code)
            })()
            return value === undefined ? 'undefined' : typeof value === 'string' ? value : JSON.stringify(value, null, 2)
            """
        do {
            let value = try await withTaskCancellationHandler {
                try await webView.callAsyncJavaScript(script, contentWorld: .page)
            } onCancel: {
                Task { @MainActor in
                    tools.isStopped = true
                    let kill = NSSelectorFromString("_killWebContentProcessAndResetState")
                    if webView.responds(to: kill) { unsafe webView.perform(kill) }
                }
            }
            return "\(value as? String ?? "undefined")\n(\(tools.calls) tool calls)"
        } catch {
            let message = (error as NSError).userInfo["WKJavaScriptExceptionMessage"] as? String ?? error.localizedDescription
            throw AgentToolError("\(message)\n(\(tools.calls) tool calls)", code: tools.errorCode, consent: tools.errorConsent)
        }
    }

    /// Answers a run program's `tool(name, input)`.
    @MainActor
    private final class RunTools: NSObject, WKScriptMessageHandlerWithReply {
        static let limit = 200
        let session: AgentSession
        let control: AgentControl
        // The program's tools answer from WebKit callbacks, outside the run's task: they mark the run's call themselves.
        let sent = AgentCallSent.current
        var calls = 0
        var isStopped = false
        /// The code of the last tool error, kept for the run's own error when the program lets it through.
        var errorCode: String?
        /// The consent answer of the last tool error, kept the same way.
        var errorConsent: ConsentAnswer?

        init(session: AgentSession, control: AgentControl) {
            self.session = session
            self.control = control
        }

        func userContentController(
            _ userContentController: WKUserContentController, didReceive message: WKScriptMessage,
            replyHandler: @escaping @MainActor @Sendable (Any?, String?) -> Void
        ) {
            let body = message.body as? [String: Any]
            let name = body?["name"] as? String ?? ""
            guard !isStopped else { return replyHandler(nil, "The run was stopped") }
            guard name != "run" else { return replyHandler(nil, "run cannot be nested") }
            calls += 1
            guard calls <= Self.limit else { return replyHandler(nil, "run is capped at \(Self.limit) tool calls: split the work into several runs") }
            nonisolated(unsafe) let input = body?["input"] as? [String: Any] ?? [:]
            Task {
                do {
                    let content = try await AgentCallSent.$current.withValue(sent) {
                        unsafe try await AgentTools.call(name, arguments: input, session: session, control: control)
                    }
                    replyHandler(content.compactMap { if case .text(let text) = $0 { text } else { nil } }.joined(separator: "\n"), nil)
                } catch {
                    errorCode = (error as? AgentToolError)?.code ?? errorCode
                    errorConsent = (error as? AgentToolError)?.consent ?? errorConsent
                    replyHandler(nil, error.localizedDescription)
                }
            }
        }
    }

    /// The agent's `coordinate`, in points of the view, as CSS pixels of the page's viewport.
    private static func cssPoint(_ arguments: [String: Any], view: StitchTabView) async throws -> [String: Any] {
        guard let point = coordinate(arguments["coordinate"]) else { throw AgentToolError("ref or coordinate is required") }
        let width = try await AgentStitch.session(view).evaluate("innerWidth") as? Double ?? 0
        let zoom = width > 0 ? view.bounds.width / width : 1
        return ["x": point.x / zoom, "y": point.y / zoom]
    }

    static func recordFrame(_ view: StitchTabView, tabId: UUID, control: AgentControl) async {
        // One pixel per point, as screenshots: a Retina frame would be four times the memory for the same GIF.
        guard let frame = await view.snapshot(scale: 1) else { return }
        // A recording that never stops keeps only the latest frames, 256 MB of them at most.
        let limit = max(1, min(300, 256 * 1024 * 1024 / max(frame.bytesPerRow * frame.height, 1)))
        let count = control.recordings[tabId, default: []].count
        if count >= limit { control.recordings[tabId]?.removeFirst(count - limit + 1) }
        control.recordings[tabId, default: []].append(frame)
    }

    nonisolated private static func exportGIF(_ frames: [CGImage], filename: String?) throws -> URL {
        let downloads = BuildIdentity.defaultDownloadsDirectory
        var name = filename ?? "lilo-recording-\(Int(Date().timeIntervalSince1970)).gif"
        if !name.lowercased().hasSuffix(".gif") { name += ".gif" }
        let url = downloads.appending(path: (name as NSString).lastPathComponent)
        try? FileManager.default.createDirectory(at: downloads, withIntermediateDirectories: true)
        guard let destination = CGImageDestinationCreateWithURL(url as CFURL, UTType.gif.identifier as CFString, frames.count, nil) else {
            throw AgentToolError("Could not write \(url.path)")
        }
        CGImageDestinationSetProperties(destination, [kCGImagePropertyGIFDictionary: [kCGImagePropertyGIFLoopCount: 0]] as CFDictionary)
        let delay = [kCGImagePropertyGIFDictionary: [kCGImagePropertyGIFDelayTime: 0.5]] as CFDictionary
        for frame in frames { CGImageDestinationAddImage(destination, frame, delay) }
        guard CGImageDestinationFinalize(destination) else { throw AgentToolError("Could not write \(url.path)") }
        return url
    }

    nonisolated static func scaled(_ image: CGImage, width: Int, height: Int) -> CGImage? {
        guard width >= 1, height >= 1 else { return nil }
        if image.width == width, image.height == height { return image }
        guard let space = CGColorSpace(name: CGColorSpace.sRGB),
              let context = unsafe CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0, space: space,
                                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        context.interpolationQuality = .high
        context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
        return context.makeImage()
    }

    nonisolated static func png(_ image: CGImage) -> Data? {
        let data = NSMutableData()
        guard let destination = CGImageDestinationCreateWithData(data as CFMutableData, UTType.png.identifier as CFString, 1, nil) else { return nil }
        CGImageDestinationAddImage(destination, image, nil)
        return CGImageDestinationFinalize(destination) ? data as Data : nil
    }

    /// Nil past a million pixels either way, which no viewport has and which would trap converting to Int.
    static func coordinate(_ value: Any?) -> CGPoint? {
        guard let pair = value as? [NSNumber], pair.count == 2, pair.allSatisfy({ abs($0.doubleValue) < 1_000_000 }) else { return nil }
        return CGPoint(x: pair[0].doubleValue, y: pair[1].doubleValue)
    }

    /// Finite only: a string like "nan" or "1e999" parses, and traps where it becomes an Int or a Duration.
    static func number(_ value: Any?) -> Double? {
        ((value as? NSNumber)?.doubleValue ?? (value as? String).flatMap(Double.init)).flatMap { $0.isFinite ? $0 : nil }
    }
}
