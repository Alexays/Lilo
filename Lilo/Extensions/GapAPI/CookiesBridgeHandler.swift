import Foundation
import Stitch

/// `cookies.get`, `getAll`, `set` and `remove` on the profile's cookies, which its Stitch session holds, with Chrome's
/// filters, host permission checks and order; `cookies.getPartitionKey` for a tab's main frame: the key of a top-level
/// document is its own site, with no cross-site ancestor. The page side adds `storeId`.
@MainActor
final class CookiesBridgeHandler: GapHandler {
    let gapActions: Set<String> = ["cookies.get", "cookies.getAll", "cookies.set", "cookies.remove", "cookies.getPartitionKey"]

    func handle(_ call: GapCall) async -> Any? {
        guard let context = call.context else { return BridgeError("No extension context.") }
        let details = call.payload["details"] as? [String: Any] ?? [:]
        guard call.action != "cookies.getPartitionKey" else {
            guard let tab = call.registry.tabAdapters(atPositions: [call.payload["tab"] as? [String: Any] ?? [:]], extensionId: call.extensionId).first ?? nil,
                  let url = tab.url(for: context) else { return BridgeError("Invalid `tabId`.") }
            guard let site = Self.site(of: url), let siteURL = URL(string: "\(site)/") else {
                return BridgeError("PartitionKey requested is not serializable.")
            }
            for checked in [siteURL, url] where !context.hasAccess(to: checked) {
                return BridgeError("No host permissions for cookies at url: \"\(checked.absoluteString)\".")
            }
            return ["partitionKey": ["topLevelSite": site, "hasCrossSiteAncestor": false]]
        }
        var (partition, flags) = ("", UInt32(0))
        if let key = details["partitionKey"] as? [String: Any] {
            if let site = key["topLevelSite"] as? String {
                guard let siteURL = URL(string: site), Self.site(of: siteURL) == site else { return BridgeError("Invalid value for CookiePartitionKey.topLevelSite.") }
                guard context.hasAccess(to: siteURL) else { return BridgeError("No host permissions for cookies at url: \"\(site)\".") }
                partition = site
            } else {
                // {} names every partition, as Chrome.
                flags |= UInt32(STITCH_COOKIE_QUERY_EVERY_PARTITION)
            }
        }
        var url = details["url"] as? String
        var target: URL?
        if url != nil || call.action != "cookies.getAll" {
            // The engine gets the URL rebuilt from what was checked: it parses as a browser does, which may read another host
            // in the text than Foundation (`http://a.test\\@b.test/`).
            guard let text = url, let parsed = URLComponents(string: text), parsed.scheme == "http" || parsed.scheme == "https",
                  parsed.host?.isEmpty == false, parsed.user == nil, parsed.password == nil, let checked = parsed.url,
                  !checked.absoluteString.contains("\\") else {
                return BridgeError("Invalid url: \"\(url ?? "")\".")
            }
            guard context.hasAccess(to: checked) else { return BridgeError("No host permissions for cookies at url: \"\(text)\".") }
            (target, url) = (checked, checked.absoluteString)
        }
        guard let session = call.registry.stitchSession?() else { return BridgeError("No cookie store found.") }
        let name = details["name"] as? String
        switch call.action {
        case "cookies.getAll":
            if let secure = details["secure"] as? Bool { flags |= UInt32(secure ? STITCH_COOKIE_QUERY_SECURE : STITCH_COOKIE_QUERY_INSECURE) }
            if let only = details["session"] as? Bool { flags |= UInt32(only ? STITCH_COOKIE_QUERY_SESSION : STITCH_COOKIE_QUERY_PERSISTENT) }
            let cookies = await session.cookies(
                url: url ?? "", name: name, domain: details["domain"] as? String ?? "", path: details["path"] as? String ?? "",
                partition: partition, flags: flags)
            return cookies.filter { cookie in Self.url(of: cookie).map { context.hasAccess(to: $0) } == true }.map(Self.details)
        case "cookies.get":
            return await session.cookies(url: url ?? "", name: name ?? "", partition: partition, flags: flags).first.map(Self.details) ?? NSNull()
        case "cookies.remove":
            _ = await session.cookies(url: url ?? "", name: name ?? "", partition: partition, flags: flags, remove: true)
            var removed: [String: Any] = ["url": url ?? "", "name": name ?? ""]
            if !partition.isEmpty { removed["partitionKey"] = ["topLevelSite": partition, "hasCrossSiteAncestor": false] }
            return removed
        default:
            guard let target else { return nil }
            return await set(details, at: target, url: url ?? "", partition: partition, in: session)
        }
    }

