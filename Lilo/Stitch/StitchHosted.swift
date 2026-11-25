import AppKit
import OSLog
import Security
import StitchC
import WebKit

private let logger = Logger(liloCategory: "stitch")

/// A request of a page or a profile waiting on Lilo, answered once; one dropped unanswered gets Chrome's default.
@MainActor
final class StitchRequest {
    private var reply: StitchReply

    init(_ reply: StitchReply) { self.reply = reply }

    /// A STITCH_DECISION_*: `text` is a prompt's answer, a path, a user or JSON, `secret` a password.
    func answer(_ decision: UInt32, text: String = "", secret: String = "") {
        guard reply.raw != 0 else { return }
        let status = text.withCString { text in
            secret.withCString { secret in
                var answer = unsafe StitchAnswer()
                unsafe answer.decision = decision
                unsafe answer.text = StitchText(text: text, length: strlen(text))
                unsafe answer.secret = StitchText(text: secret, length: strlen(secret))
                return unsafe stitch_reply(reply, &answer)
            }
        }
        reply = StitchReply()
        // A request of a page or profile gone meanwhile is gone with it.
        if status != STITCH_STATUS_OK, status != STITCH_STATUS_GONE { logger.error("stitch reply: status \(status.rawValue)") }
    }

    /// The reply for the call that answers it itself (a page opening a new-page request): nil once answered.
    func take() -> StitchReply? {
        guard reply.raw != 0 else { return nil }
        defer { reply = StitchReply() }
        return reply
    }

    isolated deinit {
        if reply.raw != 0 { _ = unsafe stitch_reply(reply, nil) }
    }
}

/// A profile's network and storage for its Stitch tabs: one per website data store, made with its first tab and destroyed
/// with its last, so a profile that never opens one pays nothing. Its pages run in sandboxed "Lilo Web Content" processes on
/// the engine's thread, which pushes what changed to the main queue: nothing runs here between two of its updates.
@MainActor
@safe final class StitchSessionRef {
    private(set) var handle = StitchProfile()
    /// The website data store it serves.
    let identifier: String
    /// The pages of the profile, which its updates go to.
    private var pages: [UInt64: WeakPage] = [:]
    /// What each saved download is told when the engine reports its progress.
    private var downloads: [UInt64: (StitchEvent) -> Void] = unsafe [:]
    /// The sites whose policy Lilo set, so a site the settings no longer name gets its policy removed.
    var policySites: Set<String> = []
    /// The hash of the filter lists the session blocks with, so an unchanged set is not compiled again.
    var filtersHash = ""
    /// The extensions loaded, by Lilo's id, as last loaded; Stitch's own id for each, empty while it loads.
    private var extensions: [String: (load: StitchExtensionLoad, stitchId: String)] = [:]
    /// The extensions last asked for, applied again as each load ends.
    private var wantedExtensions: [String: StitchExtensionLoad] = [:]
    /// The loads under way, by their tag, for Lilo's id.
    private var extensionLoads: [UInt64: String] = [:]
    private var nextTag: UInt64 = 1
    /// The observers that keep `extensions` in step with the profile's.
    var extensionObservers: [NSObjectProtocol] = []
    /// The profile whose extensions the session runs.
    weak var extensionRegistry: ProfileExtensionRegistry?
    /// The context menu items each extension added, by Lilo's extension id, in creation order.
    var extensionMenus: [String: [[String: Any]]] = [:]
    /// Answers the extension calls the engine leaves to Lilo; a notice expects no answer.
    var onExtensionAsk: ((StitchSessionRef, ExtensionAsk) -> Void)?
    /// Gives each page the tab state its extensions see; run once per turn after `extensionTabsChanged`.
    var syncExtensionTabs: ((StitchSessionRef) -> Void)?
    private var extensionTabsSyncScheduled = false
    /// The realms given credentials, as "<origin> <realm>": asked again, the server refused them.
    private var answeredRealms: Set<String> = []
    private static var sessions: [String: Weak] = [:]

    private struct Weak { weak var session: StitchSessionRef? }
    private struct WeakPage { weak var page: StitchHostedPage? }

