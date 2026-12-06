import Foundation
import WebKit

/// chrome.bookmarks gap bridge: each call goes to the profile's lilo-core as one message, which answers in Chrome's shapes
/// and reports the event a change fires.
@MainActor
final class BookmarksBridgeHandler: GapHandler {
    /// The calling extension's profile store, resolved from its registry.
    private let storeProvider: (ProfileExtensionRegistry) -> LiloCore?
    private let storeQueue = DispatchQueue(label: "fr.arouillard.lilo.bookmarks")

    let gapActions: Set<String> = [
        "bookmarks.get", "bookmarks.getChildren", "bookmarks.getRecent",
        "bookmarks.getTree", "bookmarks.getSubTree", "bookmarks.search",
        "bookmarks.create", "bookmarks.move", "bookmarks.update",
        "bookmarks.remove", "bookmarks.removeTree"
    ]

    init(storeProvider: @escaping (ProfileExtensionRegistry) -> LiloCore?) {
        self.storeProvider = storeProvider
    }

    func handle(_ call: GapCall) async -> Any? {
        guard let store = storeProvider(call.registry) else { return BridgeError("Bookmarks store unavailable") }
        let message: Data
        do {
            message = try JSONSerialization.data(withJSONObject: ["action": call.action, "payload": call.payload])
        } catch {
            return BridgeError(error.localizedDescription)
        }
        // One serial queue, entered before any suspension: calls reach the store, and fire their events, in the order
        // the extension made them, as in Chrome.
        let reply = await withCheckedContinuation { continuation in
            storeQueue.async { continuation.resume(returning: Result { try store.handle(message) }) }
        }
        return bridged { () throws -> Any? in
            let json = try reply.get()
            return json.isEmpty ? nil : try JSONSerialization.jsonObject(with: json)
        }
    }

    /// Fires the chrome.bookmarks event of a change, `{"bookmarks":"<event name>","args":[...]}`, to the extensions
    /// holding the `bookmarks` permission: Chrome delivers them for every change, the caller's own included.
    static func emit(_ change: Data, to registry: ProfileExtensionRegistry) {
        guard let change = try? JSONSerialization.jsonObject(with: change) as? [String: Any],
              let event = change["bookmarks"] as? String, let args = change["args"] as? [Any] else { return }
        registry.emitGapEvent("bookmarks", event, args: args, requiredPermission: "bookmarks")
    }
}
