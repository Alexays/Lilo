import AppKit
import IOSurface
import OSLog
import Security
import StitchC
import WebKit

private let logger = Logger(liloCategory: "stitch")

/// The network of a profile's Stitch tabs: one session per website data store, made with its first tab and destroyed
/// with its last, so a profile that never opens one pays nothing. Its pages run in sandboxed `stitch-helper` processes;
/// it runs only when its descriptor is readable or at the deadline its pump gives.
@MainActor
final class StitchSessionRef {
    let handle: StitchSession
    /// The website data store it serves.
    let identifier: String
    private var source: DispatchSourceRead?
    private var timer: DispatchSourceTimer?
    /// The views of its pages, told after each pump.
    private let tabs = NSHashTable<StitchTabView>.weakObjects()
    /// What each saved download is told when the engine reports its progress.
    private var downloads: [UInt64: (StitchDownloadProgress) -> Void] = [:]
    /// The sites whose policy Lilo set, so a site the settings no longer name gets its policy removed.
    var policySites: Set<String> = []
    /// The hash of the filter lists the session blocks with, so an unchanged set is not compiled again.
    var filtersHash = ""
    /// The extensions loaded, by Lilo's id, as last loaded; Stitch's own id for each.
    private var extensions: [String: (load: StitchExtensionLoad, stitchId: String)] = [:]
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

    /// The helper programs ship beside the app's executable.
    static var helperPath: String {
        Bundle.main.executableURL?.deletingLastPathComponent().appendingPathComponent("stitch-helper").path ?? ""
    }

    /// Whether this build can run Stitch tabs: a library with hosted pages, and the helper beside the app.
    static var isAvailable: Bool {
        StitchContextRef.isUsable && stitch_features() & UInt64(STITCH_FEATURE_HOSTED) != 0
            && FileManager.default.isExecutableFile(atPath: helperPath)
    }

    /// The session of the store `identifier`: on disk under `directory` for a persistent store, nil for a private one.
    /// The sessions that have pages now.
    static var live: [StitchSessionRef] { sessions.values.compactMap(\.session) }

    static func shared(identifier: String, directory: URL?) throws -> StitchSessionRef {
        if let session = sessions[identifier]?.session { return session }
        let session = try StitchSessionRef(identifier: identifier, directory: directory)
        sessions[identifier] = Weak(session: session)
        return session
    }

    private init(identifier: String, directory: URL?) throws {
        self.identifier = identifier
        guard Self.isAvailable else { throw StitchError(status: STITCH_ERROR_UNSUPPORTED, message: "no hosted Stitch in this build") }
        let helper = Self.helperPath, profile = directory?.path ?? ""
        let key = directory == nil ? [] : Self.cookieKey
        var handle: StitchSession = 0
        let status = helper.withCString { helperText in
            profile.withCString { profileText in
                unsafe key.withUnsafeBufferPointer { keyBytes in
                    // Lilo's content blocker gives the session its lists: no filter image of the engine's own.
                    var options = unsafe StitchSessionOptions(
                        size: UInt32(MemoryLayout<StitchSessionOptions>.stride),
                        helper: StitchText(text: helperText, length: helper.utf8.count),
                        profile: StitchText(text: profileText, length: profile.utf8.count),
                        policy: nil, policy_user: nil,
                        flags: UInt32(STITCH_SESSION_REMOTE) | UInt32(STITCH_SESSION_NO_FILTERS) | UInt32(STITCH_SESSION_ASK_CREDENTIALS)
                            | UInt32(STITCH_SESSION_EXTENSION_HOST),
                        external_schemes: StitchText(), hsts_preload: StitchText(),
                        cookie_key: keyBytes.baseAddress, cookie_key_length: keyBytes.count
                    )
                    return unsafe stitch_session_create(&options, &handle)
                }
            }
        }
        try StitchError.check(status)
        self.handle = handle
        var fd: Int32 = -1
        try StitchError.check(unsafe stitch_session_fd(handle, &fd))
        let source = DispatchSource.makeReadSource(fileDescriptor: fd, queue: .main)
        source.setEventHandler { [weak self] in MainActor.assumeIsolated { self?.pump() } }
        source.resume()
        self.source = source
    }

    isolated deinit {
        extensionObservers.forEach(NotificationCenter.default.removeObserver)
        source?.cancel()
        timer?.cancel()
        let status = stitch_session_destroy(handle)
        if status != STITCH_OK { logger.error("stitch session destroy: status \(status.rawValue)") }
    }