    /// The key sealing the profiles' Stitch cookies, made once and kept in the keychain as Chrome keeps its Safe Storage
    /// key. When the keychain cannot give or keep it, a key for this run alone: those cookies do not outlive the app.
    private static let cookieKey: [UInt8] = {
        var key = [UInt8](repeating: 0, count: 32)
        _ = unsafe SecRandomCopyBytes(kSecRandomDefault, key.count, &key)
        // Each test build is signed anew, so the keychain would ask for the login password on every run.
        if ProcessInfo.isRunningUnderXCTest { return key }
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: BuildIdentity.appIdentifier + ".stitch-cookies",
            kSecAttrAccount as String: "cookies"
        ]
        var result: CFTypeRef?
        let status = unsafe SecItemCopyMatching(query.merging([kSecReturnData as String: true]) { $1 } as CFDictionary, &result)
        if status == errSecSuccess, let data = result as? Data, data.count == 32 { return [UInt8](data) }
        // A key the keychain holds but would not give (locked, refused) is kept for the runs that can read it.
        guard status == errSecItemNotFound else {
            logger.error("stitch cookie key: keychain read failed (\(status))")
            return key
        }
        let item = query.merging([
            kSecValueData as String: Data(key),
            kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        ]) { $1 }
        if SecItemAdd(item as CFDictionary, nil) != errSecSuccess { logger.error("stitch cookie key: not stored in the keychain") }
        return key
    }()

    /// The engine's programs ship beside the app's executable, named as Activity Monitor shows their processes.
    private static func programPath(_ name: String) -> String {
        Bundle.main.executableURL?.deletingLastPathComponent().appendingPathComponent(name).path ?? ""
    }

    /// Whether this build can run Stitch tabs: the helper is beside the app.
    static var isAvailable: Bool { FileManager.default.isExecutableFile(atPath: programPath("Lilo Web Content")) }

    /// The process's Stitch thread, which runs every profile and page: made with the first profile, kept for the app's life.
    private static let engine: StitchEngine? = {
        let names = ["Lilo Web Content", "Lilo Media", "Lilo WebRTC", "Lilo GPU"]
        let paths = unsafe names.map { unsafe strdup(programPath($0)) }
        defer { unsafe paths.forEach { unsafe free($0) } }
        let text = { (path: UnsafeMutablePointer<CChar>?) in unsafe StitchText(text: path, length: path.map { unsafe strlen($0) } ?? 0) }
        var engine = StitchEngine()
        var config = unsafe StitchEngineConfig()
        unsafe config.helper_path = text(paths[0])
        unsafe config.media_path = text(paths[1])
        unsafe config.rtc_path = text(paths[2])
        unsafe config.gpu_path = text(paths[3])
        unsafe config.queue.post = { _, work, arg in
            guard let work = unsafe work else { return }
            let arg = UInt(bitPattern: arg)
            DispatchQueue.main.async { unsafe work(UnsafeMutableRawPointer(bitPattern: arg)) }
        }
        let status = unsafe stitch_engine_create(&config, &engine)
        guard status == STITCH_STATUS_OK else {
            logger.error("stitch engine create: status \(status.rawValue)")
            return nil
        }
        let created = engine
        let notices = [
            (NotificationCenter.default, Notification.Name.NSProcessInfoPowerStateDidChange),
            (NotificationCenter.default, .NSSystemTimeZoneDidChange),
            (NSWorkspace.shared.notificationCenter, NSWorkspace.accessibilityDisplayOptionsDidChangeNotification)
        ]
        // Kept for the app's life, as the engine is.
        for (center, name) in notices {
            _ = center.addObserver(forName: name, object: nil, queue: .main) { _ in MainActor.assumeIsolated { setEnvironment(created) } }
        }
        appearanceObservation = NSApp?.observe(\.effectiveAppearance) { _, _ in MainActor.assumeIsolated { setEnvironment(created) } }
        setEnvironment(created)
        return created
    }()

    private static var appearanceObservation: NSKeyValueObservation?

    /// The user's system settings, the same for every page: the engine applies what differs from the last.
    private static func setEnvironment(_ engine: StitchEngine) {
        NSTimeZone.resetSystemTimeZone()
        let zone = TimeZone.current.identifier
        let workspace = NSWorkspace.shared
        let dark = NSApp?.effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
        let status = zone.withCString { text in
            var environment = unsafe StitchEnvironment()
            unsafe environment.color_scheme = UInt32(dark ? STITCH_COLOR_SCHEME_DARK : STITCH_COLOR_SCHEME_LIGHT)
            unsafe environment.reduced_motion = workspace.accessibilityDisplayShouldReduceMotion
            unsafe environment.increased_contrast = workspace.accessibilityDisplayShouldIncreaseContrast
            unsafe environment.low_power = ProcessInfo.processInfo.isLowPowerModeEnabled
            unsafe environment.time_zone = StitchText(text: text, length: zone.utf8.count)
            return unsafe stitch_engine_set_environment(engine, &environment)
        }
        if status != STITCH_STATUS_OK { logger.error("stitch environment: status \(status.rawValue)") }
    }

    /// The sessions that have pages now.
    static var live: [StitchSessionRef] { sessions.values.compactMap(\.session) }

    /// The session of the store `identifier`: on disk under `directory` for a persistent store, nil for a private one.
    static func shared(identifier: String, directory: URL?) throws -> StitchSessionRef {
        if let session = sessions[identifier]?.session { return session }
        let session = try StitchSessionRef(identifier: identifier, directory: directory)
        sessions[identifier] = Weak(session: session)
        return session
    }

    private init(identifier: String, directory: URL?) throws {
        self.identifier = identifier
        guard Self.isAvailable, let engine = Self.engine else {
            throw StitchError(status: STITCH_STATUS_UNSUPPORTED, message: "no Stitch engine in this build")
        }
        let profile = directory?.path ?? ""
        let key = directory == nil ? [] : Self.cookieKey
        var handle = StitchProfile()
        let status = profile.withCString { profileText in
            unsafe key.withUnsafeBufferPointer { keyBytes in
                var config = unsafe StitchProfileConfig()
                unsafe config.directory = StitchText(text: profileText, length: profile.utf8.count)
                unsafe config.flags = UInt32(STITCH_PROFILE_REMOTE) | UInt32(STITCH_PROFILE_ASK_CREDENTIALS) | UInt32(STITCH_PROFILE_EXTENSION_HOST)
                unsafe config.cookie_key = keyBytes.baseAddress
                unsafe config.cookie_key_length = keyBytes.count
                // The profile is destroyed before this object goes: no update comes after.
                unsafe config.delegate.context = Unmanaged.passUnretained(self).toOpaque()
                unsafe config.delegate.update = { context, update in
                    guard let context = unsafe context, let update = unsafe update else { return }
                    MainActor.assumeIsolated {
                        unsafe Unmanaged<StitchSessionRef>.fromOpaque(context).takeUnretainedValue().apply(update.pointee)
                    }
                }
                return unsafe stitch_profile_create(engine, &config, &handle)
            }
        }
        try StitchError.check(status)
        self.handle = handle
    }

    isolated deinit {
        extensionObservers.forEach(NotificationCenter.default.removeObserver)
        let status = stitch_profile_destroy(handle)
        if status != STITCH_STATUS_OK { logger.error("stitch profile destroy: status \(status.rawValue)") }
    }

    func add(_ page: StitchHostedPage) { pages[page.handle] = WeakPage(page: page) }
    func remove(_ page: StitchHostedPage) { pages[page.handle] = nil }

    /// A page's update goes to its page; the profile's own carries its requests.
    private func apply(_ update: StitchUpdate) {
        guard unsafe update.view.raw == 0 else {
            unsafe pages[update.view.raw]?.page?.apply(update)
            return
        }
        for unsafe event in unsafe UnsafeBufferPointer(start: update.events, count: update.event_count) {
            switch unsafe event.kind {
            case UInt32(STITCH_EVENT_DOWNLOAD_PROGRESS):
                guard let report = unsafe downloads[event.id] else { continue }
                if unsafe event.download_state == UInt32(STITCH_DOWNLOAD_DONE) || event.download_state == UInt32(STITCH_DOWNLOAD_FAILED) {
                    unsafe cancelDownload(event.id)
                }
                unsafe report(event)
            case UInt32(STITCH_EVENT_CREDENTIALS): unsafe challenge(event)
            case UInt32(STITCH_EVENT_EXTENSION_CALL), UInt32(STITCH_EVENT_EXTENSION_NOTICE): unsafe extensionAsk(event)
            case UInt32(STITCH_EVENT_DONE): unsafe done(event)
            // No client certificate picker on Stitch tabs: unanswered, the load ends on its SslClientAuthCertNeeded error page
            // and the host's next request asks again.
            default: break
            }
        }
    }

    /// A tagged call ended: an extension's load, or the profile's build (tag 0), which failed.
    private func done(_ event: StitchEvent) {
        let error = unsafe StitchHostedPage.string(event.error.message)
        guard let id = unsafe extensionLoads.removeValue(forKey: event.id) else {
            if unsafe event.id == 0 { logger.error("stitch profile could not be built: \(error, privacy: .public)") }
            return
        }
        guard unsafe event.error.domain == UInt32(STITCH_ERROR_DOMAIN_NONE) else {
            logger.error("stitch extension load \(id, privacy: .public): \(error, privacy: .public)")
            extensions[id] = nil
            return
        }
        let stitchId = unsafe StitchHostedPage.string(event.name)
        guard extensions[id] != nil else {
            // Unloaded while it loaded.
            let status = unsafe stitch_profile_remove_extension(handle, stitchId, stitchId.utf8.count)
            if status != STITCH_STATUS_OK { logger.error("stitch extension remove: status \(status.rawValue)") }
            return
        }
        extensions[id]?.stitchId = stitchId
        setExtensions(wantedExtensions)
    }

    /// The work waiting for WebKit's cookies to be imported (`importCookies`), nil when none is under way, so a new
    /// session's first request already carries them.
    private var cookieWaiters: [() -> Void]?

    /// Runs `body` once the cookies being imported are in the session, at once when none are being imported.
    func afterCookies(_ body: @escaping () -> Void) {
        if cookieWaiters == nil { body() } else { cookieWaiters?.append(body) }
    }

    /// Imports every cookie `store` holds, once, as the cookies of the browser the user leaves: they replace the
    /// session's of the same name, domain, path and partition, and those only the session has stay.
    func importCookies(from store: WKHTTPCookieStore) {
        guard cookieWaiters == nil else { return }
        cookieWaiters = []
        store.getAllCookies { [weak self] cookies in
            guard let self else { return }
            var texts: [String] = []
            texts.reserveCapacity(cookies.count * 5)
            for cookie in cookies {
                let partition = cookie.properties?[HTTPCookiePropertyKey("StoragePartition")] as? String ?? ""
                texts += [cookie.name, cookie.value, cookie.domain, cookie.path,
                          partition.isEmpty || partition.contains("://") ? partition : "https://" + partition]
            }
            let status = unsafe texts.withUTF8Texts { text in
                let list = unsafe cookies.enumerated().map { index, cookie in
                    let sameSite = switch cookie.sameSitePolicy?.rawValue.lowercased() {
                    // WebKit reads a cookie without SameSite as None, which Chrome refuses without Secure: Chrome's default then.
                    case "none" where cookie.isSecure: STITCH_SAME_SITE_NONE
                    case "lax": STITCH_SAME_SITE_LAX
                    case "strict": STITCH_SAME_SITE_STRICT
                    default: STITCH_SAME_SITE_UNSPECIFIED
                    }
                    let flags = (cookie.isSecure ? UInt32(STITCH_COOKIE_SECURE) : 0)
                        | (cookie.isHTTPOnly ? UInt32(STITCH_COOKIE_HTTP_ONLY) : 0)
                        | (cookie.domain.hasPrefix(".") ? 0 : UInt32(STITCH_COOKIE_HOST_ONLY))
                    return unsafe StitchCookie(
                        name: text[index * 5], value: text[index * 5 + 1], domain: text[index * 5 + 2], path: text[index * 5 + 3],
                        partition: text[index * 5 + 4], expiry: cookie.expiresDate?.timeIntervalSince1970 ?? 0,
                        flags: flags, same_site: UInt32(sameSite)
                    )
                }
                return unsafe stitch_profile_import_cookies(handle, list, list.count, 0)
            }
            if status != STITCH_STATUS_OK { logger.error("stitch cookie import: status \(status.rawValue)") }
            // The engine takes its calls in order: a page made from now on finds the cookies in.
            let waiters = cookieWaiters ?? []
            cookieWaiters = nil
            waiters.forEach { $0() }
        }
    }

    /// Loads the extensions of `wanted` the session lacks or has another version of, and removes the others: pages
    /// loaded from now on run them.
    func setExtensions(_ wanted: [String: StitchExtensionLoad]) {
        wantedExtensions = wanted
        for (id, loaded) in extensions {
            if let load = wanted[id], load.path == loaded.load.path, load.version == loaded.load.version, load.flags == loaded.load.flags { continue }
            // One still loading is removed when its load ends.
            if !loaded.stitchId.isEmpty {
                let status = unsafe stitch_profile_remove_extension(handle, loaded.stitchId, loaded.stitchId.utf8.count)
                if status != STITCH_STATUS_OK { logger.error("stitch extension remove: status \(status.rawValue)") }
            }
            extensions[id] = nil
            extensionMenus[id] = nil
        }
        for (id, load) in wanted {
            if extensions[id] == nil {
                let tag = nextTag
                nextTag += 1
                let flags = load.flags | (load.userScripts ? UInt32(STITCH_EXTENSION_USER_SCRIPTS) : 0)
                let status = unsafe stitch_profile_load_extension(handle, load.path, load.path.utf8.count, flags, tag)
                guard status == STITCH_STATUS_OK else {
                    logger.error("stitch extension load \(id, privacy: .public): status \(status.rawValue)")
                    continue
                }
                extensionLoads[tag] = id
                extensions[id] = (load, "")
            }
            guard let loaded = extensions[id], !loaded.stitchId.isEmpty, loaded.load.userScripts != load.userScripts else { continue }
            let flags = load.flags | (load.userScripts ? UInt32(STITCH_EXTENSION_USER_SCRIPTS) : 0)
            let status = unsafe stitch_profile_set_extension_flags(handle, loaded.stitchId, loaded.stitchId.utf8.count, flags)
            if status != STITCH_STATUS_OK { logger.error("stitch extension flags: status \(status.rawValue)") }
            extensions[id]?.load.userScripts = load.userScripts
        }
    }

    var hasExtensions: Bool { !extensions.isEmpty }

    /// An extension call that needs Lilo's interface: `extensionId` is Lilo's id, `args` the call's arguments as the
    /// extension gave them, `tab` the calling page's tab id (-1 for a background). A notice takes no answer.
    struct ExtensionAsk {
        let request: StitchRequest
        let extensionId: String
        let name: String
        let args: [Any]
        let tab: Int32
        let isNotice: Bool
    }

    private func extensionAsk(_ event: StitchEvent) {
        let (stitchId, name, args) = unsafe (StitchHostedPage.string(event.name), StitchHostedPage.string(event.method), StitchHostedPage.string(event.text))
        let request = unsafe StitchRequest(event.reply)
        let isNotice = unsafe event.kind == UInt32(STITCH_EVENT_EXTENSION_NOTICE)
        guard let id = extensions.first(where: { $0.value.stitchId == stitchId })?.key, let onExtensionAsk else {
            if !isNotice { failExtensionAsk(request, "\(name) is not available") }
            return
        }
        let values = (try? JSONSerialization.jsonObject(with: Data(args.utf8))) as? [Any] ?? []
        unsafe onExtensionAsk(self, ExtensionAsk(request: request, extensionId: id, name: name, args: values, tab: event.tab, isNotice: isNotice))
    }

    /// Answers `request` with `result`, any JSON value; nil is `null`.
    func answerExtensionAsk(_ request: StitchRequest, _ result: Any?) {
        let json = (try? JSONSerialization.data(withJSONObject: result ?? NSNull(), options: .fragmentsAllowed)).flatMap { String(bytes: $0, encoding: .utf8) }
        request.answer(UInt32(STITCH_DECISION_ALLOW), text: json ?? "null")
    }

    /// Fails `request` with `message`, the call's lastError.
    func failExtensionAsk(_ request: StitchRequest, _ message: String) {
        request.answer(UInt32(STITCH_DECISION_DENY), text: message)
    }

    /// Dispatches Lilo's event `name` (as "action.onClicked") with `args` to the extension of Lilo's `id`: false when it is
    /// not loaded here or may not hear it.
    @discardableResult
    func extensionEvent(_ id: String, _ name: String, _ args: [Any]) -> Bool {
        guard let stitchId = extensions[id]?.stitchId, !stitchId.isEmpty,
              let data = try? JSONSerialization.data(withJSONObject: args) else { return false }
        let status = unsafe data.withUnsafeBytes { bytes in
            unsafe stitch_profile_send_extension_event(
                handle, stitchId, stitchId.utf8.count, name, name.utf8.count, bytes.baseAddress, bytes.count
            )
        }
        return status == STITCH_STATUS_OK
    }

    /// The tabs' order, activation or window changed: their state reaches the engine once, at the end of the turn.
    func extensionTabsChanged() {
        guard !extensions.isEmpty, syncExtensionTabs != nil, !extensionTabsSyncScheduled else { return }
        extensionTabsSyncScheduled = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            extensionTabsSyncScheduled = false
            syncExtensionTabs?(self)
        }
    }

    /// Blocks with `lists` (Adblock Plus syntax), compiled on the engine's threads; none blocks nothing.
    func setFilters(_ lists: [String]) throws {
        let status = unsafe lists.withUTF8Texts { texts in unsafe stitch_profile_set_filters(handle, texts.baseAddress, texts.count) }
        try StitchError.check(status)
    }

    /// The policy of `site` and its subdomains, the session's own for an empty site; nil removes it.
    func setSitePolicy(_ site: String, _ policy: StitchSitePolicy?) throws {
        let status = if var policy {
            unsafe stitch_profile_set_site_policy(handle, site, site.utf8.count, &policy)
        } else {
            unsafe stitch_profile_set_site_policy(handle, site, site.utf8.count, nil)
        }
        try StitchError.check(status)
    }

    /// The user's languages, BCP 47 tags, most preferred first, and minimum font size; preloading stays on, as Chrome's.
    func setSettings(languages: [String], minimumFontSize: Int) throws {
        let status = unsafe languages.withUTF8Texts { texts in
            var settings = unsafe StitchProfileSettings()
            unsafe settings.languages = texts.baseAddress
            unsafe settings.language_count = texts.count
            unsafe settings.fonts.minimum_size = UInt32(min(max(minimumFontSize, 0), 72))
            unsafe settings.preload = true
            return unsafe stitch_profile_set_settings(handle, &settings)
        }
        try StitchError.check(status)
    }

    /// Writes `download` to a new file at `path`; `progress` hears each change the engine reports, until it ends.
    func saveDownload(_ download: StitchHostedPage.Download, to path: String, progress: @escaping (StitchEvent) -> Void) {
        download.request.answer(UInt32(STITCH_DECISION_ALLOW), text: path)
        unsafe downloads[download.id] = unsafe progress
    }

    /// Stops download `id`, deleting its file unless it is done, and forgets it.
    func cancelDownload(_ id: UInt64) {
        unsafe downloads[id] = nil
        let status = stitch_profile_cancel_download(handle, id)
        if status != STITCH_STATUS_OK { logger.error("stitch download cancel: status \(status.rawValue)") }
    }

    /// A server's or a proxy's request for credentials, asked by the tab whose page has its origin.
    struct Challenge {
        let request: StitchRequest
        let url: URL
        let realm: String
        let isProxy: Bool
        /// The realm was given credentials before, which the server refused.
        let isRetry: Bool
    }

    /// Hands the challenge to the tab of its origin, else to a loading tab; one no tab takes is answered without
    /// credentials, its 401 the response.
    private func challenge(_ event: StitchEvent) {
        let (url, realm) = unsafe (URL(string: StitchHostedPage.string(event.url)), StitchHostedPage.string(event.text))
        let request = unsafe StitchRequest(event.reply)
        let origin = { (url: URL?) in url.map { "\($0.scheme ?? "")://\($0.host() ?? ""):\($0.port ?? 0)" } }
        let tabs = pages.values.compactMap { $0.page?.tab }
        guard let url, let tab = tabs.first(where: { origin($0.url) == origin(url) }) ?? tabs.first(where: \.isLoading),
              let ask = tab.onCredentials else { return request.answer(UInt32(STITCH_DECISION_DENY)) }
        let key = "\(origin(url) ?? "") \(realm)"
        let isRetry = !answeredRealms.insert(key).inserted
        unsafe ask(tab, Challenge(request: request, url: url, realm: realm, isProxy: event.proxy, isRetry: isRetry))
    }

    /// Sends the request of the challenge again with the credentials, or without them for a nil `user`.
    func answerChallenge(_ challenge: Challenge, user: String?, password: String) {
        guard let user else { return challenge.request.answer(UInt32(STITCH_DECISION_DENY)) }
        challenge.request.answer(UInt32(STITCH_DECISION_ALLOW), text: user, secret: password)
    }
}

