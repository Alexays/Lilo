import Foundation

/// A Firefox or Zen profile, read by lilo-core.
enum FirefoxReader {
    static func read(profile: ImportProfile, kinds: Set<ImportKind>) -> ImportReadResult {
        var result = ImportReadResult()
        let read = kinds.intersection([.bookmarks, .history, .cookies, .tabs])
        result.read("firefox", ImportFiles.payload(profile.url, read), kinds: read)
        let hosts = ImportFiles.hosts(in: result.bundle.bookmarksBar + result.bundle.otherBookmarks + result.bundle.pinnedTabs + result.bundle.openTabs
            + result.bundle.favorites + result.bundle.spaces.flatMap { $0.pinned + $0.unpinned })
        result.bundle.favicons = ImportFiles.favicons("firefox.favicons", dir: profile.url, hosts: hosts)
        return result
    }
}
