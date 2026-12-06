import Foundation
import WebKit

/// chrome.history gap bridge: each call goes to the profile's lilo-core as one message, which answers in Chrome's shapes.
@MainActor
final class HistoryBridgeHandler: GapHandler {
    /// The calling extension's profile store, resolved from its registry.
    private let storeProvider: (ProfileExtensionRegistry) -> LiloCore?

    let gapActions: Set<String> = [
        "history.search", "history.getVisits",
        "history.addUrl", "history.deleteUrl",
        "history.deleteRange", "history.deleteAll"
    ]

    init(storeProvider: @escaping (ProfileExtensionRegistry) -> LiloCore?) {
        self.storeProvider = storeProvider
    }

    func handle(_ call: GapCall) async -> Any? {
        guard let store = storeProvider(call.registry) else { return BridgeError("History store unavailable") }
        let reply: Result<Data, Error>
        do {
            let message = try JSONSerialization.data(withJSONObject: ["action": call.action, "payload": call.payload])
            reply = await Task.detached { try store.handle(message) }.result
        } catch {
            reply = .failure(error)
        }
        return bridged { () throws -> Any? in
            let json = try reply.get()
            return json.isEmpty ? nil : try JSONSerialization.jsonObject(with: json)
        }
    }

    /// Fires `chrome.history.onVisited` for a written page, and `onVisitRemoved`, whose `RemovedResult` lists the removed
    /// urls, none for a full clear.
    static func emit(_ change: Data, to registry: ProfileExtensionRegistry) {
        guard let change = try? JSONSerialization.jsonObject(with: change) as? [String: Any] else { return }
        if let visited = change["visited"] {
            registry.emitGapEvent("history", "onVisited", args: [visited], requiredPermission: "history")
        }
        if let removed = change["removed"] {
            registry.emitGapEvent("history", "onVisitRemoved", args: [removed], requiredPermission: "history")
        }
    }
}
