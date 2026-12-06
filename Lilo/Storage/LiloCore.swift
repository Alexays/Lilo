import Foundation
import GRDB
import LiloCore
import os

private let coreLogger = Logger(liloCategory: "history")

/// A page of the history, as lilo-core replies it (a `chrome.history.HistoryItem`).
struct HistoryEntry: Sendable, Decodable, Equatable {
    let id: String
    let url: String
    let title: String
    let visitCount: Int
    let lastVisitTime: Double
    /// The terminal whose link last opened the page ("folder · branch"), nil otherwise.
    let openedFrom: String?

    var lastVisitedAt: Date { Date(timeIntervalSince1970: lastVisitTime / 1000) }
}

struct LiloCoreError: LocalizedError {
    let errorDescription: String?
}

/// A profile's history, bookmarks and favicons, kept by lilo-core in its directory. Every call is one `{"action","payload"}`
/// JSON message, run on the caller's thread; visits are queued, so recording one never waits for a deletion's rebuild.
@safe final class LiloCore: @unchecked Sendable {
    /// lilo-store's `MAX_PAGES`: what another browser's import reads at most.
    static let maxRows = 50_000

    private let core: OpaquePointer
    private let changes = Changes()
    private let writes = DispatchQueue(label: "Lilo.LiloCore.write", qos: .utility)

    /// Holds the change handler for lilo-core's thread; set once, before any use.
    private final class Changes: @unchecked Sendable {
        var handler: (@Sendable (Data) -> Void)?
    }

    /// Told of each visit written and each removal, whoever made it, on the thread that made it: `{"visited":HistoryItem}`
    /// or `{"removed":{"allHistory","urls"}}`. Set once, before any use.
    var onChange: (@Sendable (Data) -> Void)? {
        get { changes.handler }
        set { changes.handler = newValue }
    }

    /// Opens the history kept in `directory`. A first open moves in the rows of `legacy`'s history tables, then drops them.
    init(directory: URL, legacy: DatabasePool?) throws {
        var code: Int32 = 0
        var path = directory.path(percentEncoded: false)
        let context = unsafe Unmanaged.passUnretained(changes).toOpaque()
        let opened = unsafe path.withUTF8 { path in
            unsafe lilo_core_open(path.baseAddress, path.count, { context, json, length in
                let changes = unsafe Unmanaged<Changes>.fromOpaque(context!).takeUnretainedValue()
                guard let handler = changes.handler, let json = unsafe json else { return }
                unsafe handler(Data(bytes: json, count: length))
            }, context, &code)
        }
        guard let opened = unsafe opened else { throw POSIXError(POSIXErrorCode(rawValue: code) ?? .EIO) }
        unsafe core = opened
        guard let legacy else { return }
        do { try moveIn(legacy) } catch {
            coreLogger.error("history move failed, kept for the next launch: \(error.localizedDescription, privacy: .public)")
        }
        do { try moveInBookmarks(legacy) } catch {
            coreLogger.error("bookmarks move failed, kept for the next launch: \(error.localizedDescription, privacy: .public)")
        }
        do { try moveInFavicons(legacy) } catch {
            coreLogger.error("favicons move failed, kept for the next launch: \(error.localizedDescription, privacy: .public)")
        }
    }

    /// Runs once the last scheduled write is done: each holds the store.
    deinit {
        unsafe lilo_core_close(core)
    }

    /// Runs one `{"action","payload"}` message: its reply, empty when it has none.
    func handle(_ message: Data) throws -> Data {
        var reply = unsafe LiloBytes(start: nil, length: 0)
        unsafe message.withUnsafeBytes { bytes in
            unsafe lilo_core_handle(core, bytes.baseAddress?.assumingMemoryBound(to: UInt8.self), bytes.count, &reply)
        }
        guard let start = unsafe reply.start, unsafe reply.length > 0 else { return Data() }
        let data = unsafe Data(bytesNoCopy: start, count: unsafe reply.length, deallocator: .custom { start, length in
            unsafe lilo_core_free(LiloBytes(start: start.assumingMemoryBound(to: UInt8.self), length: length))
        })
        if data.starts(with: Self.errorPrefix) {
            let error = (try? JSONSerialization.jsonObject(with: data) as? [String: String])?["error"]
            throw LiloCoreError(errorDescription: error)
        }
        return data
    }

