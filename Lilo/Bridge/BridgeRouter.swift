import Foundation
import LiloCore
import OSLog

/// Routes incoming bridge messages from the Svelte chrome to the appropriate handler.
/// Also provides the Swift-to-Svelte communication channel.
@MainActor
final class BridgeRouter: NSObject {

    nonisolated private static let logger = Logger(liloCategory: "bridge")

    private let reads = DispatchQueue(label: "lilo.bridge.reads", qos: .userInitiated)
    private(set) var handlers: [String: any BridgeHandler] = [:]
    /// The chrome page's view, whose `lilo` channel is the only way in: the page has no frames and loads nothing remote.
    weak var chrome: ChromeView?
    /// The engine key of each latest-value event: a call with a key replaces the waiting call of that key.
    private var keys: [String: UInt64] = [:]
    /// The resync of each stream that skipped an event while the window was hidden, by stream.
    private var skippedStreams: [String: @MainActor () -> Void] = [:]
    /// What the chrome asked before its handler was registered: its boot requests (the settings first) run ahead of the
    /// handlers the window registers once its database is open, and reach them then. Nil once every handler is in.
    private var waitingMessages: [BridgeMessage]? = []

    /// Sends the sidebar's whole state again once the window is shown after skipping one of its events.
    var resyncState: (@MainActor () -> Void)?

    /// While the window is hidden, streams and the sidebar's events post nothing; once shown, each that skipped an event
    /// resyncs once.
    var isHidden = false {
        didSet {
            if lilo_chrome_hide(UInt64(chrome?.coreWindow ?? 0), isHidden) { resyncState?() }
            guard oldValue, !isHidden, !skippedStreams.isEmpty else { return }
            let resyncs = skippedStreams
            skippedStreams = [:]
            for resync in resyncs.values { resync() }
        }
    }

    /// Registers a handler for its declared actions. A handler shared with the gap router declares
    /// only its UI actions: a gap action here would let the chrome page forge an extension's call.
    func register(handler: any BridgeHandler) {
        handler.handledActions.forEach { handlers[$0] = handler }
    }

    // MARK: - Svelte to Swift

    /// A message the chrome posted, `{action, payload}` as JSON: parsed and routed in the same turn. The Task exists
    /// only because handlers are async.
    func receive(json: Data) {
        guard let body = try? JSONSerialization.jsonObject(with: json) as? [String: Any],
              let bridgeMessage = BridgeMessage(dictionary: body) else {
            return
        }
        guard let handler = handlers[bridgeMessage.action] else {
            waitingMessages?.append(bridgeMessage)
            return
        }
        route(bridgeMessage, to: handler)
    }

    /// Every handler is registered: the messages that waited for theirs go to them in order, the others are dropped as
    /// unknown, as is any later message nothing handles.
    func handlersReady() {
        guard let messages = waitingMessages else { return }
        waitingMessages = nil
        for message in messages { if let handler = handlers[message.action] { route(message, to: handler) } }
    }

    private func route(_ bridgeMessage: BridgeMessage, to handler: any BridgeHandler) {
        Task { @MainActor in
            let signpost = PerfSignposts.bridge.beginInterval("handle", id: PerfSignposts.bridge.makeSignpostID(), bridgeMessage.action)
            if let error = await handler.handle(message: bridgeMessage) as? BridgeError {
                Self.logger.error("\(bridgeMessage.action, privacy: .public) failed: \(error.message, privacy: .public)")
            }
            PerfSignposts.bridge.endInterval("handle", signpost)
        }
    }

    /// The history page's and the command bar's history reads, which lilo-core runs off the main thread.
    static let historyActions: Set<String> = [
        "loadHistoryPage", "loadHistoryDiff", "deleteHistoryRows", "deleteHistorySite", "closeHistoryPage",
        "searchHistory", "getRecentHistory", "deleteHistoryEntry"
    ]

    /// Runs a history message the chrome posted on the `core` channel in `core`, as posted, naming `window`, off the main
    /// thread after the visits still being written: its reply is an event, which goes to the chrome as it is. Messages
    /// run and reply in the order posted, as lilo-core keeps what the window's page last asked for.
    func read(_ json: Data, in core: LiloCore?, window: Int) {
        guard let core else { return }
        reads.async { [weak self] in
            core.flushPendingWrites()
            do {
                let reply = try core.handle(json, window: window)
                guard !reply.isEmpty else { return }
                DispatchQueue.main.async { MainActor.assumeIsolated { self?.send(json: reply) } }
            } catch {
                Self.logger.error("history read failed: \(error.localizedDescription, privacy: .public)")
            }
        }
    }

    // MARK: - Swift to Svelte