/// An extension as a Stitch session loads it: the folder Chrome would read, the version there (an update replaces the
/// folder in place), the STITCH_EXTENSION_ flags, and the user's "Allow User Scripts" toggle.
struct StitchExtensionLoad: Equatable {
    var path: String
    var version: String
    var flags: UInt32
    var userScripts: Bool
}

/// A web page in a helper of a session: what its updates told, and the page calls a hosted page answers.
@MainActor
@safe final class StitchHostedPage {
    /// The view's handle, which the page calls take.
    let handle: StitchPage
    /// Destroying the session destroys its pages: it lives as long as they do.
    let session: StitchSessionRef
    /// The element DevTools highlights, drawn over the page's frame while its window is open.
    var highlight: CALayer?
    /// The tab showing the page, which its credentials are asked of.
    weak var tab: StitchTabView?
    /// The view the page shows in: a view that lost it to another detaches nothing.
    private(set) weak var attachedView: NSView?
    /// Hears each update once the page's state took it: what changed and the page's events, borrowed for the call.
    var onUpdate: ((StitchUpdate) -> Void)?

    private(set) var url: String
    private(set) var title = ""
    private(set) var isLoading = true
    private(set) var progress: Float = 0.1
    private(set) var history = (index: 0, count: 1)
    /// Why the last navigation failed, "<url>: <net error>", or why the helper ended; empty once one commits.
    private(set) var failure = ""
    /// The helper ended (crashed, hung, refused): nothing runs until the next load.
    private(set) var hasEnded = false
    private(set) var icons: [Icon] = []
    /// The last find's matches and the active one's ordinal from 1.
    private(set) var found = (matches: 0, active: 0)
    /// When the current document's navigation started, then first presented a frame and a contentful one, on the uptime
    /// clock; 0 until then.
    private(set) var paint = (start: UInt64(0), first: UInt64(0), contentful: UInt64(0))
    /// The certificate error the document failed on, 0 for none, and the SHA-256 of its leaf.
    private(set) var certificate = (error: Int32(0), leaf: [UInt8]())
    /// The page's tab id as its session's extensions see it, nil until it has one.
    private(set) var extensionTabId: Int32?
    /// What waits for the engine to give the page its extension tab id.
    private var extensionTabWaiters: [(Int32) -> Void] = []

