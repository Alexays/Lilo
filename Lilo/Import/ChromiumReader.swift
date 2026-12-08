import Foundation

enum ChromiumReader {
    /// `arc` is Arc's sidebar file and the ids of every scanned Arc profile. Bookmarks, history and cookies are lilo-core's to
    /// read; the session, an Arc sidebar and the extensions are read here, and the cookies decrypted with the Keychain's key.
    static func read(profile: ImportProfile, kinds: Set<ImportKind>, arc: (sidebar: URL, profiles: [String])?,
                     password: () throws -> String) -> ImportReadResult {
        var result = ImportReadResult()
        let dir = profile.url
        let read = kinds.intersection([.bookmarks, .history, .cookies])
        let reply = result.read("chromium", ImportFiles.payload(dir, read), kinds: read)
        if let cookies = reply["cookies"] as? [[String: Any]] {
            result.bundle.cookies = []
            result.attempt(.cookies) { bundle in
                bundle.cookies = try decrypt(cookies, version: reply["cookieVersion"] as? Int ?? 0, password: password)
            }
        }
        if kinds.contains(.tabs) {
            result.attempt(.tabs) { bundle in
                if let arc {
                    let arc = try ArcSidebar.parse(Data(contentsOf: arc.sidebar), profile: profile.id, profiles: arc.profiles)
                    bundle.favorites = arc.favorites
                    bundle.spaces = arc.spaces
                } else {
                    guard let url = ChromiumSession.file(in: dir) else { throw ImportError.missingFile("Sessions") }
                    (bundle.pinnedTabs, bundle.openTabs) = try ChromiumSession.parse(Data(contentsOf: url))
                }
            }
        }
        if kinds.contains(.extensions) {
            result.attempt(.extensions) { bundle in
                bundle.extensions = extensions(in: dir)
                // Toolbar order; a profile that never pinned one has no Preferences entry.
                let preferences = (try? Data(contentsOf: dir.appendingPathComponent("Preferences")))
                    .flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }
                bundle.pinnedExtensionIds = (preferences?["extensions"] as? [String: Any])?["pinned_extensions"] as? [String] ?? []
            }
        }
        let hosts = ImportFiles.hosts(in: result.bundle.bookmarksBar + result.bundle.otherBookmarks + result.bundle.pinnedTabs + result.bundle.openTabs
            + result.bundle.favorites + result.bundle.spaces.flatMap { $0.pinned + $0.unpinned })
        result.bundle.favicons = ImportFiles.favicons("chromium.favicons", dir: dir, hosts: hosts)
        return result
    }

    /// The cookies with their encrypted values decrypted: the Keychain is asked only when one is. A key that opens no
    /// encrypted cookie at all is the wrong key, not a few bad rows.
    private static func decrypt(_ cookies: [[String: Any]], version: Int, password: () throws -> String) throws -> [ImportedCookie] {
        var decryptor: ChromiumCookieDecryptor?
        var encryptedCount = 0, undecryptedCount = 0
        var decrypted: [ImportedCookie] = []
        for row in cookies {
            var cookie = ImportedCookie(json: row)
            guard let encrypted = (row["encrypted"] as? String).flatMap({ Data(base64Encoded: $0) }) else {
                decrypted.append(cookie)
                continue
            }
            encryptedCount += 1
            if decryptor == nil { decryptor = ChromiumCookieDecryptor(password: try password()) }
            guard let value = try? decryptor?.decrypt(encrypted, hostKey: cookie.domain, stripsDomainHash: version >= 24) else {
                undecryptedCount += 1
                continue
            }
            cookie.value = value
            decrypted.append(cookie)
        }
        if encryptedCount > 0, undecryptedCount == encryptedCount { throw ImportError.decryption }
        return decrypted
    }

    /// Web Store extensions only (their manifest keeps Google's update URL): those are the ones
    /// Lilo can reinstall by ID.
    static func extensions(in profileURL: URL) -> [ImportedExtension] {
        let fm = FileManager.default
        let root = profileURL.appendingPathComponent("Extensions")
        let ids = (try? fm.contentsOfDirectory(atPath: root.path)) ?? []
        return ids.sorted().compactMap { id -> ImportedExtension? in
            guard id.count == 32, id.allSatisfy({ ("a"..."p").contains($0) }) else { return nil }
            // Numeric order: "10.0_0" is newer than "9.0_0".
            let versions = (try? fm.contentsOfDirectory(atPath: root.appendingPathComponent(id).path)) ?? []
            guard let version = versions.max(by: { $0.compare($1, options: .numeric) == .orderedAscending }) else { return nil }
            let dir = root.appendingPathComponent(id).appendingPathComponent(version)
            guard let data = try? Data(contentsOf: dir.appendingPathComponent("manifest.json")),
                  let manifest = try? JSONSerialization.jsonObject(with: data, options: .json5Allowed) as? [String: Any],
                  (manifest["update_url"] as? String)?.contains("clients2.google.com") == true,
                  var name = manifest["name"] as? String else { return nil }
            if name.hasPrefix("__MSG_"), name.hasSuffix("__") {
                let key = String(name.dropFirst(6).dropLast(2))
                let locale = manifest["default_locale"] as? String ?? "en"
                let messagesURL = dir.appendingPathComponent("_locales/\(locale)/messages.json")
                if let messagesData = try? Data(contentsOf: messagesURL),
                   let messages = try? JSONSerialization.jsonObject(with: messagesData, options: .json5Allowed) as? [String: [String: Any]],
                   let entry = messages.first(where: { $0.key.caseInsensitiveCompare(key) == .orderedSame })?.value,
                   let message = entry["message"] as? String {
                    name = message
                }
            }
            return ImportedExtension(id: id, name: name)
        }
    }
}

