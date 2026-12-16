import Foundation
import LiloCore
import os
import Security

enum ImportKind: String, CaseIterable, Sendable, Codable {
    case bookmarks, tabs, history, cookies, extensions
}

/// A bookmark or a folder (`url == nil`).
struct ImportedBookmark: Sendable, Equatable {
    var title: String
    var url: String?
    var children: [ImportedBookmark] = []
    /// Set on an Arc split view, whose children are its panes: stacked when true.
    var splitVertical: Bool?
    /// A folder's "#rrggbb" (a Chromium tab group's color).
    var color: String?
}

struct ImportedSpace: Sendable, Equatable {
    var name: String
    var icon: String?
    /// "#rrggbb".
    var color: String?
    var pinned: [ImportedBookmark]
    var unpinned: [ImportedBookmark]
}

struct ImportedVisit: Sendable, Equatable {
    var url: String
    var title: String
    var visitCount: Int
    var lastVisitedAt: Date
}

struct ImportedCookie: Sendable, Equatable {
    var domain: String
    var name: String
    var value: String
    var path: String
    /// Nil for a session cookie.
    var expires: Date?
    /// Nil when the browser keeps none.
    var created: Date?
    var isSecure: Bool
    var isHTTPOnly: Bool
    /// "lax", "strict", "none" or nil when unspecified.
    var sameSite: String?
}

struct ImportedExtension: Sendable, Equatable, Hashable, Codable {
    var id: String
    var name: String
}

/// A site's icon in another browser, by its lowercased host.
struct ImportedFavicon: Sendable, Equatable {
    /// A reader's limit: about half of what lilo-core keeps.
    static let maxCount = 500

    var host: String
    var dataURL: String
}

struct ImportBundle: Sendable {
    /// Bookmarks bar, imported as pinned items of the target space.
    var bookmarksBar: [ImportedBookmark] = []
    /// Every other bookmark root, imported as one collapsed pinned folder.
    var otherBookmarks: [ImportedBookmark] = []
    /// Arc favorites and Zen essentials, imported into the bookmarked section.
    var favorites: [ImportedBookmark] = []
    /// Arc spaces and Zen workspaces, each imported as a new Lilo space.
    var spaces: [ImportedSpace] = []
    /// Last session's open tabs (Safari, Firefox, Chromium), imported as unpinned tabs; Chromium tab groups are folders.
    var openTabs: [ImportedBookmark] = []
    /// Last session's pinned tabs (Chromium, Firefox), imported as pinned tabs.
    var pinnedTabs: [ImportedBookmark] = []
    var history: [ImportedVisit] = []
    var cookies: [ImportedCookie] = []
    var extensions: [ImportedExtension] = []
    /// Extensions pinned to Chromium's toolbar, in toolbar order.
    var pinnedExtensionIds: [String] = []
    var favicons: [ImportedFavicon] = []
}

struct ImportReadResult: Sendable {
    var bundle = ImportBundle()
    var errors: [ImportKind: String] = [:]

    /// Runs one kind's read; a failure is recorded for that kind and never stops the others.
    mutating func attempt(_ kind: ImportKind, _ body: (inout ImportBundle) throws -> Void) {
        do { try body(&bundle) } catch { errors[kind] = ImportError.cause(of: error, "Reading \(kind.rawValue)") }
    }

    /// Runs the lilo-core reader `action` for `kinds` and takes its reply; one that fails fails every kind. Returns the reply.
    @discardableResult
    mutating func read(_ action: String, _ payload: [String: Any], kinds: Set<ImportKind>) -> [String: Any] {
        guard !kinds.isEmpty else { return [:] }
        do {
            let reply = try ImportFiles.read(action, payload) as? [String: Any] ?? [:]
            take(reply)
            return reply
        } catch {
            let cause = ImportError.cause(of: error, "Reading \(action)")
            for kind in kinds { errors[kind] = cause }
            return [:]
        }
    }

    /// Takes what a lilo-core reader replied: each kind it read, and the cause of each it failed.
    mutating func take(_ reply: [String: Any]) {
        func bookmarks(_ key: String) -> [ImportedBookmark]? { (reply[key] as? [[String: Any]])?.map(ImportedBookmark.init(json:)) }
        bundle.bookmarksBar = bookmarks("bookmarksBar") ?? bundle.bookmarksBar
        bundle.otherBookmarks = bookmarks("otherBookmarks") ?? bundle.otherBookmarks
        bundle.favorites = bookmarks("favorites") ?? bundle.favorites
        bundle.openTabs = bookmarks("openTabs") ?? bundle.openTabs
        bundle.pinnedTabs = bookmarks("pinnedTabs") ?? bundle.pinnedTabs
        if let spaces = reply["spaces"] as? [[String: Any]] {
            bundle.spaces = spaces.map { space in
                ImportedSpace(name: space["name"] as? String ?? "", icon: space["icon"] as? String, color: space["color"] as? String,
                              pinned: (space["pinned"] as? [[String: Any]] ?? []).map(ImportedBookmark.init(json:)),
                              unpinned: (space["unpinned"] as? [[String: Any]] ?? []).map(ImportedBookmark.init(json:)))
            }
        }
        if let history = reply["history"] as? [[String: Any]] {
            bundle.history = history.map { visit in
                ImportedVisit(url: visit["url"] as? String ?? "", title: visit["title"] as? String ?? "",
                              visitCount: visit["visitCount"] as? Int ?? 1,
                              lastVisitedAt: Date(timeIntervalSince1970: visit["lastVisitedAt"] as? Double ?? 0))
            }
        }
        if let cookies = reply["cookies"] as? [[String: Any]] {
            bundle.cookies = cookies.map(ImportedCookie.init(json:))
        }
        for (name, failure) in reply["errors"] as? [String: [String]] ?? [:] {
            guard let kind = ImportKind(rawValue: name), let cause = failure.first else { continue }
            ImportError.logger.error("Reading \(name, privacy: .public) failed: \(failure.last ?? "", privacy: .public)")
            errors[kind] = cause
        }
    }
}