    /// Runs `body` with the page's extension tab id, at once or with the update that brings it; never if the page goes first.
    func withExtensionTabId(_ body: @escaping (Int32) -> Void) {
        if let extensionTabId { body(extensionTabId) } else { extensionTabWaiters.append(body) }
    }

    /// `url` in a new helper, or the page a new-page `request` of another page opens, as the asking document's request.
    init(
        session: StitchSessionRef, url: String, opening request: StitchRequest? = nil, width: Int, height: Int, scale: CGFloat,
        visibility: UInt32 = UInt32(STITCH_VISIBILITY_VISIBLE)
    ) throws {
        self.session = session
        self.url = url
        var state = StitchViewState()
        (state.width, state.height, state.scale) = Self.size(width: width, height: height, scale: scale)
        (state.visibility, state.requests) = (visibility, UInt32(STITCH_REQUESTS_PERMISSION))
        self.state = state
        var config = unsafe StitchViewConfig()
        unsafe config.profile = session.handle
        unsafe config.state = state
        if let reply = request?.take() { unsafe config.opener = reply }
        var view = StitchView()
        let status = url.withCString { text in
            unsafe config.url = StitchText(text: text, length: url.utf8.count)
            return unsafe stitch_view_create(&config, &view)
        }
        try StitchError.check(status)
        handle = view.raw
        session.add(self)
    }

