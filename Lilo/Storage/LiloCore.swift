import Foundation
import GRDB
import LiloCore
import os
import Synchronization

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

/// What a tabs action changed, as lilo-core replies it: the spaces whose tree changed, the active tab per window and
/// space, whether the recently closed changed, the spaces whose archive changed and the tabs gone for good.
struct TabChanges: Decodable {
    struct Active: Decodable, Equatable {
        let window: Int
        let space: UUID
        let tab: UUID?
    }

    var spaces: [UUID] = []
    var active: [Active] = []
    var closed = false
    var archive: [UUID] = []
    var forget: [UUID] = []
    /// The whole reply: its `result`, and the changed tab fields, `{"changed":{"tabs":{id:{field:value}}}}`.
    var reply = Data()

    private enum CodingKeys: String, CodingKey { case spaces, active, closed, archive, forget }

    init(reply: Data = Data()) { self.reply = reply }

    /// lilo-core leaves out what did not change.
    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        spaces = try container.decodeIfPresent([UUID].self, forKey: .spaces) ?? []
        active = try container.decodeIfPresent([Active].self, forKey: .active) ?? []
        closed = try container.decodeIfPresent(Bool.self, forKey: .closed) ?? false
        archive = try container.decodeIfPresent([UUID].self, forKey: .archive) ?? []
        forget = try container.decodeIfPresent([UUID].self, forKey: .forget) ?? []
    }

    /// Each changed tab's changed fields with their value now, read on demand: most callers need only the rest.
    var tabs: [UUID: [String: Any]] {
        guard let object = try? JSONSerialization.jsonObject(with: reply) as? [String: Any],
              let tabs = (object["changed"] as? [String: Any])?["tabs"] as? [String: [String: Any]] else { return [:] }
        return Dictionary(uniqueKeysWithValues: tabs.compactMap { id, fields in UUID(uuidString: id).map { ($0, fields) } })
    }
}

/// A recently closed entry as lilo-core lists it: the tabs that left the tree with their last durable record, or a closed
/// window's space and active tab.
struct ClosedEntry {
    let id: Int
    let closedAt: Date
    let tabs: [Tab]
    let window: (spaceId: UUID, tabId: UUID?)?

    init?(_ object: [String: Any]) {
        guard let id = object["id"] as? Int else { return nil }
        self.id = id
        closedAt = Date(timeIntervalSince1970: (object["closedAt"] as? Double ?? 0) / 1000)
        tabs = (object["tabs"] as? [[String: Any]] ?? []).compactMap { placed in
            guard let spaceId = (placed["spaceId"] as? String).flatMap(UUID.init(uuidString:)), let fields = placed["tab"] as? [String: Any],
                  var tab = Tab(core: fields, spaceId: spaceId, groupId: (placed["parentFolderId"] as? String).flatMap(UUID.init(uuidString:)))
            else { return nil }
            tab.gitBranch = fields["gitBranch"] as? String ?? ""
            return tab
        }
        window = (object["window"] as? [String: Any]).flatMap { window in
            (window["spaceId"] as? String).flatMap(UUID.init(uuidString:)).map { ($0, (window["tabId"] as? String).flatMap(UUID.init(uuidString:))) }
        }
    }

    /// The space it reopens into.
    var spaceId: UUID? { window?.spaceId ?? tabs.first?.spaceId }

    /// A single page, the entry `chrome.sessions` lists.
    var page: Tab? { tabs.count == 1 && tabs[0].kind == .web && !tabs[0].isPinned && !tabs[0].isBookmarked ? tabs[0] : nil }
}

/// A profile's history, bookmarks, favicons, tabs, page states, site permissions and zoom levels, kept by lilo-core in its
/// directory. Every call is one `{"action","payload"}` JSON message, run on the caller's thread; visits are queued, so
/// recording one never waits for a deletion's rebuild.
@safe final class LiloCore: @unchecked Sendable {
    /// lilo-store's `MAX_PAGES`: what another browser's import reads at most.
    static let maxRows = 50_000

    private let core: OpaquePointer
    /// The profile's directory, which lilo-core keeps its stores in.
    let directory: URL
    private let changes = Changes()
    private let writes = DispatchQueue(label: "Lilo.LiloCore.write", qos: .utility)
    private let writeCount = Atomic<UInt64>(0)
    /// Goes up with every tab, folder or space change: tab fields read at an equal generation are still current.
    var generation: UInt64 { writeCount.load(ordering: .acquiring) }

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

