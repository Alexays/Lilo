import Foundation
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
    var closedTabs: [UUID] = []
    var archive: [UUID] = []
    var forget: [UUID] = []
    /// The whole reply: its `result`, and the changed tab fields, `{"changed":{"tabs":{id:{field:value}}}}`.
    var reply = Data()

    /// UUIDs returned in the action's `"result"` array (e.g. `archive.add`).
    var resultIds: [UUID] {
        ((try? JSONSerialization.jsonObject(with: reply)) as? [String: Any])
            .flatMap { $0["result"] as? [String] }?.compactMap(UUID.init(uuidString:)) ?? []
    }

    private enum CodingKeys: String, CodingKey { case spaces, active, closed, closedTabs, archive, forget }

    init(reply: Data = Data()) { self.reply = reply }

    /// lilo-core leaves out what did not change.
    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        spaces = try container.decodeIfPresent([UUID].self, forKey: .spaces) ?? []
        active = try container.decodeIfPresent([Active].self, forKey: .active) ?? []
        closed = try container.decodeIfPresent(Bool.self, forKey: .closed) ?? false
        closedTabs = try container.decodeIfPresent([UUID].self, forKey: .closedTabs) ?? []
        archive = try container.decodeIfPresent([UUID].self, forKey: .archive) ?? []
        forget = try container.decodeIfPresent([UUID].self, forKey: .forget) ?? []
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
    /// Raw handle for lilo-core's direct chrome command drain; valid for this `LiloCore`'s lifetime.
    var rawHandle: OpaquePointer { unsafe core }
    /// Monotonic counter bumped when a direct Rust chrome plugin reorders tabs in this profile.
    var tabsReorderVersion: UInt64 { unsafe lilo_core_tabs_reorder_version(core) }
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

    /// Opens the stores kept in `directory`.
    init(directory: URL) throws {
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
    }

    /// Moves in the profile database and the profile's tabs from `archiveFile` kept before lilo-core, then removes them;
    /// `spaces` are the profile's, whose saved sidebars move in with them. The archive file keeps tabs belonging to other
    /// `knownSpaces` until their profile opens. A failure keeps files for the next launch, whose move adds nothing the
    /// stores already hold.
    func moveIn(spaces: [Space], archiveFile: URL? = nil, knownSpaces: [UUID] = []) {
        var payload: [String: Any] = ["spaces": spaces.filter { !$0.isPrivate }.map(\.coreProps)]
        if let archiveFile {
            payload["archiveFile"] = archiveFile.path
            payload["knownSpaces"] = knownSpaces.map(\.uuidString)
        }
        do { try handle("legacy.moveIn", payload) } catch {
            coreLogger.error("profile database move failed, kept for the next launch: \(error.localizedDescription, privacy: .public)")
        }
    }

    /// Runs `body` on the write queue, behind every write scheduled so far.
    func afterQueuedWrites(_ body: @escaping @Sendable () -> Void) {
        writes.async(execute: body)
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
    /// touched gets its sidebar patch first.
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

    /// Runs a message the chrome of `window` posted, as posted: what it changed, and the id its reply names. Each window
    /// showing a space it touched hears its sidebar patch first.
    func tabs(_ message: Data, window: Int) throws -> (changes: TabChanges, result: UUID?) {
        let reply = try handle(message, window: window)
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

    private static let changedPrefix = Data(#"{"changed":"#.utf8)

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

    /// Top-level unpinned open web tabs of `space` that may be archived, skipping `excluded` and never-sleep tabs.
    /// With `cutoff` (ms), only tabs last viewed before `cutoff` and other than the space's last active tab.
    func archiveCandidates(inSpace space: UUID, before cutoff: Int64? = nil, excluding excluded: Set<UUID> = []) -> [Tab] {
        var payload: [String: Any] = ["space": space.uuidString, "exclude": excluded.map(\.uuidString)]
        payload["before"] = cutoff
        guard let reply = try? handle("archive.candidates", payload),
              let rows = try? JSONSerialization.jsonObject(with: reply) as? [[String: Any]] else { return [] }
        return rows.compactMap(Self.listedTab)
    }

    /// One tab row resolved by `tabs.switcher` (durable fields, favicon and locked-folder masking).
    struct SwitcherTab: Decodable {
        let id: UUID
        let spaceId: UUID
        let title: String
        let url: String
        let faviconDataURL: String
        let kind: String
        let cwd: String
        let locked: Bool?
    }

    /// Resolves the Control-Tab switcher's tabs in one call: `ids` in priority order, then (when `space` is given)
    /// that space's activation history reversed and sidebar tabs, filtered by `allowedSpaces` and locked folders.
    func switcherTabs(
        ids: [UUID],
        space: UUID?,
        active: UUID?,
        allowedSpaces: [UUID],
        limit: Int
    ) -> [SwitcherTab] {
        var payload: [String: Any] = [
            "ids": ids.map(\.uuidString),
            "allowedSpaces": allowedSpaces.map(\.uuidString),
            "limit": limit
        ]
        payload["space"] = space?.uuidString
        payload["active"] = active?.uuidString
        guard let reply = try? handle("tabs.switcher", payload),
              let rows = try? JSONDecoder().decode([SwitcherTab].self, from: reply) else { return [] }
        return rows
    }

    /// Precomputed tab lifecycle eligibility evaluated inside `lilo-core` from durable tab fields,
    /// in-memory runtime overlay flags/timestamps, and profile notification permissions.
    struct TabLifecycleInfo: Decodable {
        let id: UUID
        let isClosed: Bool
        let isPinned: Bool
        let freezeProtected: Bool
        let discardProtected: Bool
        let idleDiscardProtected: Bool
        let allowsNotifications: Bool
        let lastActiveAt: Double?

        var lastActiveDate: Date? { lastActiveAt.map { Date(timeIntervalSince1970: $0 / 1000) } }
    }

    struct SpaceLifecycle: Decodable {
        let space: UUID
        let lastActive: UUID?
        let tabs: [TabLifecycleInfo]
    }

    struct SpaceTabTarget: Decodable {
        let space: UUID
        let tab: UUID
    }

    struct FootprintCandidate: Decodable {
        let space: UUID
        let tab: UUID
        let lastActiveAt: Double
    }

    struct InactiveTrimPlan: Decodable {
        let freeze: [SpaceTabTarget]
        let discard: [SpaceTabTarget]
        let evictedSpaces: [UUID]
    }

    struct InactiveTrimSpaceEval: Decodable {
        struct FrozenCandidate: Decodable {
            let tab: UUID
            let lastActiveAt: Double
        }

        let space: UUID
        let lastAccessedAt: Double
        let hasEvictable: Bool
        let alreadyFrozenCount: Int
        let evictable: [UUID]
        let overBudget: [UUID]
        let idleDiscard: [UUID]
        let frozenCandidates: [FrozenCandidate]
        let lastActiveByTab: [String: Double]
    }

    struct ActiveTrimPlan: Decodable {
        let freeze: [UUID]
        let discard: [UUID]
    }

    /// Evaluates freeze/discard eligibility for `only` tabs in `spaces` directly in `lilo-core` in one call.
    func tabsLifecycle(
        inSpaces spaces: [UUID],
        only: Set<UUID>,
        restoring: [UUID: Date] = [:],
        now: Date = Date()
    ) -> [UUID: SpaceLifecycle] {
        var payload: [String: Any] = [
            "spaces": spaces.map(\.uuidString),
            "tabs": only.map(\.uuidString),
            "now": now.timeIntervalSince1970 * 1000
        ]
        if !restoring.isEmpty {
            payload["restoring"] = Dictionary(uniqueKeysWithValues: restoring.map { ($0.key.uuidString, $0.value.timeIntervalSince1970 * 1000) })
        }
        guard let reply = try? handle("tabs.lifecycle", payload),
              let rows = try? JSONDecoder().decode([SpaceLifecycle].self, from: reply) else { return [:] }
        return Dictionary(uniqueKeysWithValues: rows.map { ($0.space, $0) })
    }

    /// Runs a pre-sorted `tabs.lifecycle` plan mode (`freeze`, `footprint`, `inactiveTrim`, `activeTrim`, `folderDiscard`).
    func tabsLifecyclePlan<T: Decodable>(_ payload: [String: Any], as type: T.Type) -> T? {
        guard let reply = try? handle("tabs.lifecycle", payload) else { return nil }
        return try? JSONDecoder().decode(type, from: reply)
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

    /// Pushes `url`'s site icon directly to each window showing `space` whose sidebar does not hold it yet.
    func pushFavicon(url: String, space: UUID, partition: String?) {
        var payload: [String: Any] = ["space": space.uuidString, "url": url]
        payload["partition"] = partition
        do { try handle("favicons.push", payload) } catch {
            coreLogger.error("favicon push failed: \(error.localizedDescription, privacy: .public)")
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

    /// Posts the loading, history and error of tab `id`'s page to the chrome, as lilo-core reads them from the engine;
    /// `lost` is the URL no page could be made for, which the tab shows lost while it has none.
    func pageChanged(_ id: UUID, lost: URL? = nil) {
        var lost = lost?.absoluteString ?? ""
        unsafe withUnsafeBytes(of: id.uuid) { tab in
            unsafe lost.withUTF8 { unsafe lilo_tab_page_changed(core, tab.baseAddress?.assumingMemoryBound(to: UInt8.self), $0.baseAddress, $0.count) }
        }
    }

    /// Updates in-memory per-tab runtime fields in lilo-core (zero disk writes) and posts an exact `browserStatePatch`.
    func updateRuntime(_ id: UUID, fields: [String: Any]) {
        guard !fields.isEmpty else { return }
        var payload = fields
        payload["tab"] = id.uuidString
        _ = try? handle("tabs.runtime", payload)
    }

    /// Resets transient engine runtime fields for `id` in lilo-core and posts an exact `browserStatePatch`.
    func discardRuntime(_ id: UUID) {
        _ = try? handle(Data(#"{"action":"tabs.runtimeDiscard","payload":{"tab":"\#(id.uuidString)"}}"#.utf8))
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

    /// Makes `states` the saved states of `space`'s tabs, synced.
    private func putInteractionStates(_ states: [UUID: Data], space: UUID) throws {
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
                                            packed.count)
            }
        }
        if error != 0 { throw POSIXError(POSIXErrorCode(rawValue: error) ?? .EIO) }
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

    /// The durable fields that differ between `old` and `self`, ready for `tabs.update`; empty when only runtime changed.
    func durableUpdatePayload(from old: Tab) -> [String: Any] {
        var payload: [String: Any] = [:]
        if old.url != url { payload["url"] = url?.absoluteString ?? NSNull() }
        if old.title != title { payload["title"] = title }
        if old.faviconDominantColor != faviconDominantColor { payload["faviconDominantColor"] = faviconDominantColor ?? NSNull() }
        if old.homeURL != homeURL { payload["homeURL"] = homeURL?.absoluteString ?? NSNull() }
        if old.homeTitle != homeTitle { payload["homeTitle"] = homeTitle ?? NSNull() }
        if old.homeFaviconDominantColor != homeFaviconDominantColor { payload["homeFaviconDominantColor"] = homeFaviconDominantColor ?? NSNull() }
        if old.cwd != cwd { payload["cwd"] = cwd ?? NSNull() }
        if old.resumeCommand != resumeCommand { payload["resumeCommand"] = resumeCommand ?? NSNull() }
        if old.pageColor != pageColor { payload["pageColor"] = pageColor ?? NSNull() }
        if old.agentId != agentId { payload["agentId"] = agentId ?? NSNull() }
        if old.agentSessionId != agentSessionId { payload["agentSessionId"] = agentSessionId ?? NSNull() }
        return payload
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