    isolated deinit {
        session.remove(self)
        let status = stitch_view_destroy(StitchView(raw: handle))
        if status != STITCH_STATUS_OK { logger.error("stitch view destroy: status \(status.rawValue)") }
    }

    private static func size(width: Int, height: Int, scale: CGFloat) -> (Float, Float, Float) {
        (Float(max(width, 1)), Float(max(height, 1)), Float(scale))
    }

    static func string(_ text: StitchText) -> String {
        guard let pointer = unsafe text.text else { return "" }
        return unsafe String(bytes: UnsafeRawBufferPointer(start: pointer, count: text.length), encoding: .utf8) ?? ""
    }

    /// Takes what the update changed, then lets the tab hear it.
    fileprivate func apply(_ update: StitchUpdate) {
        let changed = unsafe update.changed
        if changed & UInt32(STITCH_CHANGED_URL) != 0 { url = unsafe Self.string(update.url) }
        if changed & UInt32(STITCH_CHANGED_TITLE) != 0 { title = unsafe Self.string(update.title) }
        if changed & UInt32(STITCH_CHANGED_LOADING) != 0 { (isLoading, progress) = unsafe (update.loading, update.progress) }
        if changed & UInt32(STITCH_CHANGED_HISTORY) != 0 { history = unsafe (Int(update.history_index), max(update.history_count, 1)) }
        if changed & UInt32(STITCH_CHANGED_ERROR) != 0 {
            hasEnded = unsafe update.error.domain == UInt32(STITCH_ERROR_DOMAIN_PROCESS)
            failure = unsafe update.error.domain == UInt32(STITCH_ERROR_DOMAIN_NONE) ? "" : unsafe Self.string(update.error.message)
        }
        if changed & UInt32(STITCH_CHANGED_ICONS) != 0 {
            icons = unsafe UnsafeBufferPointer(start: update.icons, count: update.icon_count).compactMap { icon in
                unsafe URL(string: Self.string(icon.url)).map { unsafe Icon(url: $0, sizes: Self.string(icon.sizes), kind: icon.kind) }
            }
        }
        if changed & UInt32(STITCH_CHANGED_FIND) != 0 { found = unsafe (Int(update.find_matches), Int(update.find_active)) }
        if changed & UInt32(STITCH_CHANGED_PAINT) != 0 { paint = unsafe (update.navigation_start_ns, update.first_paint_ns, update.first_contentful_paint_ns) }
        if changed & UInt32(STITCH_CHANGED_SECURITY) != 0 {
            certificate = unsafe (update.certificate.error, withUnsafeBytes(of: update.certificate.leaf_sha256) { unsafe Array($0) })
        }
        if changed & UInt32(STITCH_CHANGED_EXTENSION_TAB) != 0 {
            extensionTabId = unsafe update.extension_tab_id < 0 ? nil : update.extension_tab_id
            if let extensionTabId, !extensionTabWaiters.isEmpty {
                let waiters = extensionTabWaiters
                extensionTabWaiters = []
                for waiter in waiters { waiter(extensionTabId) }
            }
        }
        unsafe onUpdate?(update)
    }