    /// Sends a one-off event: the chrome runs it at its next frame, after the events sent before it, and a hidden page keeps
    /// it until it shows.
    func send(event: String, data: [String: Any] = [:]) {
        post(event: event, data: data, key: 0)
    }

    /// Sends the latest value of `event`, a whole state (of the entity `id`, when several live at once): it replaces the
    /// value still waiting for the chrome's next frame.
    func send(latest event: String, id: String = "", data: [String: Any]) {
        post(event: event, data: data, key: key(for: "\(event)/\(id)"))
    }

    /// Sends `event` with the fields of `body`, a keyed value: as `send(event:data:)` does, or as `send(latest:id:data:)`
    /// does when `latest` names the entity ("" when one lives at a time).
    func send(event: String, latest id: String? = nil, body: some Encodable) {
        guard chrome != nil || javaScriptSink != nil else { return }
        guard var json = try? JSONEncoder().encode(body), json.first == UInt8(ascii: "{") else {
            return Self.logger.fault("\(event, privacy: .public): an event is not a JSON object and is dropped")
        }
        json.replaceSubrange(0..<1, with: Data(#"{"event":"\#(event)"\#(json.count > 2 ? "," : "")"#.utf8))
        send(json: json, event: event, key: id.map { key(for: "\(event)/\($0)") } ?? 0)
    }

    private func key(for name: String) -> UInt64 {
        let key = keys[name] ?? UInt64(keys.count + 1)
        keys[name] = key
        return key
    }

    /// Sends an event of a stream, which emits again on each change of its state (of the entity `id`): a hidden window
    /// posts none, and once shown `resync` sends the state the skipped ones carried, once per stream.
    func send(stream event: String, id: String = "", data: [String: Any], resync: @escaping @MainActor () -> Void) {
        guard !isHidden else {
            skippedStreams["\(event)/\(id)"] = resync
            return
        }
        post(event: event, data: data, key: 0)
    }

    /// Sends an event written as JSON, `{"event", ...}`, as `send(event:)` does, or replacing the one of `key` still waiting.
    func send(json: Data, event: String = "json", key: UInt64 = 0) {
        if let javaScriptSink {
            if let message = try? JSONSerialization.jsonObject(with: json) as? [String: Any] { javaScriptSink(message, key) }
            return
        }
        guard let chrome else { return }
        if PerfSignposts.bridge.isEnabled { PerfSignposts.bridge.emitEvent("send", "\(event): \(json.count) bytes") }
        chrome.frameTrace?.hostEvent(event, bytes: json.count)
        chrome.deliver(json, key: key)
    }

    /// Sends a sidebar event, `{"event":"browserStatePatch",...}`, through lilo-core, which numbers the window's sidebar
    /// events; a hidden window skips it.
    func send(state event: [String: Any]) {
        guard JSONSerialization.isValidJSONObject(event), let json = try? JSONSerialization.data(withJSONObject: event) else {
            return Self.logger.fault("a sidebar event is not JSON and is dropped")
        }
        unsafe json.withUnsafeBytes { unsafe lilo_chrome_post(UInt64(chrome?.coreWindow ?? 0), $0.baseAddress, $0.count) }
    }

    private func post(event: String, data: [String: Any], key: UInt64) {
        var message = data
        message["event"] = event
        if let javaScriptSink { return javaScriptSink(message, key) }
        guard let chrome else { return }
        // The page takes JSON only: a non-finite number cannot cross.
        guard JSONSerialization.isValidJSONObject(message), let json = try? JSONSerialization.data(withJSONObject: message) else {
            return Self.logger.fault("\(event, privacy: .public): an event is not JSON and is dropped")
        }
        if PerfSignposts.bridge.isEnabled { PerfSignposts.bridge.emitEvent("send", "\(event): \(json.count) bytes") }
        chrome.frameTrace?.hostEvent(event, bytes: json.count)
        chrome.deliver(json, key: key)
    }

    /// Test seam: when set, receives every event with its engine key instead of the chrome page.
    var javaScriptSink: (@MainActor (_ message: [String: Any], _ key: UInt64) -> Void)?
}

extension BridgeRouter {
    /// Ships the full site-permission list to the chrome after any permission mutation.
    func sendSitePermissionsLoaded(from core: LiloCore) {
        guard let json = try? core.handle("permissions.state") else { return }
        send(json: json, event: "sitePermissionsLoaded")
    }

    /// Ships a handler's action outcome to the chrome as `event` `{action, message, level}`.
    func sendActionCompleted(_ event: String, action: String, message: String, level: String = "info") {
        send(event: event, data: ["action": action, "message": message, "level": level])
    }
}