extension ImportedCookie {
    /// A cookie as a lilo-core reader replies it, its expiry in seconds since 1970.
    init(json: [String: Any]) {
        self.init(domain: json["domain"] as? String ?? "", name: json["name"] as? String ?? "", value: json["value"] as? String ?? "",
                  path: json["path"] as? String ?? "/", expires: (json["expires"] as? Double).map(Date.init(timeIntervalSince1970:)),
                  created: (json["created"] as? Double).map(Date.init(timeIntervalSince1970:)), isSecure: json["secure"] as? Bool ?? false, isHTTPOnly: json["httpOnly"] as? Bool ?? false,
                  sameSite: json["sameSite"] as? String)
    }
}

extension ImportedBookmark {
    /// A bookmark as a lilo-core reader replies it: `{"title","url"}`, or a folder `{"title","children"}`.
    init(json: [String: Any]) {
        self.init(title: json["title"] as? String ?? "", url: json["url"] as? String,
                  children: (json["children"] as? [[String: Any]] ?? []).map(ImportedBookmark.init(json:)))
    }
}

struct ImportProfile: Sendable, Equatable, Identifiable {
    var id: String
    var name: String
    var url: URL
    var kinds: [ImportKind]
    var extensions: [ImportedExtension]
}

struct ImportSource: Sendable, Equatable, Identifiable {
    enum Family: String, Sendable { case chromium, safari, firefox }

    var id: String
    var name: String
    var family: Family
    var bundleId: String
    var rootURL: URL
    /// Chromium only: the Keychain service holding the cookie encryption password.
    var keychainService: String?
    var needsFullDiskAccess: Bool
    var profiles: [ImportProfile]
}

enum ImportError: Error, Equatable {
    case missingFile(String)
    case malformed(String)
    case keychain(OSStatus)
    case decryption

    static let logger = Logger(liloCategory: "import")

    /// Logs `error` and returns the cause the summary shows: `keychain`, `locked`, `access` or `other`.
    static func cause(of error: Error, _ context: String) -> String {
        logger.error("\(context, privacy: .public) failed: \(String(describing: error), privacy: .public)")
        if case let ImportError.keychain(status) = error, status == errSecAuthFailed || status == errSecUserCanceled { return "keychain" }
        let nsError = error as NSError
        if nsError.domain == NSCocoaErrorDomain, nsError.code == NSFileReadNoPermissionError { return "access" }
        if nsError.domain == NSPOSIXErrorDomain, nsError.code == Int(EPERM) || nsError.code == Int(EACCES) { return "access" }
        return "other"
    }
}

enum ImportFiles {
    /// Runs the lilo-core reader `action` (`chromium`, `firefox`, `safari`, or one's `.favicons`) on `payload`.
    static func read(_ action: String, _ payload: [String: Any]) throws -> Any {
        let message = try JSONSerialization.data(withJSONObject: ["action": action, "payload": payload])
        var reply = unsafe LiloBytes(start: nil, length: 0)
        unsafe message.withUnsafeBytes { bytes in
            unsafe lilo_import(bytes.baseAddress?.assumingMemoryBound(to: UInt8.self), bytes.count, &reply)
        }
        guard let start = unsafe reply.start, unsafe reply.length > 0 else { throw ImportError.malformed(action) }
        let data = unsafe Data(bytesNoCopy: start, count: unsafe reply.length, deallocator: .custom { start, length in
            unsafe lilo_core_free(LiloBytes(start: start.assumingMemoryBound(to: UInt8.self), length: length))
        })
        let object = try JSONSerialization.jsonObject(with: data)
        if let error = (object as? [String: Any])?["error"] as? String { throw LiloCoreError(errorDescription: error) }
        return object
    }

    /// What a reader reads of `kinds` in `dir`.
    static func payload(_ dir: URL, _ kinds: Set<ImportKind>) -> [String: Any] {
        ["dir": dir.path(percentEncoded: false), "kinds": kinds.map(\.rawValue), "limit": LiloCore.maxRows]
    }

    /// The icons another browser keeps for `hosts`, read by the lilo-core reader `action`; none when it fails.
    static func favicons(_ action: String, dir: URL, hosts: Set<String>) -> [ImportedFavicon] {
        guard !hosts.isEmpty, let icons = try? read(action, ["dir": dir.path(percentEncoded: false), "hosts": Array(hosts)]) as? [[String: String]]
        else { return [] }
        return icons.compactMap { icon in icon["host"].flatMap { host in icon["dataURL"].map { ImportedFavicon(host: host, dataURL: $0) } } }
    }

    /// Hosts of every bookmark in a tree, to fetch favicons only for sites the import brings in.
    static func hosts(in bookmarks: [ImportedBookmark]) -> Set<String> {
        var hosts = Set<String>()
        func walk(_ items: [ImportedBookmark]) {
            for item in items {
                if let host = item.url.flatMap({ URL(string: $0)?.host?.lowercased() }) { hosts.insert(host) }
                walk(item.children)
            }
        }
        walk(bookmarks)
        return hosts
    }
}
