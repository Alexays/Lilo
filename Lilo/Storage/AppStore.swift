import AppKit
import LiloCore

/// A browser window as it reopens at the next launch. Its number names it to lilo-core, which keeps its active tab in each
/// space it showed.
struct StoredWindow: Equatable, Sendable {
    var number: Int
    var frame: NSRect
    var spaceId: UUID?
}

/// The app's windows and the index of every profile's spaces, kept by lilo-core in the app's directory: listing the spaces
/// of a profile opens none of its stores. Every call is one `{"action","payload"}` JSON message, run on the caller's thread.
@safe final class AppStore: @unchecked Sendable {
    private let app: OpaquePointer
    /// Raw handle for lilo-core's direct chrome command drain; valid for this `AppStore`'s lifetime.
    var rawHandle: OpaquePointer { unsafe app }
    /// Monotonic counter bumped on every space mutation in `app`.
    var spacesVersion: UInt64 { unsafe lilo_app_spaces_version(app) }

    init(directory: URL) throws {
        var code: Int32 = 0
        var path = directory.path(percentEncoded: false)
        let opened = unsafe path.withUTF8 { path in unsafe lilo_app_open(path.baseAddress, path.count, &code) }
        guard let opened = unsafe opened else { throw POSIXError(POSIXErrorCode(rawValue: code) ?? .EIO) }
        unsafe app = opened
    }

    deinit {
        unsafe lilo_app_close(app)
    }

    /// Runs one message: its reply, empty when it has none.
    @discardableResult
    func handle(_ message: Data) throws -> Data {
        var reply = unsafe LiloBytes(start: nil, length: 0)
        unsafe message.withUnsafeBytes { bytes in
            unsafe lilo_app_handle(app, bytes.baseAddress?.assumingMemoryBound(to: UInt8.self), bytes.count, &reply)
        }
        guard let start = unsafe reply.start, unsafe reply.length > 0 else { return Data() }
        let data = unsafe Data(bytesNoCopy: start, count: unsafe reply.length, deallocator: .custom { start, length in
            unsafe lilo_core_free(LiloBytes(start: start.assumingMemoryBound(to: UInt8.self), length: length))
        })
        if data.starts(with: Data(#"{"error":"#.utf8)) {
            throw LiloCoreError(errorDescription: (try? JSONSerialization.jsonObject(with: data) as? [String: String])?["error"])
        }
        return data
    }

    /// Runs a message the chrome posted, with `fields` (`"key":value,`) beside its payload.
    @discardableResult
    func handle(_ message: Data, fields: String) throws -> Data {
        try handle(Data("{\(fields)".utf8) + message.dropFirst())
    }

    @discardableResult
    func handle(_ action: String, _ payload: [String: Any] = [:]) throws -> Data {
        try handle(JSONSerialization.data(withJSONObject: ["action": action, "payload": payload]))
    }

    /// Every space, the persistent ones in order first.
    func spaces() throws -> [Space] {
        try (JSONSerialization.jsonObject(with: handle("spaces.list")) as? [[String: Any]] ?? []).compactMap(Space.init(row:))
    }

    /// The windows that reopen, by number.
    func windows() throws -> [StoredWindow] {
        try (JSONSerialization.jsonObject(with: handle("windows.list")) as? [[String: Any]] ?? []).compactMap { row in
            guard let number = row["window"] as? Int else { return nil }
            return StoredWindow(
                number: number, frame: NSRectFromString(row["frame"] as? String ?? ""),
                spaceId: (row["space"] as? String).flatMap(UUID.init(uuidString:))
            )
        }
    }

    /// Records `window` as it reopens: its frame and the space it shows. One on a private space is left out.
    func put(_ window: StoredWindow) {
        _ = try? handle("windows.put", [
            "window": window.number, "frame": NSStringFromRect(window.frame), "space": window.spaceId?.uuidString ?? NSNull()
        ])
    }

    /// The app's state kept under `owner`, by key: profiles under `profile`, the last active one under `app`, and a
    /// profile's selected spaces and installed extensions under its id. Without an owner, every key whole.
    func state(_ owner: String? = nil) -> [String: Any] {
        var payload: [String: Any] = [:]
        payload["owner"] = owner
        guard let all = (try? JSONSerialization.jsonObject(with: handle("state.list", payload))) as? [String: Any] else { return [:] }
        guard let owner else { return all }
        return Dictionary(uniqueKeysWithValues: all.map { (String($0.key.dropFirst(owner.count + 1)), $0.value) })
    }

    /// Keeps `value`, anything JSON holds, at `key` under `owner`; nil removes it.
    func setState(_ owner: String, _ key: String, _ value: Any?) throws {
        let json = try value.flatMap { String(bytes: try JSONSerialization.data(withJSONObject: $0, options: .fragmentsAllowed), encoding: .utf8) }
        try setStateJSON(owner, key, json)
    }

    /// Keeps `json`, an already-encoded JSON value, at `key` under `owner`; nil removes it.
    func setStateJSON(_ owner: String, _ key: String, _ json: String?) throws {
        var payload: [String: Any] = ["owner": owner, "key": key]
        payload["value"] = json
        try handle("state.set", payload)
    }

    /// Removes everything kept under `owner`.
    func removeState(_ owner: String) throws {
        try handle("state.removeAll", ["owner": owner])
    }
}