    private static let errorPrefix = Data(#"{"error":"#.utf8)

    /// Runs a message the chrome of `window` posted: the favicons its reply joins in are those that window lacks.
    func handle(_ message: Data, window: Int) throws -> Data {
        try handle(Data(#"{"window":\#(window),"#.utf8) + message.dropFirst())
    }

    @discardableResult
    func handle(_ action: String, _ payload: [String: Any] = [:], window: Int? = nil) throws -> Data {
        var message: [String: Any] = ["action": action, "payload": payload]
        message["window"] = window
        return try handle(JSONSerialization.data(withJSONObject: message))
    }

    private func entries(_ action: String, _ payload: [String: Any]) throws -> [HistoryEntry] {
        try JSONDecoder().decode([HistoryEntry].self, from: handle(action, payload))
    }

    // MARK: - Recording

    /// Records a visit at once, then and there.
    func recordVisit(url: String, title: String) throws {
        flushPendingWrites()
        try handle("visit", ["url": url, "title": title])
    }

    func scheduleRecordVisit(url: String, title: String, openedFrom: String? = nil) {
        var payload: [String: Any] = ["url": url, "title": title]
        if let openedFrom { payload["openedFrom"] = openedFrom }
        schedule("visit", payload)
    }

    /// Gives a visited page the title it set after loading, without counting a visit.
    func scheduleUpdateTitle(url: String, title: String) {
        schedule("title", ["url": url, "title": title])
    }

    /// Strong capture: a profile context evicted from its cache still lands its last visits.
    private func schedule(_ action: String, _ payload: [String: Any]) {
        guard let message = try? JSONSerialization.data(withJSONObject: ["action": action, "payload": payload]) else { return }
        writes.async {
            do { _ = try self.handle(message) } catch {
                coreLogger.error("history write failed: \(error.localizedDescription, privacy: .public)")
            }
        }
    }

    /// Waits for the visits scheduled so far.
    func flushPendingWrites() {
        writes.sync {}
    }

    /// Merges visits from another browser: keeps the larger visit count and the latest date, so importing the same history
    /// twice changes nothing. Only the newest `maxRows` are kept.
    func importVisits(_ visits: [ImportedVisit]) throws {
        let pages = visits.sorted { $0.lastVisitedAt > $1.lastVisitedAt }.prefix(Self.maxRows).map { visit -> [String: Any] in
            let time = visit.lastVisitedAt.timeIntervalSince1970 * 1000
            // The other browser's last visit only: re-importing finds it already there.
            return ["url": visit.url, "title": visit.title, "visitCount": visit.visitCount, "lastVisitTime": time, "visits": [["time": time]]]
        }
        flushPendingWrites()
        try handle("import", ["pages": pages])
    }

    /// Moves the rows of the history tables of a profile database from before lilo-core in, then drops the tables; empty
    /// ones stay untouched. A failed drop leaves the rows for the next launch, whose import finds them already there.
    private func moveIn(_ legacy: DatabasePool) throws {
        let pages = try legacy.read { db -> [[String: Any]] in
            guard try db.tableExists("history") else { return [] }
            var visits: [DatabaseValue: [[String: Any]]] = [:]
            if try db.tableExists("historyVisit") {
                for row in try Row.fetchAll(db, sql: "SELECT pageId, visitedAt, openedFrom FROM historyVisit") {
                    var visit: [String: Any] = ["time": (row["visitedAt"] as Date).timeIntervalSince1970 * 1000]
                    if let openedFrom = row["openedFrom"] as String? { visit["openedFrom"] = openedFrom }
                    visits[row["pageId"] as DatabaseValue, default: []].append(visit)
                }
            }
            return try Row.fetchAll(db, sql: "SELECT id, url, title, visitCount, lastVisitedAt, openedFrom FROM history").map { row in
                var page: [String: Any] = [
                    "url": row["url"] as String, "title": row["title"] as String, "visitCount": row["visitCount"] as Int,
                    "lastVisitTime": (row["lastVisitedAt"] as Date).timeIntervalSince1970 * 1000,
                    "visits": visits[row["id"] as DatabaseValue] ?? []
                ]
                if let openedFrom = row["openedFrom"] as String? { page["openedFrom"] = openedFrom }
                return page
            }
        }
        guard !pages.isEmpty else { return }
        try handle("import", ["pages": pages])
        try legacy.write { db in
            try db.execute(sql: """
                DROP TRIGGER IF EXISTS history_ai; DROP TRIGGER IF EXISTS history_ad; DROP TRIGGER IF EXISTS history_au;
                DROP TABLE IF EXISTS historyFts; DROP TABLE IF EXISTS historyVisit; DROP TABLE history;
                """)
        }
    }

    /// Moves the bookmarks of a profile database from before lilo-core in, then drops their table; one holding only the
    /// permanent folders stays untouched. lilo-core fills only a bookmark store never written, so after a failed drop the
    /// next launch's move adds nothing and drops the table again.
    private func moveInBookmarks(_ legacy: DatabasePool) throws {
        let nodes = try legacy.read { db -> [[String: Any]] in
            guard try db.tableExists("chromeBookmarks"),
                  try Bool.fetchOne(db, sql: "SELECT EXISTS(SELECT 1 FROM chromeBookmarks WHERE id NOT IN ('0', '1', '2'))") == true
            else { return [] }
            return try Row.fetchAll(db, sql: "SELECT id, parentId, index_, url, title, dateAdded, dateGroupModified FROM chromeBookmarks")
                .map { row in
                    var node: [String: Any] = ["id": row["id"] as String, "title": row["title"] as String]
                    if let parentId = row["parentId"] as String? { node["parentId"] = parentId }
                    if let index = row["index_"] as Int? { node["index"] = index }
                    if let url = row["url"] as String? { node["url"] = url }
                    if let added = row["dateAdded"] as Int64? { node["dateAdded"] = added }
                    if let modified = row["dateGroupModified"] as Int64? { node["dateGroupModified"] = modified }
                    return node
                }
        }
        guard !nodes.isEmpty else { return }
        try handle("bookmarks.import", ["nodes": nodes])
        try legacy.write { db in try db.execute(sql: "DROP TABLE chromeBookmarks") }
    }

    /// Moves the favicons of a profile database from before lilo-core in, newest first, then drops their table; an empty
    /// one stays untouched. lilo-core adds only the sites it has no icon for, so after a failed drop the next launch's move
    /// adds nothing and drops the table again.
    private func moveInFavicons(_ legacy: DatabasePool) throws {
        let icons = try legacy.read { db -> [[String: Any]] in
            guard try db.tableExists("favicons") else { return [] }
            return try Row.fetchAll(db, sql: "SELECT host, dataURL, dominantColor, updatedAt FROM favicons ORDER BY updatedAt DESC").map { row in
                var icon: [String: Any] = ["url": "https://\(row["host"] as String)/", "dataURL": row["dataURL"] as String,
                                           "checked": (row["updatedAt"] as Date).timeIntervalSince1970 * 1000]
                if let color = row["dominantColor"] as String? { icon["color"] = color }
                return icon
            }
        }
        guard !icons.isEmpty else { return }
        try handle("favicons.import", ["icons": icons])
        try legacy.write { db in try db.execute(sql: "DROP TABLE favicons") }
    }

    // MARK: - Favicons

    /// A site's icon as lilo-core keeps it, a PNG up to 64 px or an SVG as a `data:` URL; `checked` is when it was last
    /// fetched, in ms.
    struct Favicon: Decodable, Equatable {
        let dataURL: String
        /// `#RRGGBB`, or empty.
        let color: String
        /// Where it was loaded from, or empty.
        let iconURL: String
        let checked: Double
    }

    /// The icons of the sites of `urls`, by site. `partition` names a private space, whose icons are its own.
    func favicons(of urls: [String], partition: String?) -> [String: Favicon] {
        guard !urls.isEmpty else { return [:] }
        var payload: [String: Any] = ["urls": urls]
        payload["partition"] = partition
        do { return try JSONDecoder().decode([String: Favicon].self, from: handle("favicons.get", payload)) } catch {
            coreLogger.error("favicon read failed: \(error.localizedDescription, privacy: .public)")
            return [:]
        }
    }

    /// Keeps the icon of `url`'s site: only new bytes reach the disk.
    func putFavicon(url: String, partition: String?, dataURL: String, color: String?, iconURL: String?) {
        var payload: [String: Any] = ["url": url, "dataURL": dataURL]
        payload["partition"] = partition
        payload["color"] = color
        payload["iconURL"] = iconURL
        do { try handle("favicons.put", payload) } catch {
            coreLogger.error("favicon write failed: \(error.localizedDescription, privacy: .public)")
        }
    }

    /// Drops the icon of `url`'s site, so its next page load fetches it again.
    func removeFavicon(url: String, partition: String?) {
        var payload: [String: Any] = ["url": url]
        payload["partition"] = partition
        do { try handle("favicons.remove", payload) } catch {
            coreLogger.error("favicon removal failed: \(error.localizedDescription, privacy: .public)")
        }
    }

    /// The data URLs of the sites of `urls` whose icon `window`'s archived tab list does not hold yet, by site.
    func archivedTabFavicons(of urls: [String], partition: String?, window: Int) -> [String: String] {
        var payload: [String: Any] = ["urls": urls, "list": "archivedTabs"]
        payload["partition"] = partition
        do { return try JSONDecoder().decode([String: String].self, from: handle("favicons.join", payload, window: window)) } catch {
            coreLogger.error("favicon read failed: \(error.localizedDescription, privacy: .public)")
            return [:]
        }
    }

    /// Forgets which icons `window` holds: it closed, or its chrome reloaded.
    /// Frees a private space's icons: it closed.
    func dropFavicons(partition: String) {
        _ = try? handle("favicons.dropPartition", ["partition": partition])
    }

    func forgetFavicons(window: Int) {
        _ = try? handle("favicons.forget", window: window)
    }

    /// Adds another browser's icons, newest first, for the sites that have none.
    func importFavicons(_ icons: [ImportedFavicon]) throws {
        try handle("favicons.import", ["icons": icons.map { ["url": "https://\($0.host)/", "dataURL": $0.dataURL] }])
    }

    // MARK: - Reads

    /// Pages matching every term of `query` as a word prefix, best first by frecency.
    func search(query: String, limit: Int) throws -> [HistoryEntry] {
        flushPendingWrites()
        return try entries("search", ["query": query, "limit": limit])
    }

    /// No flush: it would wait on the caller (the History menu, on main) for visits under a second old.
    func recentEntries(limit: Int) throws -> [HistoryEntry] {
        try entries("recent", ["limit": limit])
    }

    /// Most-visited entries first (recency breaks ties). Backs chrome.topSites.get.
    func topVisited(limit: Int) throws -> [HistoryEntry] {
        flushPendingWrites()
        return try entries("topVisited", ["limit": limit])
    }

    func entry(forURL url: String) throws -> HistoryEntry? {
        flushPendingWrites()
        return try JSONDecoder().decode(HistoryEntry?.self, from: handle("entry", ["url": url]))
    }

    /// A typed bare domain goes to the https www site history knows: it skips the redirect, which WebKit can lose the page on
    /// when served from cache to a site with a service worker. No flush: a pending visit is under a second old.
    func knownSiteURL(forTyped url: URL) -> URL {
        guard url.scheme == "https", url.port == nil, url.user() == nil, url.query() == nil, url.fragment() == nil,
              url.path().isEmpty || url.path() == "/",
              let host = url.host()?.lowercased(), !host.hasPrefix("www."),
              (try? handle("knowsWwwSite", ["host": host])) == Data("true".utf8) else { return url }
        return URL(string: "https://www.\(host)/") ?? url
    }

    /// Pages in the history and the bytes its files take.
    func usage() throws -> (entries: Int, bytes: Int64) {
        flushPendingWrites()
        let usage = try JSONDecoder().decode([String: Int64].self, from: handle("usage"))
        return (Int(usage["entries"] ?? 0), usage["bytes"] ?? 0)
    }

    // MARK: - Deletions

    func deleteURL(_ url: String) throws {
        flushPendingWrites()
        try handle("history.deleteUrl", ["url": url])
    }

    func clearAll() throws {
        flushPendingWrites()
        try handle("history.deleteAll")
    }

    /// Deletes the visits on or after `date` (for "clear last hour/day/week"): a page also visited before keeps its others.
    func deleteEntries(since date: Date) throws {
        flushPendingWrites()
        try handle("history.deleteRange", ["startTime": date.timeIntervalSince1970 * 1000])
    }

    /// The site a URL belongs to: its host, lowercased, port kept, without a leading `www.` (as `hostOf` in the chrome UI).
    static func siteHost(of url: String) -> String {
        guard let components = URLComponents(string: url), var host = components.host?.lowercased() else { return "" }
        if host.hasPrefix("www.") { host.removeFirst(4) }
        return components.port.map { "\(host):\($0)" } ?? host
    }
}