    /// What Lilo decides about the view, sent whole on each change: the engine applies what differs from the last.
    private var state = StitchViewState()

    private func setState(_ change: (inout StitchViewState) -> Void) throws {
        change(&state)
        try StitchError.check(unsafe stitch_view_set_state(StitchView(raw: handle), &state))
    }

    /// A STITCH_VISIBILITY_* for the page while it is attached nowhere: attached, it follows its view.
    func setVisibility(_ visibility: UInt32) throws {
        guard visibility != state.visibility else { return }
        try setState { $0.visibility = visibility }
    }

    /// Shows the page at `width` by `height` points while it is attached nowhere.
    func show(width: Int, height: Int, scale: CGFloat) throws {
        let size = Self.size(width: width, height: height, scale: scale)
        try setState {
            ($0.width, $0.height, $0.scale) = size
            $0.visibility = UInt32(STITCH_VISIBILITY_VISIBLE)
        }
    }

    /// The page's own zoom in percent, 0 to follow its site's.
    func setZoom(percent: Int) throws { try setState { $0.zoom_percent = UInt32(percent) } }

    func setExtensionTab(_ tab: StitchExtensionTab) throws { try setState { $0.tab = tab } }

    /// Loads, reloads, moves through the history or stops, as the user's own navigation: the page stays drawn until the
    /// new document answers, and a load or a move asks the page's beforeunload first.
    private func navigate(_ kind: UInt32, url: String = "", delta: Int32 = 0) -> StitchStatus {
        url.withCString { text in
            var navigate = unsafe StitchNavigate()
            unsafe navigate.kind = kind
            unsafe navigate.url = StitchText(text: text, length: url.utf8.count)
            unsafe navigate.delta = delta
            return unsafe stitch_view_navigate(StitchView(raw: handle), &navigate)
        }
    }

