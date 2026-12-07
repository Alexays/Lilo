import AppKit
import GRDB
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

    /// Moves in the global database's `spaces` and `windows` tables, then drops them. The import is synced before the drop,
    /// and one whose drop failed runs again next launch without duplicates.
    func moveIn(_ global: DatabasePool) throws {
        guard try global.read({ try $0.tableExists("windows") }) else { return }
        let (spaces, windows) = try global.read { db in
            let spaces = try Row.fetchAll(db, sql: "SELECT * FROM spaces ORDER BY sortOrder").map { row -> [String: Any] in
                let ms = { (date: Date?) in Int64((date ?? Date()).timeIntervalSince1970 * 1000) }
                return [
                    "id": row["id"] as String? ?? "", "profileId": row["profileId"] as String? ?? "",
                    "name": row["name"] as String? ?? "", "icon": row["icon"] as String? ?? "", "color": row["color"] as String? ?? "",
                    "sortOrder": row["sortOrder"] as Int? ?? 0, "archiveAfterHours": row["archiveAfterHours"] as Int? ?? 12,
                    "colorMode": row["colorMode"] as String? ?? Space.fixedColorMode, "material": row["material"] as String? ?? Space.solidMaterial,
                    "createdAt": ms(row["createdAt"]), "modifiedAt": ms(row["modifiedAt"])
                ]
            }
            // The table's order is the restore slot, as a window's number is: the first reopens as window 1.
            let windows = try Row.fetchAll(db, sql: "SELECT sortOrder, frame, spaceId FROM windows ORDER BY sortOrder")
                .enumerated().map { slot, row -> [String: Any] in
                    ["window": slot + 1, "frame": row["frame"] as String? ?? "", "space": row["spaceId"] as String? ?? NSNull()]
                }
            return (spaces, windows)
        }
        try handle("import", ["spaces": spaces, "windows": windows])
        try global.write { db in
            try db.execute(sql: "DROP TABLE windows")
            try db.execute(sql: "DROP TABLE spaces")
        }
    }
}
