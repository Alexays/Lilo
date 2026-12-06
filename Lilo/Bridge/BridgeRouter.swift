import Foundation
import OSLog

/// Routes incoming bridge messages from the Svelte chrome to the appropriate handler.
/// Also provides the Swift-to-Svelte communication channel.
@MainActor
final class BridgeRouter: NSObject {

    private static let logger = Logger(liloCategory: "bridge")

    private(set) var handlers: [String: any BridgeHandler] = [:]
    /// The chrome page's view, whose `lilo` channel is the only way in: the page has no frames and loads nothing remote.
    weak var chrome: ChromeView?
    private var lastSeq = 0
    /// The engine key of each latest-value event: a call with a key replaces the waiting call of that key.
    private var keys: [String: UInt64] = [:]
    /// The resync of each stream that skipped an event while the window was hidden, by stream.
    private var skippedStreams: [String: @MainActor () -> Void] = [:]
    /// What the chrome asked before its handler was registered: its boot requests (the settings first) run ahead of the
    /// handlers the window registers once its database is open, and reach them then. Nil once every handler is in.
    private var waitingMessages: [BridgeMessage]? = []

    /// While the window is hidden, streams post nothing; once shown, each that skipped an event resyncs once.
    var isHidden = false {
        didSet {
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

    /// Hands `actions`' messages to `receive` as the chrome posted them, unparsed: a store that reads JSON itself parses
    /// them once.
    func forward(_ actions: Set<String>, to receive: @escaping @MainActor (_ action: String, _ json: Data) -> Void) {
        actions.forEach { forwards[$0] = receive }
    }

    private var forwards: [String: @MainActor (String, Data) -> Void] = [:]
    private static let actionPrefix = Data(#"{"action":""#.utf8)

    // MARK: - Svelte to Swift

    /// A message the chrome posted, `{action, payload}` as JSON: parsed and routed in the same turn. The Task exists
    /// only because handlers are async.
    func receive(json: Data) {
        // The chrome serializes the action first: its name is read off the head, and a forwarded message goes on unparsed.
        if json.starts(with: Self.actionPrefix),
           let end = json[(json.startIndex + Self.actionPrefix.count)...].firstIndex(of: UInt8(ascii: "\"")),
           let action = String(bytes: json[(json.startIndex + Self.actionPrefix.count)..<end], encoding: .utf8),
           let forward = forwards[action] {
            return forward(action, json)
        }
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

    // MARK: - Swift to Svelte

    /// Sends a one-off event: the chrome runs it at its next frame, after the events sent before it, and a hidden page keeps
    /// it until it shows.
    func send(event: String, data: [String: Any] = [:]) {
        post(event: event, data: data, key: 0)
    }

    /// Sends the latest value of `event`, a whole state (of the entity `id`, when several live at once): it replaces the
    /// value still waiting for the chrome's next frame.
    func send(latest event: String, id: String = "", data: [String: Any]) {
        let name = "\(event)/\(id)"
        let key = keys[name] ?? {
            let key = UInt64(keys.count + 1)
            keys[name] = key
            return key
        }()
        post(event: event, data: data, key: key)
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

    /// Sends a one-off event a store wrote as JSON, `{"event", ...}`, as `send(event:)` does.
    func send(json: Data) {
        if let javaScriptSink {
            if let message = try? JSONSerialization.jsonObject(with: json) as? [String: Any] { javaScriptSink(message, 0) }
            return
        }
        guard let chrome else { return }
        chrome.frameTrace?.hostEvent("json", bytes: json.count)
        chrome.deliver(json)
    }

    /// Sends a state-sync event lilo-core wrote, `{"event":"browserStatePatch"|"browserStateChanged",...}`, stamped with
    /// the next `stateSeq`. A hidden window posts none: once shown, `resync` sends the whole state.
    func send(sequencedJSON json: Data, resync: @escaping @MainActor () -> Void) {
        guard !isHidden else {
            skippedStreams["browserState"] = resync
            return
        }
        lastSeq += 1
        var message = json.dropLast()
        message.append(contentsOf: #","stateSeq":\#(lastSeq)}"#.utf8)
        send(json: Data(message))
    }

    /// State-sync events the UI sequences to detect a lost message (gap) and request a resync.
    private static let sequencedEvents: Set<String> = ["browserStatePatch", "browserStateChanged"]

    private func post(event: String, data: [String: Any], key: UInt64) {
        var message = data
        message["event"] = event
        // Keyed events are never sequenced: a replaced one leaves no gap.
        if Self.sequencedEvents.contains(event) {
            lastSeq += 1
            message["stateSeq"] = lastSeq
        }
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
    func sendSitePermissionsLoaded(from store: SitePermissionStore) {
        send(event: "sitePermissionsLoaded", data: ["permissions": store.allPermissions().map { $0.bridgeData }])
    }

    /// Ships a handler's action outcome to the chrome as `event` `{action, message, level}`.
    func sendActionCompleted(_ event: String, action: String, message: String, level: String = "info") {
        send(event: event, data: ["action": action, "message": message, "level": level])
    }
}