    func navigate(to url: String) throws { try StitchError.check(navigate(UInt32(STITCH_NAVIGATE_KIND_LOAD), url: url)) }
    func reload() throws { try StitchError.check(navigate(UInt32(STITCH_NAVIGATE_KIND_RELOAD))) }
    func stop() throws { try StitchError.check(navigate(UInt32(STITCH_NAVIGATE_KIND_STOP))) }

    /// Past either end of the history the call does nothing.
    func go(_ delta: Int32) throws {
        let status = navigate(UInt32(STITCH_NAVIGATE_KIND_GO), delta: delta)
        if status != STITCH_STATUS_GONE, status != STITCH_STATUS_INVALID { try StitchError.check(status) }
    }

    /// The page's wake as its last update left it: a frame wanted, the pointer's title.
    func wake() throws -> StitchWake {
        var wake = StitchWake()
        try StitchError.check(unsafe stitch_page_wake(handle, &wake))
        return wake
    }

    func pointerTitle() throws -> String {
        var title = unsafe StitchText()
        try StitchError.check(unsafe stitch_page_pointer_title(handle, &title))
        return unsafe Self.string(title)
    }

    func editState() throws -> StitchEditState {
        var state = StitchEditState()
        try StitchError.check(unsafe stitch_page_edit_state(handle, &state))
        return state
    }

    /// The focused text field as the helper last reported it; its `text` is borrowed until the next call on the page.
    func textInput() throws -> StitchTextInput {
        var state = unsafe StitchTextInput()
        try StitchError.check(unsafe stitch_page_text_input(handle, &state))
        return unsafe state
    }

    /// The part on its first line of the field's UTF-16 units `start` to `end`, in CSS pixels of the viewport, and
    /// where that part ends; nil without a focused field showing text.
    func textRect(start: Int, end: Int) throws -> (rect: CGRect, end: Int)? {
        var (rect, lineEnd) = (StitchRectF(), UInt32(0))
        let status = unsafe stitch_page_text_rect(handle, UInt32(clamping: start), UInt32(clamping: end), &rect, &lineEnd)
        if status == STITCH_STATUS_GONE { return nil }
        try StitchError.check(status)
        return (CGRect(x: CGFloat(rect.x), y: CGFloat(rect.y), width: CGFloat(rect.width), height: CGFloat(rect.height)), Int(lineEnd))
    }

    /// The field's UTF-16 unit nearest to a point in CSS pixels of the viewport, nil off its marked text.
    func textIndex(x: Float, y: Float) throws -> Int? {
        var index = UInt32(0)
        let status = unsafe stitch_page_text_index(handle, x, y, &index)
        if status == STITCH_STATUS_GONE { return nil }
        try StitchError.check(status)
        return Int(index)
    }