    func add(_ tab: StitchTabView) { tabs.add(tab) }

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
        #if DEBUG
        let start = ContinuousClock.now
        #endif
        store.getAllCookies { [weak self] cookies in
            guard let self else { return }
            var texts: [String] = []
            texts.reserveCapacity(cookies.count * 5)
            for cookie in cookies {
                let partition = cookie.properties?[HTTPCookiePropertyKey("StoragePartition")] as? String ?? ""
                texts += [cookie.name, cookie.value, cookie.domain, cookie.path,
                          partition.isEmpty || partition.contains("://") ? partition : "https://" + partition]
            }
            var imported = 0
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
                return unsafe stitch_session_import_cookies(handle, list, list.count, &imported)
            }
            if status != STITCH_OK { logger.error("stitch cookie import: status \(status.rawValue)") }
            #if DEBUG
            logger.debug("stitch cookie import: \(imported) of \(cookies.count) in \(ContinuousClock.now - start)")
            #endif
            let waiters = cookieWaiters ?? []
            cookieWaiters = nil
            waiters.forEach { $0() }
        }
    }

    /// Loads the extensions of `wanted` the session lacks or has another version of, and removes the others: pages
    /// loaded from now on run them.
    func setExtensions(_ wanted: [String: StitchExtensionLoad]) {
        for (id, loaded) in extensions {
            if let load = wanted[id], load.path == loaded.load.path, load.version == loaded.load.version, load.flags == loaded.load.flags { continue }
            let status = unsafe stitch_session_remove_extension(handle, loaded.stitchId, loaded.stitchId.utf8.count)
            if status != STITCH_OK { logger.error("stitch extension remove: status \(status.rawValue)") }
            extensions[id] = nil
            extensionMenus[id] = nil
        }
        for (id, load) in wanted {
            if extensions[id] == nil {
                var stitchId = [UInt8](repeating: 0, count: 32)
                do {
                    try StitchError.check(unsafe stitch_session_load_extension(handle, load.path, load.path.utf8.count, load.flags, &stitchId))
                } catch {
                    logger.error("stitch extension load \(id, privacy: .public): \(String(describing: error), privacy: .public)")
                    continue
                }
                // Stitch starts with user scripts off.
                extensions[id] = (StitchExtensionLoad(path: load.path, version: load.version, flags: load.flags, userScripts: false), String(bytes: stitchId, encoding: .utf8) ?? "")
            }
            guard let loaded = extensions[id], loaded.load.userScripts != load.userScripts else { continue }
            let status = unsafe stitch_session_set_extension_user_scripts(handle, loaded.stitchId, loaded.stitchId.utf8.count, load.userScripts ? 1 : 0)
            if status != STITCH_OK { logger.error("stitch extension user scripts: status \(status.rawValue)") }
            extensions[id]?.load.userScripts = load.userScripts
        }
    }

    var hasExtensions: Bool { !extensions.isEmpty }

    /// An extension call that needs Lilo's interface: `extensionId` is Lilo's id, `args` the call's arguments as the
    /// extension gave them, `tab` the calling page's tab id (-1 for a background). A notice takes no answer.
    struct ExtensionAsk {
        let token: UInt64
        let extensionId: String
        let name: String
        let args: [Any]
        let tab: Int32
        let isNotice: Bool
    }

    private func takeExtensionAsks() {
        var taken = unsafe StitchExtensionAsk()
        while unsafe stitch_session_take_extension_ask(handle, &taken) == STITCH_OK {
            let (stitchId, name, args) = unsafe (StitchHostedPage.string(taken.extension), StitchHostedPage.string(taken.name), StitchHostedPage.string(taken.args))
            let (token, tab, isNotice) = unsafe (taken.token, taken.tab, taken.notice != 0)
            guard let id = extensions.first(where: { $0.value.stitchId == stitchId })?.key, let onExtensionAsk else {
                if !isNotice { failExtensionAsk(token, "\(name) is not available") }
                continue
            }
            let values = (try? JSONSerialization.jsonObject(with: Data(args.utf8))) as? [Any] ?? []
            onExtensionAsk(self, ExtensionAsk(token: token, extensionId: id, name: name, args: values, tab: tab, isNotice: isNotice))
        }
    }

    /// Answers ask `token` with `result`, any JSON value; nil is `null`.
    func answerExtensionAsk(_ token: UInt64, _ result: Any?) {
        let data = (try? JSONSerialization.data(withJSONObject: result ?? NSNull(), options: .fragmentsAllowed)) ?? Data("null".utf8)
        let status = unsafe data.withUnsafeBytes { unsafe stitch_session_answer_extension_ask(handle, token, $0.baseAddress, $0.count, 0) }
        if status != STITCH_OK { logger.error("stitch extension answer: status \(status.rawValue)") }
    }

    /// Fails ask `token` with `message`, the call's lastError.
    func failExtensionAsk(_ token: UInt64, _ message: String) {
        let status = unsafe message.withCString { unsafe stitch_session_answer_extension_ask(handle, token, $0, message.utf8.count, 1) }
        if status != STITCH_OK { logger.error("stitch extension answer: status \(status.rawValue)") }
    }

    /// Dispatches Lilo's event `name` (as "action.onClicked") with `args` to the extension of Lilo's `id`: false when it is
    /// not loaded here or may not hear it.
    @discardableResult
    func extensionEvent(_ id: String, _ name: String, _ args: [Any]) -> Bool {
        guard let stitchId = extensions[id]?.stitchId,
              let data = try? JSONSerialization.data(withJSONObject: args) else { return false }
        let status = unsafe data.withUnsafeBytes { bytes in
            unsafe stitch_session_extension_event(handle, stitchId, stitchId.utf8.count, name, name.utf8.count, bytes.baseAddress, bytes.count)
        }
        return status == STITCH_OK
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

    /// Blocks with `lists` (Adblock Plus syntax), compiled in the call; none blocks nothing.
    func setFilters(_ lists: [String]) throws {
        let status = unsafe lists.withUTF8Texts { texts in unsafe stitch_session_set_filters(handle, texts.baseAddress, texts.count) }
        try StitchError.check(status)
    }

    /// The policy of `site` and its subdomains, the session's own for an empty site; nil removes it.
    func setSitePolicy(_ site: String, _ policy: StitchSitePolicy?) throws {
        let status = if var policy {
            unsafe stitch_session_set_site_policy(handle, site, site.utf8.count, &policy)
        } else {
            unsafe stitch_session_set_site_policy(handle, site, site.utf8.count, nil)
        }
        try StitchError.check(status)
    }

    /// The user's languages, BCP 47 tags, most preferred first.
    func setLanguages(_ languages: [String]) throws {
        let status = unsafe languages.withUTF8Texts { texts in unsafe stitch_session_set_languages(handle, texts.baseAddress, texts.count) }
        try StitchError.check(status)
    }

    func setMinimumFontSize(_ size: Int) throws {
        var fonts = unsafe StitchFonts()
        unsafe fonts.size = UInt32(MemoryLayout<StitchFonts>.stride)
        unsafe fonts.minimum_size = UInt32(min(max(size, 0), 72))
        try StitchError.check(unsafe stitch_session_set_fonts(handle, &fonts))
    }

    /// Writes download `id` to a new file at `path`; `progress` hears each change the engine reports, until it ends.
    func saveDownload(_ id: UInt64, to path: String, progress: @escaping (StitchDownloadProgress) -> Void) throws {
        try StitchError.check(unsafe stitch_session_save_download(handle, id, path, path.utf8.count))
        downloads[id] = progress
    }

    /// Stops download `id`, deleting its file unless it is done, and forgets it.
    func cancelDownload(_ id: UInt64) {
        downloads[id] = nil
        let status = stitch_session_cancel_download(handle, id)
        if status != STITCH_OK, status != STITCH_ERROR_NOT_FOUND { logger.error("stitch download cancel: status \(status.rawValue)") }
    }

    private func takeDownloadUpdates() {
        var (ids, count): (UnsafePointer<UInt64>?, Int) = (nil, 0)
        guard unsafe stitch_session_take_download_updates(handle, &ids, &count) == STITCH_OK, let ids = unsafe ids, count > 0 else { return }
        for id in unsafe Array(UnsafeBufferPointer(start: ids, count: count)) {
            var progress = StitchDownloadProgress()
            progress.size = UInt32(MemoryLayout<StitchDownloadProgress>.stride)
            guard unsafe stitch_session_download_progress(handle, id, &progress) == STITCH_OK, let report = downloads[id] else { continue }
            if progress.state == STITCH_DOWNLOAD_DONE || progress.state == STITCH_DOWNLOAD_FAILED { cancelDownload(id) }
            report(progress)
        }
    }

    /// A server's or a proxy's request for credentials, asked by the tab whose page has its origin.
    struct Challenge {
        let token: UInt64
        let url: URL
        let realm: String
        let isProxy: Bool
        /// The realm was given credentials before, which the server refused.
        let isRetry: Bool
    }

    /// Hands each challenge to the tab of its origin, else to a loading tab; one no tab takes is answered without
    /// credentials, its 401 the response.
    private func takeChallenges() {
        var taken = unsafe StitchAuthChallenge()
        while unsafe stitch_session_take_challenge(handle, &taken) == STITCH_OK {
            let (url, realm) = unsafe (
                URL(string: String(bytes: UnsafeRawBufferPointer(start: taken.url.text, count: taken.url.length), encoding: .utf8) ?? ""),
                String(bytes: UnsafeRawBufferPointer(start: taken.realm.text, count: taken.realm.length), encoding: .utf8) ?? ""
            )
            let (token, isProxy) = unsafe (taken.token, taken.proxy != 0)
            let origin = { (url: URL?) in url.map { "\($0.scheme ?? "")://\($0.host() ?? ""):\($0.port ?? 0)" } }
            let views = tabs.allObjects
            guard let url, let view = views.first(where: { origin($0.url) == origin(url) }) ?? views.first(where: \.isLoading),
                  let ask = view.onCredentials else {
                answerChallenge(token, user: nil, password: "")
                continue
            }
            let key = "\(origin(url) ?? "") \(realm)"
            let isRetry = !answeredRealms.insert(key).inserted
            ask(view, Challenge(token: token, url: url, realm: realm, isProxy: isProxy, isRetry: isRetry))
        }
    }

    /// Sends the request of challenge `token` again with the credentials, or without them for a nil `user`.
    func answerChallenge(_ token: UInt64, user: String?, password: String) {
        let name = user ?? ""
        let status = name.withCString { userText in
            password.withCString { passwordText in
                unsafe stitch_session_answer_challenge(
                    handle, token, StitchText(text: userText, length: name.utf8.count),
                    StitchText(text: passwordText, length: password.utf8.count), user == nil ? 1 : 0
                )
            }
        }
        if status != STITCH_OK { logger.error("stitch challenge answer: status \(status.rawValue)") }
    }

    /// Runs the network and the helpers' replies, then lets each page take what came; arms the deadline the pump gives.
    func pump() {
        var at: UInt64 = 0
        let status = unsafe stitch_session_pump(handle, StitchScriptPage.now, &at)
        if status != STITCH_OK { logger.error("stitch session pump: status \(status.rawValue)") }
        for tab in tabs.allObjects { tab.sessionDidPump() }
        if !downloads.isEmpty { takeDownloadUpdates() }
        takeChallenges()
        if !extensions.isEmpty { takeExtensionAsks() }
        guard at != 0 else {
            timer?.cancel()
            timer = nil
            return
        }
        if timer == nil {
            let timer = DispatchSource.makeTimerSource(queue: .main)
            timer.setEventHandler { [weak self] in MainActor.assumeIsolated { self?.pump() } }
            timer.resume()
            self.timer = timer
        }
        timer?.schedule(deadline: DispatchTime(uptimeNanoseconds: max(at, StitchScriptPage.now)), leeway: .milliseconds(2))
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

/// A web page in a helper of a session: the subset of the page calls a hosted page answers, and its navigation.
@MainActor
final class StitchHostedPage {
    let handle: StitchPage
    /// Destroying the session destroys its pages: it lives as long as they do.
    let session: StitchSessionRef
    /// The element DevTools highlights, drawn over the page's frame while its window is open.
    var highlight: CALayer?

    init(session: StitchSessionRef, url: String, width: Int, height: Int, scale: CGFloat) throws {
        self.session = session
        var viewport = Self.viewport(width: width, height: height, scale: scale)
        var handle: StitchPage = 0
        try StitchError.check(unsafe stitch_page_load_hosted(session.handle, url, url.utf8.count, &viewport, &handle))
        self.handle = handle
        self.viewport = (width, height, scale)
    }

    /// Navigation `index` of the opener's last take, opened as a new page with the asking document's request and sandbox.
    init(opening index: Int, of opener: StitchHostedPage, width: Int, height: Int, scale: CGFloat) throws {
        session = opener.session
        var viewport = Self.viewport(width: width, height: height, scale: scale)
        var handle: StitchPage = 0
        try StitchError.check(unsafe stitch_page_open_hosted(opener.handle, index, &viewport, &handle))
        self.handle = handle
        self.viewport = (width, height, scale)
    }

    isolated deinit {
        let status = stitch_page_destroy(handle)
        if status != STITCH_OK { logger.error("stitch hosted page destroy: status \(status.rawValue)") }
    }

    private static func viewport(width: Int, height: Int, scale: CGFloat) -> StitchViewport {
        StitchViewport(
            size: UInt32(MemoryLayout<StitchViewport>.stride), width: UInt32(max(width, 1)), height: UInt32(max(height, 1)),
            scale: Float(scale), inset_top: 0, inset_right: 0, inset_bottom: 0, inset_left: 0
        )
    }

    static func string(_ text: StitchText) -> String { unsafe string(text.text, text.length) }

    private static func string(_ text: UnsafePointer<CChar>?, _ length: Int) -> String {
        guard let text = unsafe text else { return "" }
        return unsafe String(bytes: UnsafeRawBufferPointer(start: text, count: length), encoding: .utf8) ?? ""
    }

    /// The page's size as last given: the same again sends nothing, as a helper remaps its surface on each resize.
    private var viewport: (width: Int, height: Int, scale: CGFloat)

    func resize(width: Int, height: Int, scale: CGFloat) throws {
        guard (width, height, scale) != self.viewport else { return }
        var viewport = Self.viewport(width: width, height: height, scale: scale)
        try StitchError.check(unsafe stitch_page_resize(handle, &viewport))
        self.viewport = (width, height, scale)
    }

    func deviceSize() throws -> (width: Int, height: Int) {
        var (width, height): (UInt32, UInt32) = (0, 0)
        try StitchError.check(unsafe stitch_page_device_size(handle, &width, &height))
        return (Int(width), Int(height))
    }

    func setLifecycle(_ state: StitchLifecycle) throws { try StitchError.check(stitch_page_set_lifecycle(handle, state, StitchScriptPage.now)) }
    func setColorScheme(dark: Bool) throws { try StitchError.check(stitch_page_set_color_scheme(handle, dark ? 1 : 0)) }
    func setReducedMotion(_ reduce: Bool) throws { try StitchError.check(stitch_page_set_reduced_motion(handle, reduce ? 1 : 0)) }
    func setContrast(more: Bool) throws { try StitchError.check(stitch_page_set_contrast(handle, more ? 1 : 0)) }
    func setLowPower(_ on: Bool) throws { try StitchError.check(stitch_page_set_low_power(handle, on ? 1 : 0)) }
    func reload() throws { try StitchError.check(stitch_page_reload(handle)) }
    func stop() throws { try StitchError.check(stitch_page_stop(handle)) }

    /// The user's own navigation: the page stays drawn until the new document answers.
    func navigate(to url: String) throws {
        var url = url
        try url.withUTF8 { try StitchError.check(unsafe stitch_page_navigate(handle, $0.baseAddress, $0.count, 0)) }
    }

    /// The page's own zoom in percent, 0 to follow its site's.
    func setZoom(percent: Int) throws { try StitchError.check(stitch_page_set_zoom(handle, UInt32(percent))) }

    /// False past either end of the history.
    func go(_ delta: Int32) throws -> Bool {
        let status = stitch_page_go(handle, delta)
        if status == STITCH_ERROR_NOT_FOUND { return false }
        try StitchError.check(status)
        return true
    }

    /// The page's tab id as its session's extensions see it, nil until it has one.
    func extensionTabId() -> Int32? {
        var id: Int32 = 0
        return unsafe stitch_page_extension_tab_id(handle, &id) == STITCH_OK ? id : nil
    }

    func setExtensionTab(_ tab: StitchExtensionTab) throws {
        var tab = tab
        try StitchError.check(unsafe stitch_page_set_extension_tab(handle, &tab))
    }

    func wake() throws -> StitchWake {
        var wake = StitchWake()
        wake.size = UInt32(MemoryLayout<StitchWake>.stride)
        try StitchError.check(unsafe stitch_page_wake(handle, &wake))
        return wake
    }

    /// When the current document first presented a frame and a contentful one, on the uptime clock; 0 until then.
    func paintTiming() throws -> StitchPaintTiming {
        var timing = StitchPaintTiming()
        timing.size = UInt32(MemoryLayout<StitchPaintTiming>.stride)
        try StitchError.check(unsafe stitch_page_paint_timing(handle, &timing))
        return timing
    }

    /// A STITCH_HOSTED_* state.
    func state() throws -> UInt32 {
        var state: UInt32 = 0
        try StitchError.check(unsafe stitch_page_state(handle, &state))
        return state
    }

    func url() throws -> String {
        var (text, length): (UnsafePointer<CChar>?, Int) = (nil, 0)
        try StitchError.check(unsafe stitch_page_url(handle, &text, &length))
        return unsafe Self.string(text, length)
    }

    func title() throws -> String {
        var (text, length): (UnsafePointer<CChar>?, Int) = (nil, 0)
        try StitchError.check(unsafe stitch_page_title(handle, &text, &length))
        return unsafe Self.string(text, length)
    }

    /// Why the helper stopped, or why the last navigation failed; empty once one commits.
    func failure() throws -> String {
        var (text, length): (UnsafePointer<CChar>?, Int) = (nil, 0)
        try StitchError.check(unsafe stitch_page_failure(handle, &text, &length))
        return unsafe Self.string(text, length)
    }

    /// The current entry, the number of entries, and whether a navigation is in flight.
    func history() throws -> (index: Int, count: Int, navigating: Bool) {
        var (index, count, navigating): (Int, Int, Int32) = (0, 0, 0)
        try StitchError.check(unsafe stitch_page_history(handle, &index, &count, &navigating))
        return (index, count, navigating != 0)
    }

    func pointerTitle() throws -> String {
        var title = unsafe StitchText()
        try StitchError.check(unsafe stitch_page_pointer_title(handle, &title))
        return unsafe Self.string(title.text, title.length)
    }

    func editState() throws -> StitchEditState {
        var state = StitchEditState()
        state.size = UInt32(MemoryLayout<StitchEditState>.stride)
        try StitchError.check(unsafe stitch_page_edit_state(handle, &state))
        return state
    }

    func input(_ input: StitchScriptPage.Input, swipingIn view: AnyObject? = nil) throws {
        try StitchScriptPage.input(input, to: handle, swipingIn: view)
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

    /// The context menu the last secondary press asks for, nil when none waits.
    func takeContextMenu() throws -> ContextMenu? {
        var menu = unsafe StitchContextMenu()
        unsafe menu.size = UInt32(MemoryLayout<StitchContextMenu>.stride)
        let status = unsafe stitch_page_take_context_menu(handle, &menu)
        if status == STITCH_ERROR_NOT_FOUND { return nil }
        try StitchError.check(status)
        let link = unsafe Self.string(menu.link_url.text, menu.link_url.length), source = unsafe Self.string(menu.src_url.text, menu.src_url.length)
        return unsafe ContextMenu(
            point: CGPoint(x: CGFloat(menu.x), y: CGFloat(menu.y)), media: menu.media, isEditable: menu.editable != 0,
            linkURL: link.isEmpty ? nil : URL(string: link), sourceURL: source.isEmpty ? nil : URL(string: source),
            selection: Self.string(menu.selection_text.text, menu.selection_text.length)
        )
    }

    /// Finds `query` in the page; the same query and flags again move to the next match.
    func find(_ query: String, flags: UInt32) throws {
        let status = query.withCString { pointer in
            unsafe stitch_page_find(handle, StitchText(text: pointer, length: query.utf8.count), flags, StitchScriptPage.now)
        }
        try StitchError.check(status)
    }

    /// The last find's matches and the active one's ordinal from 1.
    func findResult() throws -> (matches: Int, active: Int) {
        var result = StitchFindResult()
        result.size = UInt32(MemoryLayout<StitchFindResult>.stride)
        try StitchError.check(unsafe stitch_page_find_result(handle, &result))
        return (Int(result.matches), Int(result.active))
    }

    /// Ends the find, its active match left selected.
    func stopFind() throws { try StitchError.check(stitch_page_stop_find(handle, 1, StitchScriptPage.now)) }

    /// A dialog the page's script waits on: `kind` 0 alert, 1 confirm, 2 prompt, 3 leave the page.
    struct Icon {
        let url: URL
        let sizes: String
        let kind: UInt32
    }

    /// The icons the document declares, then its /favicon.ico when it declares none.
    func icons() throws -> [Icon] {
        var icons: [Icon] = []
        for index in 0... {
            var icon = unsafe StitchIcon()
            unsafe icon.size = UInt32(MemoryLayout<StitchIcon>.stride)
            let status = unsafe stitch_page_icon(handle, index, &icon)
            if status == STITCH_ERROR_NOT_FOUND { return icons }
            try StitchError.check(status)
            if let url = unsafe URL(string: Self.string(icon.url.text, icon.url.length)) {
                icons.append(unsafe Icon(url: url, sizes: Self.string(icon.sizes.text, icon.sizes.length), kind: icon.kind))
            }
        }
        return icons
    }

    struct Dialog {
        let kind: UInt32
        let message: String
        let defaultText: String
    }

    /// The dialog the page waits on, nil when none.
    func dialog() throws -> Dialog? {
        var dialog = unsafe StitchDialog()
        unsafe dialog.size = UInt32(MemoryLayout<StitchDialog>.stride)
        let status = unsafe stitch_page_dialog(handle, &dialog)
        if status == STITCH_ERROR_NOT_FOUND { return nil }
        try StitchError.check(status)
        return unsafe Dialog(
            kind: dialog.kind, message: Self.string(dialog.message.text, dialog.message.length),
            defaultText: Self.string(dialog.default_text.text, dialog.default_text.length)
        )
    }

    /// Ends the dialog's wait: `text` is a prompt's answer.
    func answerDialog(accepted: Bool, text: String?) throws {
        let answer = text ?? ""
        let status = answer.withCString { pointer in
            unsafe stitch_page_answer_dialog(handle, accepted ? 1 : 0, StitchText(text: pointer, length: answer.utf8.count))
        }
        if status == STITCH_ERROR_NOT_FOUND { return }
        try StitchError.check(status)
    }

    /// A permission the page asks the user for: `name` is Chrome's ("geolocation", "notifications", "camera",
    /// "microphone"), `origin` the serialized origin of the asking document.
    struct PermissionRequest {
        let id: UInt32
        let name: String
        let origin: String
    }

    func setAsks(_ asks: UInt32) throws { try StitchError.check(stitch_page_set_asks(handle, asks)) }

    /// The next request not taken yet, nil when none waits.
    func takePermissionRequest() throws -> PermissionRequest? {
        var request = unsafe StitchPermissionRequest()
        unsafe request.size = UInt32(MemoryLayout<StitchPermissionRequest>.stride)
        let status = unsafe stitch_page_take_permission_request(handle, &request)
        if status == STITCH_ERROR_NOT_FOUND { return nil }
        try StitchError.check(status)
        return unsafe PermissionRequest(
            id: request.id, name: Self.string(request.name.text, request.name.length), origin: Self.string(request.origin.text, request.origin.length)
        )
    }

    /// Answers request `id`; one of a document the page left is gone.
    func answerPermissionRequest(_ id: UInt32, _ answer: StitchPermissionAnswer) throws {
        let status = stitch_page_answer_permission_request(handle, id, answer, StitchScriptPage.now)
        if status == STITCH_ERROR_NOT_FOUND { return }
        try StitchError.check(status)
    }

    /// Runs the page's beforeunload handlers ahead of a close; the answer comes with STITCH_CHANGED_BEFORE_UNLOAD.
    func beforeUnload() throws { try StitchError.check(stitch_page_before_unload(handle, StitchScriptPage.now)) }

    /// Whether the page may be left, read once; nil while no answer waits.
    func beforeUnloadResult() throws -> Bool? {
        var leave: UInt32 = 0
        let status = unsafe stitch_page_before_unload_result(handle, &leave)
        if status == STITCH_ERROR_NOT_FOUND { return nil }
        try StitchError.check(status)
        return leave != 0
    }

    /// A response the page does not show, for the host to save or not.
    struct Download {
        let id: UInt64
        let url: String
        let name: String
        let size: Int64
        let isUser: Bool
    }

    func takeDownloads() throws -> [Download] {
        var (downloads, count): (UnsafePointer<StitchDownload>?, Int) = (nil, 0)
        try StitchError.check(unsafe stitch_page_take_downloads(handle, &downloads, &count))
        guard let downloads = unsafe downloads, count > 0 else { return [] }
        return unsafe UnsafeBufferPointer(start: downloads, count: count).map { download in
            unsafe Download(
                id: download.id, url: Self.string(download.url.text, download.url.length),
                name: Self.string(download.name.text, download.name.length), size: download.size, isUser: download.user != 0
            )
        }
    }

    /// The certificate error of the page's last connection, 0 for none, and the SHA-256 of its leaf.
    func certificate() throws -> (error: Int32, leaf: [UInt8]) {
        var certificate = unsafe StitchCertificate()
        unsafe certificate.size = UInt32(MemoryLayout<StitchCertificate>.stride)
        try StitchError.check(unsafe stitch_page_certificate(handle, &certificate))
        return unsafe (certificate.error, withUnsafeBytes(of: certificate.leaf_sha256) { unsafe Array($0) })
    }

    func takeNavigations() throws -> [StitchScriptPage.Navigation] {
        var (navigations, count): (UnsafePointer<StitchNavigation>?, Int) = (nil, 0)
        try StitchError.check(unsafe stitch_page_take_navigations(handle, &navigations, &count))
        guard let navigations = unsafe navigations, count > 0 else { return [] }
        return unsafe UnsafeBufferPointer(start: navigations, count: count).map { navigation in
            unsafe StitchScriptPage.Navigation(
                url: Self.string(navigation.url.text, navigation.url.length), kind: navigation.kind, isUser: navigation.user != 0,
                target: Self.string(navigation.target.text, navigation.target.length)
            )
        }
    }

    /// Draws the frame shown at `time` into the page's own surfaces, which the interface embedding the page shows
    /// (`surface`, `frames`): whether it drew.
    func drawOwn(time: UInt64) throws -> Bool {
        try StitchError.check(unsafe stitch_page_draw_deferred(handle, time, nil))
        var count = 0
        try StitchError.check(unsafe stitch_page_finish_draw(handle, nil, 0, &count))
        return count > 0
    }

    /// The surface of the page's last frame, nil before its first or once the system took its memory.
    var surface: IOSurface? {
        unsafe stitch_page_surface(handle).map { unsafe Unmanaged<IOSurface>.fromOpaque($0).takeUnretainedValue() }
    }

    /// The frames of other sites the page shows, to stack over its surface, as many as fit.
    func frames(into frames: inout [StitchFrame]) throws -> Int {
        var count = 0
        try frames.withUnsafeMutableBufferPointer { try StitchError.check(unsafe stitch_page_frames(handle, $0.baseAddress, $0.count, &count)) }
        return count
    }

    /// Draws the frame shown at `time` into the top left of `surface`, drawn `age` presenting draws ago (0: unknown); nil
    /// when nothing changed. The helper's frame is copied in on the engine's threads.
    func draw(into surface: IOSurface, age: UInt32, time: UInt64) throws -> StitchRect? {
        let size = try deviceSize()
        guard surface.width >= size.width, surface.height >= size.height else {
            throw StitchError(status: STITCH_ERROR_TARGET, message: "surface \(surface.width)x\(surface.height), page \(size.width)x\(size.height)")
        }
        let locked = unsafe surface.lock(options: [], seed: nil)
        guard locked == kIOReturnSuccess else { throw StitchError(status: STITCH_ERROR_TARGET, message: "IOSurfaceLock \(locked)") }
        defer { unsafe surface.unlock(options: [], seed: nil) }
        var target = unsafe StitchTarget(
            size: UInt32(MemoryLayout<StitchTarget>.stride), width: UInt32(size.width), height: UInt32(size.height),
            format: STITCH_FORMAT_BGRA8, pixels: surface.baseAddress.assumingMemoryBound(to: UInt8.self), stride: surface.bytesPerRow, age: age
        )
        try StitchError.check(unsafe stitch_page_draw_deferred(handle, time, &target))
        var (damage, count) = (StitchRect(), 0)
        try StitchError.check(unsafe stitch_page_finish_draw(handle, &damage, 1, &count))
        guard count > 0 else { return nil }
        return count == 1 ? damage : StitchRect(x: 0, y: 0, width: UInt32(size.width), height: UInt32(size.height))
    }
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