enum ArcSidebar {
    /// The spaces and favorites `profile` owns. Arc names a profile by its directory under
    /// `User Data`; one matching no scanned profile falls to the first of `profiles`.
    static func parse(_ data: Data, profile: String, profiles: [String]) throws -> (favorites: [ImportedBookmark], spaces: [ImportedSpace]) {
        guard let root = try JSONSerialization.jsonObject(with: data) as? [String: Any],
              let containers = (root["sidebar"] as? [String: Any])?["containers"] as? [Any],
              let main = containers.compactMap({ $0 as? [String: Any] }).first(where: { $0["spaces"] != nil }) else {
            throw ImportError.malformed("StorableSidebar.json")
        }
        let items = Dictionary(
            (main["items"] as? [Any] ?? []).compactMap { $0 as? [String: Any] }.compactMap { item in
                (item["id"] as? String).map { ($0, item) }
            },
            uniquingKeysWith: { first, _ in first })

        // Depth-capped so a corrupt childrenIds cycle cannot recurse forever.
        func node(_ id: String, depth: Int) -> ImportedBookmark? {
            guard depth < 32, let item = items[id], let data = item["data"] as? [String: Any] else { return nil }
            if let tab = data["tab"] as? [String: Any] {
                guard let url = tab["savedURL"] as? String, url.hasPrefix("http") else { return nil }
                return ImportedBookmark(title: item["title"] as? String ?? tab["savedTitle"] as? String ?? "", url: url)
            }
            if data["list"] != nil {
                return ImportedBookmark(title: item["title"] as? String ?? "", url: nil, children: children(id, depth: depth + 1))
            }
            if let split = data["splitView"] as? [String: Any] {
                return ImportedBookmark(title: "", url: nil, children: children(id, depth: depth + 1),
                                        splitVertical: split["layoutOrientation"] as? String == "vertical")
            }
            return nil
        }
        func children(_ id: String, depth: Int = 0) -> [ImportedBookmark] {
            (items[id]?["childrenIds"] as? [String] ?? []).compactMap { node($0, depth: depth) }
        }
        // `{"default": true}` or `{"custom": {"_0": {"directoryBasename": "Profile 1", ...}}}`.
        func owns(_ key: Any?) -> Bool {
            let owner = (((key as? [String: Any])?["custom"] as? [String: Any])?["_0"] as? [String: Any])?["directoryBasename"] as? String ?? "Default"
            return owner == profile || (!profiles.contains(owner) && profile == profiles.first)
        }

        // Profile keys and container ids alternate: each container belongs to the key before it.
        var favoritesOwner: Any?
        var favorites: [ImportedBookmark] = []
        for entry in main["topAppsContainerIDs"] as? [Any] ?? [] {
            if let id = entry as? String {
                if owns(favoritesOwner) { favorites += children(id) }
            } else {
                favoritesOwner = entry
            }
        }
        // Spaces are matched by name on a rerun: a repeated name gets a number, the same one each time, so two spaces never merge.
        var names: [String: Int] = [:]
        let spaces = (main["spaces"] as? [Any] ?? []).compactMap { $0 as? [String: Any] }.filter { owns($0["profile"]) }.map { space in
            let ids = space["containerIDs"] as? [String] ?? []
            func container(_ label: String) -> [ImportedBookmark] {
                guard let index = ids.firstIndex(of: label), index + 1 < ids.count else { return [] }
                return children(ids[index + 1])
            }
            let info = space["customInfo"] as? [String: Any]
            let iconType = info?["iconType"] as? [String: Any]
            // Older files keep only the emoji's code point.
            let icon = iconType?["emoji_v2"] as? String ?? (iconType?["emoji"] as? Int).flatMap { Unicode.Scalar($0) }.map { String(Character($0)) }
            let tone = ((info?["windowTheme"] as? [String: Any])?["primaryColorPalette"] as? [String: Any])?["midTone"] as? [String: Any]
            var color: String?
            if let red = tone?["red"] as? Double, let green = tone?["green"] as? Double, let blue = tone?["blue"] as? Double {
                // Extended sRGB components can leave 0...1.
                color = unsafe String(format: "#%02x%02x%02x", Int(min(max(red, 0), 1) * 255), Int(min(max(green, 0), 1) * 255), Int(min(max(blue, 0), 1) * 255))
            }
            let title = space["title"] as? String ?? "Arc"
            let count = names[title, default: 0] + 1
            names[title] = count
            return ImportedSpace(name: count == 1 ? title : "\(title) \(count)", icon: icon, color: color,
                                 pinned: container("pinned"), unpinned: container("unpinned"))
        }
        return (favorites, spaces)
    }
}