    /// Chrome's cookies.set: the cookie a response from `target` would store, its domain and path checked against it.
    private func set(_ details: [String: Any], at target: URL, url: String, partition: String, in session: StitchSessionRef) async -> Any? {
        let name = details["name"] as? String ?? ""
        let failed = BridgeError("Failed to parse or set cookie named \"\(name)\".")
        let host = target.host?.lowercased() ?? ""
        let path = target.path(percentEncoded: true)
        var cookie = ProfileCookie(
            name: name, value: details["value"] as? String ?? "", domain: host,
            // RFC 6265's default path: the URL's up to its last slash.
            path: details["path"] as? String ?? (path.lastIndex(of: "/").map { $0 == path.startIndex ? "/" : String(path[..<$0]) } ?? "/"))
        if let domain = (details["domain"] as? String)?.lowercased(), !domain.isEmpty {
            let bare = domain.hasPrefix(".") ? String(domain.dropFirst()) : domain
            guard host == bare || host.hasSuffix("." + bare) else { return failed }
            cookie.domain = "." + bare
        } else {
            cookie.flags |= UInt32(STITCH_COOKIE_HOST_ONLY)
        }
        let secure = details["secure"] as? Bool ?? false
        // Chrome sets no Secure cookie from an insecure URL, but a loopback one's.
        let loopback = host == "localhost" || host.hasSuffix(".localhost") || host == "[::1]" || host == "::1"
            || (host.hasPrefix("127.") && host.split(separator: ".").count == 4 && host.split(separator: ".").allSatisfy { UInt8($0) != nil })
        guard !secure || target.scheme == "https" || loopback else { return failed }
        if secure { cookie.flags |= UInt32(STITCH_COOKIE_SECURE) }
        if details["httpOnly"] as? Bool == true { cookie.flags |= UInt32(STITCH_COOKIE_HTTP_ONLY) }
        cookie.sameSite = switch details["sameSite"] as? String {
        case "no_restriction": UInt32(STITCH_SAME_SITE_NONE)
        case "lax": UInt32(STITCH_SAME_SITE_LAX)
        case "strict": UInt32(STITCH_SAME_SITE_STRICT)
        default: UInt32(STITCH_SAME_SITE_UNSPECIFIED)
        }
        cookie.expiry = (details["expirationDate"] as? NSNumber)?.doubleValue ?? 0
        cookie.partition = partition
        guard await session.importCookies([cookie]) == 1 else { return failed }
        let stored = await session.cookies(url: url, name: name, path: cookie.path, partition: partition)
        return stored.first { $0.domain == cookie.domain }.map(Self.details) ?? NSNull()
    }

    /// Chrome's cookies.Cookie, but its `storeId`.
    static func details(of cookie: ProfileCookie) -> [String: Any] {
        let sameSite = switch cookie.sameSite {
        case UInt32(STITCH_SAME_SITE_NONE): "no_restriction"
        case UInt32(STITCH_SAME_SITE_LAX): "lax"
        case UInt32(STITCH_SAME_SITE_STRICT): "strict"
        default: "unspecified"
        }
        var details: [String: Any] = [
            "name": cookie.name, "value": cookie.value, "domain": cookie.domain, "path": cookie.path,
            "hostOnly": cookie.flags & UInt32(STITCH_COOKIE_HOST_ONLY) != 0, "secure": cookie.isSecure,
            "httpOnly": cookie.flags & UInt32(STITCH_COOKIE_HTTP_ONLY) != 0, "session": cookie.expiry == 0, "sameSite": sameSite
        ]
        if cookie.expiry != 0 { details["expirationDate"] = cookie.expiry }
        if !cookie.partition.isEmpty { details["partitionKey"] = ["topLevelSite": cookie.partition, "hasCrossSiteAncestor": false] }
        return details
    }

    /// The URL Chrome checks an extension's host access to a cookie against: its domain, without its dot.
    static func url(of cookie: ProfileCookie) -> URL? {
        URL(string: "\(cookie.isSecure ? "https" : "http")://\(cookie.domain.hasPrefix(".") ? String(cookie.domain.dropFirst()) : cookie.domain)/")
    }

    /// Chrome's site of `url`: its scheme and registrable domain, nil for a URL without one.
    static func site(of url: URL) -> String? {
        guard let scheme = url.scheme?.lowercased(), scheme == "http" || scheme == "https",
              let host = url.host?.lowercased(), !host.isEmpty else { return nil }
        return "\(scheme)://\(registrableDomain(of: host))"
    }

    private typealias IsDomainTopLevel = @convention(c) (CFString) -> DarwinBoolean

    /// CFNetwork's public suffix lookup, the one WebKit uses; private, so it may be missing.
    private static let isDomainTopLevel: IsDomainTopLevel? = unsafe dlsym(UnsafeMutableRawPointer(bitPattern: -2), "_CFHostIsDomainTopLevel")
        .map { unsafe unsafeBitCast($0, to: IsDomainTopLevel.self) }

    /// The host's public suffix plus one label (eTLD+1); an IP address is its own. Without the system
    /// lookup, a host falls back to its last two labels.
    static func registrableDomain(of host: String) -> String {
        let labels = host.split(separator: ".")
        guard labels.count > 2, !host.contains(":"), Int(labels[labels.count - 1]) == nil else { return host }
        if let isDomainTopLevel {
            for start in 1..<labels.count where isDomainTopLevel(labels[start...].joined(separator: ".") as CFString).boolValue {
                return labels[(start - 1)...].joined(separator: ".")
            }
        }
        return labels.suffix(2).joined(separator: ".")
    }
}
