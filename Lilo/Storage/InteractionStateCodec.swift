import Foundation
import os

/// A persisted interaction state kept archived until its tab is activated.
struct ArchivedInteractionState: Sendable {
    let data: Data
}

/// (De)serializes the opaque `WKWebView.interactionState` value to/from `Data`. The concrete type is a
/// WebKit-private `NSSecureCoding` class, so secure coding is disabled on the round trip: there is no
/// public class list to allow, and the blob is read back only from the profile's own lilo-core store.
enum InteractionStateCodec {
    static func encode(_ state: Any) -> Data? {
        try? NSKeyedArchiver.archivedData(withRootObject: state, requiringSecureCoding: false)
    }

    static func decode(_ data: Data) -> Any? {
        guard let unarchiver = try? NSKeyedUnarchiver(forReadingFrom: data) else { return nil }
        unarchiver.requiresSecureCoding = false
        // A corrupt or outdated archive would otherwise raise an exception that `try?` does not catch.
        unarchiver.decodingFailurePolicy = .setErrorAndReturn
        defer { unarchiver.finishDecoding() }
        return unarchiver.decodeObject(forKey: NSKeyedArchiveRootObjectKey)
    }

    /// The last archive of each live state per space and tab. A stashed state never changes, so it is
    /// archived once rather than on every space switch; holding the object keeps its identity valid.
    /// Deleting a space drops its entry.
    static let archives = OSAllocatedUnfairLock(uncheckedState: [UUID: [UUID: (state: AnyObject, data: Data)]]())

    /// Archives multiple already-captured snapshots of a space, dropping any that fail to archive.
    /// Deliberately `nonisolated` (this file carries no actor annotation): callers on background
    /// queues (e.g. `pool.asyncWrite`) call this directly without hopping back to the main actor.
    static func encodeAll(_ states: [UUID: Any], spaceId: UUID) -> [UUID: Data] {
        let previous = archives.withLockUnchecked { $0[spaceId] } ?? [:]
        var current: [UUID: (state: AnyObject, data: Data)] = [:]
        var entries: [UUID: Data] = [:]
        for (tabId, state) in states {
            if let archived = state as? ArchivedInteractionState {
                entries[tabId] = archived.data
                continue
            }
            let object = state as AnyObject
            if let memo = previous[tabId], memo.state === object {
                current[tabId] = memo
                entries[tabId] = memo.data
            } else if let data = encode(state) {
                current[tabId] = (object, data)
                entries[tabId] = data
            }
        }
        archives.withLockUnchecked { $0[spaceId] = current }
        return entries
    }
}