    /// Posts `input` without waiting, `key`, `code`, `commands` and `text` its texts for the call; it allocates nothing
    /// for a pointer, a wheel or a key.
    func input(_ input: StitchInput, key: String = "", code: String = "", commands: String = "", text: String = "") throws {
        let status = key.withCString { keyText in
            code.withCString { codeText in
                commands.withCString { commandsText in
                    text.withCString { textText in
                        var input = unsafe input
                        unsafe input.key = StitchText(text: keyText, length: key.utf8.count)
                        unsafe input.code = StitchText(text: codeText, length: code.utf8.count)
                        unsafe input.commands = StitchText(text: commandsText, length: commands.utf8.count)
                        unsafe input.text = StitchText(text: textText, length: text.utf8.count)
                        return unsafe stitch_view_input(StitchView(raw: handle), &input)
                    }
                }
            }
        }
        try StitchError.check(status)
    }

    /// What a context menu offers for the last secondary press: the point in the page's view, the element pressed.
    struct ContextMenu {
        let point: CGPoint
        let media: UInt32
        let isEditable: Bool
        let linkURL: URL?
        let sourceURL: URL?
        let selection: String
    }

    /// Finds `query` in the page; the same query and flags again move to the next match, an empty query ends the find.
    func find(_ query: String, flags: UInt32) throws {
        let status = query.withCString { pointer in
            unsafe stitch_view_find(StitchView(raw: handle), StitchText(text: pointer, length: query.utf8.count), flags)
        }
        try StitchError.check(status)
    }

    /// Ends the find, its active match left selected.
    func stopFind() throws { try find("", flags: UInt32(STITCH_FIND_KEEP_SELECTION)) }

    struct Icon {
        let url: URL
        let sizes: String
        let kind: UInt32
    }

    /// A dialog the page's script waits on: `kind` a STITCH_DIALOG_KIND_*.
    struct Dialog {
        let kind: UInt32
        let message: String
        let defaultText: String
    }

    /// A permission the page asks the user for: `name` is Chrome's ("geolocation", "notifications", "camera",
    /// "microphone"), `origin` the serialized origin of the asking document.
    struct PermissionRequest {
        let request: StitchRequest
        let name: String
        let origin: String
    }

    /// Closes the page as a tab closes: its beforeunload may ask a STITCH_DIALOG_KIND_LEAVE, then STITCH_EVENT_CLOSE says
    /// it may go.
    func close() throws { try StitchError.check(stitch_view_close(StitchView(raw: handle))) }

    /// A response the page does not show, for the host to save or not: `request` answered with a path saves it.
    struct Download {
        let request: StitchRequest
        let id: UInt64
        let url: String
        let name: String
        let size: Int64
        let isUser: Bool
    }

    /// Shows the page in `view`, a layer-backed NSView where Stitch draws it on a display link of its own, following the
    /// view's size and visibility; nil shows it nowhere, as its state says. Attaching elsewhere moves it.
    func attach(to view: NSView?) throws {
        var attachment = unsafe StitchAttachment(ns_view: view.map { unsafe Unmanaged.passUnretained($0).toOpaque() })
        try StitchError.check(unsafe stitch_view_attach(StitchView(raw: handle), &attachment))
        attachedView = view
    }

    /// The attached view moved to another window, was hidden or shown, or took or gave the keys: Stitch reads it again.
    func hostChanged() throws { try StitchError.check(stitch_view_host_changed(StitchView(raw: handle))) }

    /// The page's inspector session is shared by DevTools and an agent: it opens with the first and closes with the last.
    private var inspectorUsers = 0

    func openInspector() throws {
        if inspectorUsers == 0 { try StitchError.check(unsafe stitch_inspector_open(handle, nil, nil)) }
        inspectorUsers += 1
    }

    func closeInspector() {
        guard inspectorUsers > 0 else { return }
        inspectorUsers -= 1
        if inspectorUsers == 0 { _ = unsafe stitch_inspector_close(handle) }
    }

    /// Sends a client's message to the session; its replies and events come with the page's updates.
    func sendInspector(_ message: String) throws {
        var message = message
        try StitchError.check(message.withUTF8 { unsafe stitch_inspector_send(handle, $0.baseAddress, $0.count) })
    }

    /// Asks the whole viewport at `scale` pixels per point: a STITCH_EVENT_SNAPSHOT of id `tag` brings its IOSurface.
    func snapshot(scale: Float, tag: UInt64) throws { try StitchError.check(stitch_view_snapshot(StitchView(raw: handle), scale, tag)) }
}

extension Array where Element == String {
    /// The strings as StitchTexts for the length of `body`.
    fileprivate func withUTF8Texts<Result>(_ body: (UnsafeBufferPointer<StitchText>) -> Result) -> Result {
        let joined = [UInt8](self.joined().utf8)
        return unsafe joined.withUnsafeBufferPointer { bytes in
            var offset = 0
            let texts = unsafe map { text in
                defer { offset += text.utf8.count }
                let start = unsafe bytes.baseAddress.map { unsafe UnsafeRawPointer($0).advanced(by: offset).assumingMemoryBound(to: CChar.self) }
                return unsafe StitchText(text: start, length: text.utf8.count)
            }
            return unsafe texts.withUnsafeBufferPointer(body)
        }
    }
}
