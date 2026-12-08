import Foundation

/// Safari, read by lilo-core.
enum SafariReader {
    /// `safariURL` is `~/Library/Safari`; `cookiesURL` the `Cookies.binarycookies` file.
    static func read(safariURL: URL, cookiesURL: URL, kinds: Set<ImportKind>) -> ImportReadResult {
        var result = ImportReadResult()
        let read = kinds.intersection([.bookmarks, .tabs, .history, .cookies])
        var payload = ImportFiles.payload(safariURL, read)
        payload["cookies"] = cookiesURL.path(percentEncoded: false)
        result.read("safari", payload, kinds: read)
        return result
    }
}