    /// Opens the history kept in `directory`. A first open moves in the rows of `legacy`'s history tables, then drops them;
    /// `spaces` are the profile's, whose saved sidebars move in the same way.
    init(directory: URL, legacy: DatabasePool?, spaces: [Space] = []) throws {
        var code: Int32 = 0
        var path = directory.path(percentEncoded: false)
        let context = unsafe Unmanaged.passUnretained(changes).toOpaque()
        let opened = unsafe path.withUTF8 { path in
            unsafe lilo_core_open(path.baseAddress, path.count, { context, json, length in
                guard let context = unsafe context else { return }
                let changes = unsafe Unmanaged<Changes>.fromOpaque(context).takeUnretainedValue()
                guard let handler = changes.handler, let json = unsafe json else { return }
                unsafe handler(Data(bytes: json, count: length))
            }, context, &code)
        }
        guard let opened = unsafe opened else { throw POSIXError(POSIXErrorCode(rawValue: code) ?? .EIO) }
        unsafe core = opened
        self.directory = directory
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
        do { try moveInTabs(legacy, spaces: spaces) } catch {
            coreLogger.error("tabs move failed, kept for the next launch: \(error.localizedDescription, privacy: .public)")
        }
        do { try moveInPermissions(legacy) } catch {
            coreLogger.error("site permissions move failed, kept for the next launch: \(error.localizedDescription, privacy: .public)")
        }
        do { try moveInZoom(legacy) } catch {
            coreLogger.error("zoom move failed, kept for the next launch: \(error.localizedDescription, privacy: .public)")
        }
        do { try moveInInteractionStates(legacy) } catch {
            coreLogger.error("page states move failed, kept for the next launch: \(error.localizedDescription, privacy: .public)")
        }
        do { try moveInDownloads(legacy) } catch {
            coreLogger.error("downloads move failed, kept for the next launch: \(error.localizedDescription, privacy: .public)")
        }
        do { try moveInExtensionSettings(legacy) } catch {
            coreLogger.error("extension settings move failed, kept for the next launch: \(error.localizedDescription, privacy: .public)")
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
        // A failed action may have changed some of what it touched.
        let failed = data.starts(with: Self.errorPrefix)
        if failed || data.starts(with: Self.changedPrefix) { writeCount.add(1, ordering: .releasing) }
        if failed {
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

    // MARK: - Tabs

    private struct ChangedReply: Decodable { let changed: TabChanges? }

    /// Runs a tabs, folders, spaces, windows, closed or archive action: what it changed. Each window showing a space it
    /// touched hears its sidebar patch through `onChange` first, on this thread.
    @discardableResult
    func tabs(_ action: String, _ payload: [String: Any] = [:]) throws -> TabChanges {
        let reply = try handle(action, payload)
        guard reply.starts(with: Self.changedPrefix) else { return TabChanges(reply: reply) }
        var changes = try JSONDecoder().decode(ChangedReply.self, from: reply).changed ?? TabChanges()
        changes.reply = reply
        return changes
    }

    private struct ForwardedReply: Decodable {
        let changed: TabChanges?
        let result: UUID?
    }

    /// Runs a message the chrome posted, as posted, with `fields` (`"key":value,` each) beside its action: what it changed,
    /// and the id its reply names. Each window showing a space it touched hears its sidebar patch first.
    func tabs(_ message: Data, fields: String) throws -> (changes: TabChanges, result: UUID?) {
        let reply = try handle(Data("{\(fields)".utf8) + message.dropFirst())
        let forwarded = try JSONDecoder().decode(ForwardedReply.self, from: reply)
        var changes = forwarded.changed ?? TabChanges()
        changes.reply = reply
        return (changes, forwarded.result)
    }

    /// The recently closed, newest first; `filter` takes lilo-core's `reopenableIn` and `limit`.
    func closedEntries(_ filter: [String: Any] = [:]) -> [ClosedEntry] {
        ((try? handle("closed.list", filter)).flatMap { try? JSONSerialization.jsonObject(with: $0) } as? [[String: Any]] ?? [])
            .compactMap(ClosedEntry.init)
    }

    /// Moves in this profile's tabs of the archive file kept before lilo-core, those of `spaces`. The file keeps the tabs of
    /// the other spaces still `known` until their profile opens, and goes once none is left; lilo-core skips the tabs it
    /// knows, so after a failed write the next open moves nothing twice.
    func moveInArchive(from file: URL, spaces: Set<UUID>, known: Set<UUID>) {
        guard let data = try? Data(contentsOf: file),
              let entries = (try? JSONSerialization.jsonObject(with: data)) as? [[String: Any]] else { return }
        let space = { (entry: [String: Any]) in (entry["spaceId"] as? String).flatMap(UUID.init(uuidString:)) }
        let mine = entries.filter { space($0).map(spaces.contains) == true }.map { entry in
            var entry = entry
            // JSONEncoder's default: seconds since 2001.
            entry["archivedAt"] = Int64(((entry["archivedAt"] as? Double ?? 0) + Date.timeIntervalBetween1970AndReferenceDate) * 1000)
            return entry
        }
        let rest = entries.filter { space($0).map { known.contains($0) && !spaces.contains($0) } == true }
        do {
            if !mine.isEmpty { try handle("tabs.importLegacy", ["archive": mine]) }
            if rest.isEmpty {
                try FileManager.default.removeItem(at: file)
            } else {
                try JSONSerialization.data(withJSONObject: rest).write(to: file, options: .atomic)
            }
        } catch {
            coreLogger.error("archive move failed, kept for the next launch: \(error.localizedDescription, privacy: .public)")
        }
    }

    private static let changedPrefix = Data(#"{"changed":"#.utf8)
    private static let sidebarPrefix = Data(#"{"window":"#.utf8)

    /// Folders nest this deep at most, a root folder being at depth 1.
    nonisolated static let maxFolderDepth = 5

    /// The tab `window` shows in `space` and the space's activation history, newest last; nil when the space is unknown.
    func activity(of space: UUID, window: Int? = nil) -> (active: UUID?, history: [UUID])? {
        var payload: [String: Any] = ["space": space.uuidString]
        payload["window"] = window
        guard let reply = try? handle("tabs.space", payload),
              let object = try? JSONSerialization.jsonObject(with: reply) as? [String: Any] else { return nil }
        return ((object["active"] as? String).flatMap(UUID.init(uuidString:)),
                (object["history"] as? [String] ?? []).compactMap(UUID.init(uuidString:)))
    }

    /// The nodes right under `folder`, or the roots of `space` for nil, in sidebar order.
    func children(of folder: UUID?, inSpace space: UUID) -> [TabTreeItem] {
        var payload: [String: Any] = ["space": space.uuidString]
        payload["folder"] = folder?.uuidString
        guard let reply = try? handle("tabs.children", payload),
              let rows = try? JSONSerialization.jsonObject(with: reply) as? [[String: Any]] else { return [] }
        return rows.compactMap { Self.treeItem($0, spaceId: space, kind: $0["kind"] as? String == "folder" ? .folder : .tab) }
    }

    /// Where tab `id` sits, or nil.
    func treeItem(ofTab id: UUID) -> TabTreeItem? {
        guard let fields = tab(id, fields: ["spaceId", "parentFolderId", "section", "sortOrder"]),
              let spaceId = (fields["spaceId"] as? String).flatMap(UUID.init(uuidString:)) else { return nil }
        return Self.treeItem(fields, spaceId: spaceId, kind: .tab)
    }

    private static func treeItem(_ row: [String: Any], spaceId: UUID, kind: TabTreeItem.Kind) -> TabTreeItem? {
        guard let id = (row["id"] as? String).flatMap(UUID.init(uuidString:)),
              let section = (row["section"] as? String).flatMap(TabTreeItem.Section.init(rawValue:)) else { return nil }
        return TabTreeItem(spaceId: spaceId, kind: kind, itemId: id, parentFolderId: (row["parentFolderId"] as? String).flatMap(UUID.init(uuidString:)),
                           section: section, sortOrder: row["sortOrder"] as? Int ?? 0)
    }

    /// The tabs anywhere under `folder`, in sidebar order: `id` and the `fields` asked for, named as `tab(_:fields:)`
    /// names them; nil when `space` holds no folder of the id.
    func tabs(inFolder folder: UUID, inSpace space: UUID, fields: [String] = []) -> [[String: Any]]? {
        guard let reply = try? handle("tabs.list", ["space": space.uuidString, "folder": folder.uuidString, "fields": fields]) else { return nil }
        return try? JSONSerialization.jsonObject(with: reply) as? [[String: Any]]
    }

    /// The folders of `space`, or those under `folder` at any depth, in sidebar order, with their place.
    func folderItems(of space: UUID, in folder: UUID? = nil) -> [(item: TabTreeItem, folder: TabFolder)] {
        var payload: [String: Any] = ["space": space.uuidString]
        payload["folder"] = folder?.uuidString
        guard let reply = try? handle("folders.list", payload),
              let rows = try? JSONSerialization.jsonObject(with: reply) as? [[String: Any]] else { return [] }
        return rows.compactMap { row in
            Self.treeItem(row, spaceId: space, kind: .folder).map { ($0, TabFolder(core: row, id: $0.itemId, spaceId: space)) }
        }
    }

    /// Whether a new folder fits inside folder `id`, given the folders of its space with their place.
    static func canNestFolder(in id: UUID, among folders: [(item: TabTreeItem, folder: TabFolder)]) -> Bool {
        let parents = Dictionary(folders.map { ($0.item.itemId, $0.item.parentFolderId) }) { first, _ in first }
        var depth = 1
        var parent = parents[id] ?? nil
        while let folderId = parent {
            depth += 1
            parent = parents[folderId] ?? nil
        }
        return depth < maxFolderDepth
    }

    /// The folders of `space` in sidebar order.
    func folders(of space: UUID) -> [TabFolder] {
        guard let reply = try? handle(Data(#"{"action":"folders.list","payload":{"space":"\#(space.uuidString)"}}"#.utf8)),
              let rows = try? JSONSerialization.jsonObject(with: reply) as? [[String: Any]] else { return [] }
        return rows.compactMap { row in
            (row["id"] as? String).flatMap(UUID.init(uuidString:)).map { TabFolder(core: row, id: $0, spaceId: space) }
        }
    }

    /// The split whose pane tab `id` is, or nil.
    func splitGroup(containing id: UUID) -> SplitGroup? {
        guard let fields = tab(id, fields: ["parentFolderId", "split"]),
              let folderId = (fields["parentFolderId"] as? String).flatMap(UUID.init(uuidString:)),
              let layout = fields["split"].flatMap(SplitLayout.init(core:)) else { return nil }
        return SplitGroup(folderId: folderId, layout: layout)
    }

    /// A tab wherever it is in this profile, with its space, or nil.
    func tab(_ id: UUID) -> Tab? {
        guard let reply = try? handle(Data(#"{"action":"tabs.get","payload":{"tab":"\#(id.uuidString)"}}"#.utf8)),
              let fields = try? JSONSerialization.jsonObject(with: reply) as? [String: Any],
              let spaceId = (fields["spaceId"] as? String).flatMap(UUID.init(uuidString:)) else { return nil }
        return Tab(core: fields, spaceId: spaceId, groupId: (fields["parentFolderId"] as? String).flatMap(UUID.init(uuidString:)))
    }

    /// Fields `fields` of tab `id`, named as `tabs.list` names them, `isHidden` too; nil when no tab has the id. Read per
    /// tab at the rate extensions query, so the message is written directly rather than serialized.
    func tab(_ id: UUID, fields: [String]) -> [String: Any]? {
        let names = fields.map { "\"\($0)\"" }.joined(separator: ",")
        let message = #"{"action":"tabs.get","payload":{"tab":"\#(id.uuidString)","fields":[\#(names)]}}"#
        guard let reply = try? handle(Data(message.utf8)) else { return nil }
        return try? JSONSerialization.jsonObject(with: reply) as? [String: Any]
    }

    /// Fields `fields` of every tab of `space`, as `tab(_:fields:)` takes them, by tab.
    func tabFields(inSpace space: UUID, _ fields: [String]) -> [UUID: [String: Any]] {
        guard let reply = try? handle("tabs.list", ["space": space.uuidString, "fields": fields]),
              let rows = try? JSONSerialization.jsonObject(with: reply) as? [[String: Any]] else { return [:] }
        var byTab: [UUID: [String: Any]] = [:]
        byTab.reserveCapacity(rows.count)
        for row in rows { if let id = (row["id"] as? String).flatMap(UUID.init(uuidString:)) { byTab[id] = row } }
        return byTab
    }

    /// The folder hiding tab `id` of `spaceId`: the innermost locked one holding it, else the innermost with a lock.
    func protectingFolder(of id: UUID, spaceId: UUID) -> TabFolder? {
        guard let reply = try? handle("tabs.protectingFolder", ["tab": id.uuidString]),
              let fields = try? JSONSerialization.jsonObject(with: reply) as? [String: Any],
              let folderId = (fields["id"] as? String).flatMap(UUID.init(uuidString:)) else { return nil }
        return TabFolder(core: fields, id: folderId, spaceId: spaceId)
    }

    /// The tabs of `space`, or of every space by sort order, in sidebar order, with their space and folder.
    func tabs(inSpace space: UUID?) -> [Tab] {
        var payload: [String: Any] = ["fields": Self.listedFields]
        payload["space"] = space?.uuidString
        guard let reply = try? handle("tabs.list", payload),
              let rows = try? JSONSerialization.jsonObject(with: reply) as? [[String: Any]] else { return [] }
        return rows.compactMap(Self.listedTab)
    }

    /// For each of `spaces`, the tab last activated there and its tabs that `only` lists, in sidebar order: all the idle
    /// sweep weighs, in one call. The tabs carry only the durable fields the lifecycle reads.
    func engineTabs(inSpaces spaces: [UUID], only: Set<UUID>) -> [UUID: (tabs: [Tab], lastActive: UUID?)] {
        let fields = ["spaceId", "parentFolderId", "isPinned", "url", "kind", "isClosed", "neverSleep"]
        let payload: [String: Any] = ["spaces": spaces.map(\.uuidString), "tabs": only.map(\.uuidString), "fields": fields]
        guard let reply = try? handle("tabs.engines", payload),
              let rows = try? JSONSerialization.jsonObject(with: reply) as? [[String: Any]] else { return [:] }
        var bySpace: [UUID: (tabs: [Tab], lastActive: UUID?)] = [:]
        for row in rows {
            guard let space = (row["space"] as? String).flatMap(UUID.init(uuidString:)) else { continue }
            bySpace[space] = ((row["tabs"] as? [[String: Any]] ?? []).compactMap(Self.listedTab),
                              (row["lastActive"] as? String).flatMap(UUID.init(uuidString:)))
        }
        return bySpace
    }

    private static func listedTab(_ fields: [String: Any]) -> Tab? {
        (fields["spaceId"] as? String).flatMap(UUID.init(uuidString:)).flatMap { spaceId in
            Tab(core: fields, spaceId: spaceId, groupId: (fields["parentFolderId"] as? String).flatMap(UUID.init(uuidString:)))
        }
    }

    private static let listedFields = [
        "spaceId", "parentFolderId", "isPinned", "isBookmarked", "url", "title", "faviconDominantColor", "homeURL", "homeTitle",
        "homeFaviconDominantColor", "kind", "cwd", "resumeCommand", "customTitle", "pageColor", "agentId", "agentSessionId",
        "isClosed", "neverSleep"
    ]

    /// A change that is a window's sidebar patch: the window's number and the patch, `{"event":"browserStatePatch",...}`.
    static func sidebarPatch(_ change: Data) -> (window: Int, patch: Data)? {
        guard change.starts(with: sidebarPrefix),
              let comma = change[change.startIndex.advanced(by: sidebarPrefix.count)...].firstIndex(of: UInt8(ascii: ",")),
              let window = String(bytes: change[change.startIndex.advanced(by: sidebarPrefix.count)..<comma], encoding: .utf8).flatMap({ Int($0) })
        else { return nil }
        return (window, Data("{".utf8) + change[comma.advanced(by: 1)...])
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

    /// Moves the sidebars saved per space before lilo-core in, with `spaces`' props, then drops their tables. lilo-core
    /// fills only a tab store never written, so after a failed drop the next launch's move adds nothing and drops them again.
    private func moveInTabs(_ legacy: DatabasePool, spaces: [Space]) throws {
        guard let states = try legacy.read({ db -> [String: Any]? in
            guard try db.tableExists("spaceTabStates") else { return nil }
            var states: [String: Any] = [:]
            for row in try Row.fetchAll(db, sql: "SELECT spaceId, state FROM spaceTabStates WHERE codec = 'bplist' AND version <= 1") {
                states[row["spaceId"] as String] = try? unsafe PropertyListSerialization.propertyList(from: row["state"] as Data, format: nil)
            }
            return states
        }) else { return }
        let imported = spaces.filter { !$0.isPrivate }.map { space -> [String: Any] in
            var entry = space.coreProps
            let state = states[space.id.uuidString] as? [String: Any] ?? [:]
            let tree = state["tree"] as? [String: Any] ?? [:]
            // A dictionary keyed by UUID encodes as an array of keys and values in turn.
            let viewedAt = state["viewedAt"] as? [Any] ?? []
            var viewed: [String: Int64] = [:]
            for at in stride(from: 0, to: viewedAt.count - 1, by: 2) {
                guard let id = viewedAt[at] as? String, let date = viewedAt[at + 1] as? Date else { continue }
                viewed[id] = Int64(date.timeIntervalSince1970 * 1000)
            }
            var importedState: [String: Any] = [
                "activationHistory": state["activationHistory"] as? [String] ?? [],
                "viewedAt": viewed,
                "tree": ["pinned", "unpinned", "bookmarked"].reduce(into: [String: Any]()) { sections, section in
                    sections[section] = (tree[section] as? [Any] ?? []).compactMap(Self.legacyNode)
                }
            ]
            importedState["activeTabId"] = state["activeTabId"] as? String
            entry["state"] = importedState
            return entry
        }
        if !imported.isEmpty { try handle("tabs.importLegacy", ["spaces": imported]) }
        try legacy.write { db in try db.execute(sql: "DROP TABLE spaceTabStates; DROP TABLE IF EXISTS spaceTabStatesQuarantine") }
    }

    /// A sidebar node of a saved space as lilo-core imports it, from the plist of its Codable enum: `{"tab":{"_0":tab}}`
    /// or `{"folder":{"_0":folder}}`, whose fields lilo-core reads by the same names.
    private static func legacyNode(_ value: Any) -> [String: Any]? {
        guard let node = value as? [String: Any] else { return nil }
        if let tab = (node["tab"] as? [String: Any])?["_0"] as? [String: Any] { return tab }
        guard var folder = (node["folder"] as? [String: Any])?["_0"] as? [String: Any] else { return nil }
        folder["children"] = (folder["children"] as? [Any] ?? []).compactMap(legacyNode)
        folder["splitLayout"] = folder["splitLayout"].flatMap(legacyLayout)
        return folder
    }

    /// `{"pane":{"tabId"}}` or `{"split":{vertical, ratio, first, second}}` as lilo-core reads a layout.
    private static func legacyLayout(_ value: Any) -> [String: Any]? {
        guard let layout = value as? [String: Any] else { return nil }
        if let pane = layout["pane"] as? [String: Any] { return pane }
        guard var split = layout["split"] as? [String: Any],
              let first = split["first"].flatMap(legacyLayout), let second = split["second"].flatMap(legacyLayout) else { return nil }
        split["first"] = first
        split["second"] = second
        return split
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

    /// The data URLs of the sites of `urls` whose icon `window`'s `list`, `archivedTabs` or `sidebar`, does not hold yet,
    /// by site.
    func joinFavicons(of urls: [String], list: String, partition: String?, window: Int) -> [String: String] {
        var payload: [String: Any] = ["urls": urls, "list": list]
        payload["partition"] = partition
        do { return try JSONDecoder().decode([String: String].self, from: handle("favicons.join", payload, window: window)) } catch {
            coreLogger.error("favicon read failed: \(error.localizedDescription, privacy: .public)")
            return [:]
        }
    }

    /// Frees a private space's icons and zoom levels: it closed.
    func dropPartition(_ partition: String) {
        _ = try? handle("dropPartition", ["partition": partition])
    }

    /// Forgets which icons `window` holds: it closed, or its chrome reloaded.
    func forgetFavicons(window: Int) {
        _ = try? handle("favicons.forget", window: window)
    }

    /// Adds another browser's icons, newest first, for the sites that have none.
    func importFavicons(_ icons: [ImportedFavicon]) throws {
        try handle("favicons.import", ["icons": icons.map { ["url": "https://\($0.host)/", "dataURL": $0.dataURL] }])
    }

    // MARK: - Site permissions

    /// The user's decision on `type` for `origin`, from memory; nil when undecided. "camera and microphone" is denied when
    /// either is, allowed when both are.
    func permission(origin: String, type: String) -> Bool? {
        var origin = origin, type = type
        let decision = unsafe origin.withUTF8 { origin in
            unsafe type.withUTF8 { type in
                unsafe lilo_core_permission(core, origin.baseAddress, origin.count, type.baseAddress, type.count)
            }
        }
        return decision < 0 ? nil : decision == 1
    }

    /// Every decided origin for one permission type, true allowed.
    func permissions(ofType type: String) -> [String: Bool] {
        (try? JSONDecoder().decode([String: Bool].self, from: handle("permissions.ofType", ["type": type]))) ?? [:]
    }

    func setPermission(origin: String, type: String, granted: Bool) {
        do { try handle("permissions.set", ["origin": origin, "type": type, "allow": granted]) } catch {
            coreLogger.error("site permission write failed: \(error.localizedDescription, privacy: .public)")
        }
    }

    /// Every decision, latest first, as the chrome lists them: `{id, origin, type, decision, updatedAt}`.
    func sitePermissions() -> [[String: Any]] {
        (try? JSONSerialization.jsonObject(with: handle("permissions.list")) as? [[String: Any]]) ?? []
    }

    /// Removes the decision `id`: the origin and type it was for.
    @discardableResult
    func revokePermission(id: String) -> (origin: String, type: String)? {
        guard let revoked = try? JSONSerialization.jsonObject(with: handle("permissions.revoke", ["id": id])) as? [String: String],
              let origin = revoked["origin"], let type = revoked["type"] else { return nil }
        return (origin, type)
    }

    func clearPermissions() {
        _ = try? handle("permissions.clear")
    }

    /// Moves the site permissions of a profile database from before lilo-core in, then drops their table; an empty one
    /// stays untouched. lilo-core fills only a store never written, so after a failed drop the next launch's move adds
    /// nothing and drops the table again.
    private func moveInPermissions(_ legacy: DatabasePool) throws {
        let permissions = try legacy.read { db -> [[String: Any]] in
            guard try db.tableExists("sitePermissions") else { return [] }
            return try Row.fetchAll(db, sql: "SELECT origin, type, decision, updatedAt FROM sitePermissions").map { row in
                ["origin": row["origin"] as String, "type": row["type"] as String, "decision": row["decision"] as String,
                 "updatedAt": (row["updatedAt"] as Date).timeIntervalSince1970 * 1000]
            }
        }
        guard !permissions.isEmpty else { return }
        try handle("permissions.import", ["permissions": permissions])
        try legacy.write { db in try db.execute(sql: "DROP TABLE sitePermissions") }
    }

    // MARK: - Zoom

    /// The zoom kept for `host`, from memory: the private space's of `partition` over the profile's; nil for none.
    func zoom(forHost host: String, partition: String? = nil) -> Double? {
        var host = host, partition = partition ?? ""
        let level = unsafe host.withUTF8 { host in
            unsafe partition.withUTF8 { partition in
                unsafe lilo_core_zoom(core, host.baseAddress, host.count, partition.baseAddress, partition.count)
            }
        }
        return level.isNaN ? nil : level
    }

    /// Keeps `zoom` for `host`: any level in the private space of `partition`, none at `defaultZoom` in the profile.
    func setZoom(_ zoom: Double, forHost host: String, default defaultZoom: Double, partition: String? = nil) {
        var payload: [String: Any] = ["host": host, "zoom": zoom, "default": defaultZoom]
        payload["partition"] = partition
        do { try handle("zoom.set", payload) } catch {
            coreLogger.error("zoom write failed: \(error.localizedDescription, privacy: .public)")
        }
    }

    /// Resets the profile's zoom for `host` to the default.
    func removeZoom(forHost host: String) {
        _ = try? handle("zoom.remove", ["host": host])
    }

    /// Every host the profile keeps a zoom for.
    func zoomLevels() -> [String: Double] {
        (try? JSONDecoder().decode([String: Double].self, from: handle("zoom.list"))) ?? [:]
    }

    /// Moves the zoom levels of a profile database from before lilo-core in, then drops their table; an empty one stays
    /// untouched. lilo-core fills only a store never written, so after a failed drop the next launch's move adds nothing
    /// and drops the table again.
    private func moveInZoom(_ legacy: DatabasePool) throws {
        let levels = try legacy.read { db -> [[String: Any]] in
            guard try db.tableExists("zoomLevels") else { return [] }
            return try Row.fetchAll(db, sql: "SELECT host, zoom FROM zoomLevels").compactMap { row in
                guard let host = row["host"] as String?, let zoom = row["zoom"] as Double? else { return nil }
                return ["host": host, "zoom": zoom]
            }
        }
        guard !levels.isEmpty else { return }
        try handle("zoom.import", ["levels": levels])
        try legacy.write { db in try db.execute(sql: "DROP TABLE zoomLevels") }
    }

    // MARK: - Page states

    /// The saved interaction states of `space`'s tabs in the profile `directory`, read from lilo-core's files alone: an
    /// open core is not needed, nor the main thread.
    static func interactionStates(in directory: URL, space: UUID) -> [UUID: Data] {
        var path = directory.path(percentEncoded: false), space = space.uuidString
        var reply = unsafe LiloBytes(start: nil, length: 0)
        let error = unsafe path.withUTF8 { path in
            unsafe space.withUTF8 { space in
                unsafe lilo_core_load_states(path.baseAddress, path.count, space.baseAddress, space.count, &reply)
            }
        }
        guard error == 0, let start = unsafe reply.start else {
            if error != 0 { coreLogger.error("page states read failed: errno \(error, privacy: .public)") }
            return [:]
        }
        let packed = unsafe Data(bytesNoCopy: start, count: unsafe reply.length, deallocator: .custom { start, length in
            unsafe lilo_core_free(LiloBytes(start: start.assumingMemoryBound(to: UInt8.self), length: length))
        })
        let length = { (at: Int) in (0..<4).reduce(0) { $0 | Int(packed[packed.startIndex + at + $1]) << (8 * $1) } }
        var states: [UUID: Data] = [:]
        var at = 0
        while at + 8 <= packed.count {
            let name = at + 8, blob = name + length(at), end = blob + length(at + 4)
            guard end <= packed.count else { break }
            if let tab = String(bytes: packed[name..<blob], encoding: .utf8).flatMap(UUID.init(uuidString:)) { states[tab] = Data(packed[blob..<end]) }
            at = end
        }
        return states
    }

    /// The saved interaction states of `space`'s tabs.
    func interactionStates(of space: UUID) -> [UUID: Data] {
        Self.interactionStates(in: directory, space: space)
    }

    /// Archives `states` and makes them the saved states of `space`'s tabs on the write queue, behind every earlier save,
    /// writing only the blobs that changed; `synchronous` waits for it. An archive that yields nothing keeps the saved ones.
    func saveInteractionStates(_ states: [UUID: Any], space: UUID, synchronous: Bool) {
        // The snapshot holds no web-view reference: archiving runs off the main thread.
        nonisolated(unsafe) let states = states
        let save = {
            let entries = unsafe InteractionStateCodec.encodeAll(states, spaceId: space)
            guard !entries.isEmpty else { return }
            loggingPersistenceError("interactionStates.\(space.uuidString)") { try self.putInteractionStates(entries, space: space) }
        }
        if synchronous { writes.sync(execute: save) } else { writes.async(execute: save) }
    }

    /// Drops the saved states of every space but `spaces`, on the write queue behind every earlier save.
    func retainInteractionStates(spaces: Set<UUID>) {
        let message = ["spaces": spaces.map(\.uuidString)]
        writes.async {
            loggingPersistenceError("interactionStates.retain") { try self.handle("states.retain", message) }
        }
    }

    /// Makes `states` the saved states of `space`'s tabs, or with `import` fills a space never written with them, synced.
    private func putInteractionStates(_ states: [UUID: Data], space: UUID, import: Bool = false) throws {
        var packed = Data()
        packed.reserveCapacity(states.values.reduce(0) { $0 + 44 + $1.count })
        for (tab, blob) in states {
            let name = Data(tab.uuidString.utf8)
            for length in [name.count, blob.count] { packed.append(contentsOf: (0..<4).map { UInt8(truncatingIfNeeded: length >> (8 * $0)) }) }
            packed.append(name)
            packed.append(blob)
        }
        var space = space.uuidString
        let error = unsafe space.withUTF8 { space in
            unsafe packed.withUnsafeBytes { packed in
                unsafe lilo_core_put_states(core, space.baseAddress, space.count, packed.baseAddress?.assumingMemoryBound(to: UInt8.self),
                                            packed.count, `import`)
            }
        }
        if error != 0 { throw POSIXError(POSIXErrorCode(rawValue: error) ?? .EIO) }
    }

    /// Moves the page states of a profile database from before lilo-core in, space by space, then drops their table; an
    /// empty one stays untouched. lilo-core fills only a space never written, so after a failed drop the next launch's
    /// move adds nothing and drops the table again.
    private func moveInExtensionSettings(_ legacy: DatabasePool) throws {
        let settings = try legacy.read { db -> [[String: Any]] in
            guard try db.tableExists("extensionSettings") else { return [] }
            return try Row.fetchAll(db, sql: "SELECT extensionId, key, value FROM extensionSettings").map { row in
                ["extensionId": row["extensionId"] as String? ?? "", "key": row["key"] as String? ?? "", "value": row["value"] as String? ?? ""]
            }
        }
        guard !settings.isEmpty else { return }
        try handle("extensionSettings.import", ["settings": settings])
        try legacy.write { db in try db.execute(sql: "DROP TABLE extensionSettings") }
    }

    private func moveInDownloads(_ legacy: DatabasePool) throws {
        let items = try legacy.read { db -> [[String: Any]] in
            guard try db.tableExists("downloads") else { return [] }
            return try Row.fetchAll(db, sql: "SELECT * FROM downloads").compactMap { row in
                guard let id = row["id"] as Int64?, let url = row["url"] as String?, let startedAt = row["startedAt"] as Date? else { return nil }
                var item: [String: Any] = [
                    "id": id, "url": url, "filename": row["filename"] as String? ?? "", "destinationPath": row["destinationPath"] as String? ?? "",
                    "bytesReceived": row["bytesReceived"] as Int64? ?? 0, "totalBytes": row["totalBytes"] as Int64? ?? -1,
                    "state": row["state"] as String? ?? "interrupted", "startedAt": startedAt.timeIntervalSince1970,
                    "fileMissing": row["fileMissing"] as Bool? ?? false, "source": row["source"] as String? ?? "wk"
                ]
                item["error"] = row["error"] as String?
                item["resumeData"] = (row["resumeData"] as Data?)?.base64EncodedString()
                item["endedAt"] = (row["endedAt"] as Date?)?.timeIntervalSince1970
                item["mimeType"] = row["mimeType"] as String?
                return item
            }
        }
        guard !items.isEmpty else { return }
        try handle("downloads.import", ["items": items])
        try legacy.write { db in try db.execute(sql: "DROP TABLE downloads") }
    }

    private func moveInInteractionStates(_ legacy: DatabasePool) throws {
        let spaces = try legacy.read { db -> [String] in
            guard try db.tableExists("tabInteractionStates") else { return [] }
            return try String.fetchAll(db, sql: "SELECT DISTINCT spaceId FROM tabInteractionStates")
        }
        guard !spaces.isEmpty else { return }
        for space in spaces.compactMap(UUID.init(uuidString:)) {
            let states = try legacy.read { db in
                try Row.fetchAll(db, sql: "SELECT tabId, state FROM tabInteractionStates WHERE spaceId = ?", arguments: [space.uuidString])
            }.reduce(into: [UUID: Data]()) { states, row in
                if let tab = UUID(uuidString: row["tabId"]), let state = row["state"] as Data? { states[tab] = state }
            }
            try putInteractionStates(states, space: space, import: true)
        }
        try legacy.write { db in try db.execute(sql: "DROP TABLE tabInteractionStates") }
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

extension Tab {
    /// A tab as lilo-core writes it: `id` and its fields, a field left out being unset.
    init?(core fields: [String: Any], spaceId: UUID, groupId: UUID?) {
        guard let id = (fields["id"] as? String).flatMap(UUID.init(uuidString:)) else { return nil }
        self.init(
            id: id, url: (fields["url"] as? String).flatMap(URL.init(string:)), title: fields["title"] as? String ?? "",
            faviconDominantColor: fields["faviconDominantColor"] as? String,
            isPinned: fields["isPinned"] as? Bool ?? false, isBookmarked: fields["isBookmarked"] as? Bool ?? false,
            isClosed: fields["isClosed"] as? Bool ?? false,
            homeURL: (fields["homeURL"] as? String).flatMap(URL.init(string:)), homeTitle: fields["homeTitle"] as? String,
            homeFaviconDominantColor: fields["homeFaviconDominantColor"] as? String,
            groupId: groupId, spaceId: spaceId, kind: (fields["kind"] as? String).flatMap(Kind.init(rawValue:)) ?? .web,
            cwd: fields["cwd"] as? String, resumeCommand: fields["resumeCommand"] as? String,
            customTitle: fields["customTitle"] as? String,
            agentId: fields["agentId"] as? String, agentSessionId: fields["agentSessionId"] as? String
        )
        pageColor = fields["pageColor"] as? String
        neverSleep = fields["neverSleep"] as? Bool ?? false
    }

    /// The fields lilo-core keeps, as `tabs.create` and `tabs.import` take them.
    var coreFields: [String: Any] {
        var fields: [String: Any] = ["id": id.uuidString, "title": title, "isPinned": isPinned, "isBookmarked": isBookmarked,
                                     "isClosed": isClosed, "neverSleep": neverSleep, "kind": kind.rawValue]
        fields["url"] = url?.absoluteString
        fields["faviconDominantColor"] = faviconDominantColor
        fields["homeURL"] = homeURL?.absoluteString
        fields["homeTitle"] = homeTitle
        fields["homeFaviconDominantColor"] = homeFaviconDominantColor
        fields["cwd"] = cwd
        fields["resumeCommand"] = resumeCommand
        fields["customTitle"] = customTitle
        fields["pageColor"] = pageColor
        fields["agentId"] = agentId
        fields["agentSessionId"] = agentSessionId
        return fields
    }
}

extension TabFolder {
    /// A folder node as lilo-core writes it.
    init(core node: [String: Any], id: UUID, spaceId: UUID) {
        self.init(
            id: id, spaceId: spaceId, name: node["name"] as? String ?? "", color: node["color"] as? String ?? "#5865f2",
            isCollapsed: node["isCollapsed"] as? Bool ?? false, splitLayout: node["splitLayout"].flatMap(SplitLayout.init(core:)),
            lock: (node["lock"] as? [String: Any]).map { FolderLock(allowsBiometrics: $0["allowsBiometrics"] as? Bool ?? false) },
            isUnlocked: node["isUnlocked"] as? Bool ?? false, isAgentOwned: node["isAgentOwned"] as? Bool ?? false
        )
    }

    /// The fields lilo-core keeps, as `folders.create` and `tabs.import` take them.
    var coreFields: [String: Any] {
        var fields: [String: Any] = ["id": id.uuidString, "name": name, "color": color, "isCollapsed": isCollapsed,
                                     "isAgentOwned": isAgentOwned]
        fields["splitLayout"] = splitLayout?.coreFields
        fields["lock"] = lock.map { ["allowsBiometrics": $0.allowsBiometrics] }
        return fields
    }
}

extension SplitLayout {
    /// `{"tabId"}` or `{"vertical","ratio","first","second"}`, as lilo-core writes and reads a layout.
    init?(core value: Any) {
        guard let layout = value as? [String: Any] else { return nil }
        if let id = (layout["tabId"] as? String).flatMap(UUID.init(uuidString:)) {
            self = .pane(tabId: id)
            return
        }
        guard let first = layout["first"].flatMap(SplitLayout.init(core:)), let second = layout["second"].flatMap(SplitLayout.init(core:))
        else { return nil }
        self = .split(vertical: layout["vertical"] as? Bool ?? false, ratio: layout["ratio"] as? Double ?? 0.5, first: first, second: second)
    }

    var coreFields: [String: Any] {
        switch self {
        case let .pane(tabId):
            ["tabId": tabId.uuidString]
        case let .split(vertical, ratio, first, second):
            ["vertical": vertical, "ratio": ratio, "first": first.coreFields, "second": second.coreFields]
        }
    }
}
