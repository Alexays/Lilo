import Foundation
@testable import Lilo

/// Records the events a router sends to the chrome, in wire order.
@MainActor
final class BridgeEventRecorder {
    private(set) var events: [(name: String, data: [String: Any])] = []

    init(_ router: BridgeRouter) {
        router.javaScriptSink = { [weak self] message, _ in
            if let name = message["event"] as? String { self?.events.append((name, message)) }
        }
    }

    /// The data of every `name` event sent so far, once one was sent, or after 15 s.
    func data(_ name: String) -> [[String: Any]] {
        // Handlers answer from a task of their own, seconds later on a loaded machine.
        let end = Date().addingTimeInterval(15)
        while Date() < end, !events.contains(where: { $0.name == name }) { RunLoop.main.run(until: Date().addingTimeInterval(0.01)) }
        return events.filter { $0.name == name }.map(\.data)
    }
}
