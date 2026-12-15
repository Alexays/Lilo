import AppKit
import LiloCore
import OSLog
import Security
import Stitch
import WebKit

private let logger = Logger(liloCategory: "stitch")

/// A profile's network and storage for its Stitch tabs: one per website data store, made with its first tab, so a profile
/// that never opens one pays nothing. A profile's lives until quit or the profile's deletion, as its session does; a private
/// store's ends with its last tab. Its pages run in sandboxed "Lilo Web Content" processes on
/// the engine's thread, which pushes what changed to the main queue: nothing runs here between two of its updates.
@MainActor
@safe final class StitchSessionRef: StitchProfileRef {
    /// The website data store it serves.
    let identifier: String
    /// The pages of the profile, which its credential challenges go to.
    private var pages: [UInt64: WeakPage] = [:]
    /// What each saved download is told when the engine reports its progress.
    private var downloads: [UInt64: (StitchEvent) -> Void] = unsafe [:]
    /// What each fetch waiting for its response is told: the response as a download and its head, nil when it failed first.
    private var fetches: [UInt64: (StitchHostedPage.Download?, String) -> Void] = [:]
    /// The engine's caller id of each origin fetches are made for ("" for Lilo's own): an extension's fetches share one budget.
    private var callers: [String: UInt64] = [:]
    /// The hash of the filter lists the session blocks with, so an unchanged set is not compiled again.
    var filtersHash = 0
    /// The filter list reads asked for, and the last one applied: a read that ends after a later one is dropped.
    var filterReads = (asked: 0, applied: 0)
    /// The extensions loaded, by Lilo's id, as last loaded; Stitch's own id for each, empty while it loads.
    private var extensions: [String: (load: StitchExtensionLoad, stitchId: String)] = [:]
    /// The extensions last asked for, applied again as each load ends.
    private var wantedExtensions: [String: StitchExtensionLoad] = [:]
    /// The loads under way, by their tag, for Lilo's id.
    private var extensionLoads: [UInt64: String] = [:]
    private var nextTag: UInt64 = 1
    /// Clears asked, by tag, waiting for their files to be on the drive.
    private var clears: [UInt64: CheckedContinuation<Void, Never>] = [:]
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
    /// The profile's WebKit cookie store: one set of cookies, mirrored both ways while the session lives.
    private let cookieStore: WKHTTPCookieStore?
    private var cookieObserver: CookieObserver?
    /// Both stores' cookies as last mirrored: a change equal to it is the mirror's own, and goes nowhere.
    private var mirroredCookies: [MirroredCookie.Key: MirroredCookie] = [:]
    /// How many cookies the mirror wrote into each store.
    private(set) var cookieWrites = (webKit: 0, stitch: 0)
    /// WebKit reads begun; one runs at a time.
    private(set) var cookieReads = 0
    private(set) var readingCookies = false
    private var cookiesChangedWhileRead = false
    /// The persistent cookies Stitch read from its disk, as told, until the first WebKit read compares them with
    /// WebKit's own store off the main thread.
    private var loadedBytes: [UInt8] = []
    private var comparedLoaded = false
    /// The cookies Stitch changed before that first read: their copy read from its disk is stale.
    private var changedBeforeRead: Set<MirroredCookie.Key> = []
    /// WebKit's cookies are read: from the end of the profile's first WebKit load, or its first Stitch page, on.
    private var mirroring = false
    /// The cookies Stitch read from its disk were told.
    private var stitchLoaded = false
    /// The mirror's writes into WebKit not done yet.
    private var pendingWebKitWrites = 0
    /// What waits for WebKit to hold the session cookies Stitch restored; nil once it does.
    private var webKitCookieWaiters: [() -> Void]?
    /// Whether the session's own settings, policies and filters are set: a session opened for its cookies alone has none.
    var isConfigured = false
    private static var sessions: [String: Weak] = [:]
    /// The profiles' sessions, kept without a tab: a session made again would lose the session cookies of the run.
    private static var profiles: [String: StitchSessionRef] = [:]

    private struct Weak { weak var session: StitchSessionRef? }
    private struct WeakPage { weak var page: StitchHostedPage? }

    /// The key sealing the profiles' Stitch cookies, made once and kept in the keychain as Chrome keeps its Safe Storage
    /// key. When the keychain cannot give or keep it, a key for this run alone: those cookies do not outlive the app.
    nonisolated static let cookieKey: [UInt8] = {
        var key = [UInt8](repeating: 0, count: 32)
        _ = unsafe SecRandomCopyBytes(kSecRandomDefault, key.count, &key)
        // Each test build is signed anew, so the keychain would ask for the login password on every run.
        if ProcessInfo.isRunningUnderXCTest { return key }
        // A throwaway data folder must not read the real profile's key: it keeps its own, so its cookies outlive a relaunch.
        if let folder = ProcessInfo.processInfo.environment["LILO_APP_SUPPORT_DIR"], !folder.isEmpty {
            let file = URL(fileURLWithPath: folder).appendingPathComponent("stitch-cookie-key")
            if let kept = try? Data(contentsOf: file), kept.count == 32 { return [UInt8](kept) }
            let created = FileManager.default.createFile(atPath: file.path, contents: Data(key), attributes: [.posixPermissions: 0o600])
            if !created { logger.error("stitch cookie key: not stored in the data folder") }
            return key
        }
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
    nonisolated private static func programPath(_ name: String) -> String {
        Bundle.main.executableURL?.deletingLastPathComponent().appendingPathComponent(name).path ?? ""
    }

    /// Whether this build can run Stitch tabs: the helper is beside the app.
    static let isAvailable = FileManager.default.isExecutableFile(atPath: programPath("Lilo Web Content"))

    /// Where the engine links its programs: Rust's temporary directory, which is TMPDIR's.
    nonisolated static let programLinks = URL(fileURLWithPath: ProcessInfo.processInfo.environment["TMPDIR"] ?? "/tmp")
        .appendingPathComponent("stitch-programs")

    /// The engine starts its programs from hard links in `root`, one directory per program file: a link is new after an
    /// install, an update or a purge of the temporary directory, and macOS scans a new one on its first run, before its
    /// main(), most of a second for the pages' helper. Each program in `directory` whose link is missing gets it here, at
    /// the engine's path, and runs from it once on arguments it refuses, so no page waits on that scan. Returns how many ran.
    nonisolated static func warmUpNewPrograms(in directory: URL, root: URL = programLinks) -> Int {
        let files = FileManager.default
        // The file's device and number, as the engine names a program's links.
        func identity(_ url: URL) -> String? {
            var info = stat()
            guard unsafe stat(url.path, &info) == 0 else { return nil }
            return String(UInt64(bitPattern: Int64(info.st_dev)), radix: 16) + "-" + String(info.st_ino, radix: 16)
        }
        let links = ["Lilo Web Content", "Lilo Media", "Lilo WebRTC", "Lilo GPU"].compactMap { name -> URL? in
            let program = directory.appendingPathComponent(name)
            guard let id = identity(program) else { return nil }
            // Then the program's path from its innermost app bundle, as the engine keeps it.
            let parts = program.pathComponents
            let link = root.appendingPathComponent(id)
                .appendingPathComponent(parts.lastIndex { $0.hasSuffix(".app") }.map { parts[$0...].joined(separator: "/") } ?? name)
            guard identity(link) != id else { return nil }
            // The engine uses the links only in a directory no other user can enter.
            try? files.createDirectory(at: root, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])
            try? files.createDirectory(at: link.deletingLastPathComponent(), withIntermediateDirectories: true)
            if (try? files.linkItem(at: program, to: link)) == nil {
                // Made by the engine meanwhile, whose page pays the scan; else a link to an earlier file.
                guard identity(link) != id else { return nil }
                try? files.removeItem(at: link)
                guard (try? files.linkItem(at: program, to: link)) != nil else { return nil }
            }
            return link
        }
        let exited = DispatchGroup()
        let processes = links.compactMap { link -> Process? in
            let process = Process()
            process.executableURL = link
            process.arguments = ["--version", "--version"]
            process.standardOutput = FileHandle.nullDevice
            process.standardError = FileHandle.nullDevice
            process.qualityOfService = .background
            exited.enter()
            process.terminationHandler = { _ in exited.leave() }
            guard (try? process.run()) != nil else {
                exited.leave()
                return nil
            }
            return process
        }
        // Until each exits, however long its scan takes on a busy Mac: one ended early leaves its link unscanned for good.
        exited.wait()
        return processes.count
    }

    /// Destroys the engine at quit, and with it every profile and page: a profile writes its HTTP cache's index only as
    /// it is destroyed, and without it the next launch scans the whole cache. The engine ends that work at the process's
    /// exit, bounded, before the exit goes on.
    static func destroyEngineAtQuit() {
        guard !live.isEmpty, let engine else { return }
        _ = stitch_engine_destroy(engine.handle)
    }

    /// The process's Stitch thread, which runs every profile and page: made with the first profile, or off the main thread
    /// by a session restore that may need it, kept until quit.
    nonisolated static let engine: StitchEngineRef? = {
        let engine: StitchEngineRef
        do {
            engine = try StitchEngineRef(
                helper: programPath("Lilo Web Content"), media: programPath("Lilo Media"), rtc: programPath("Lilo WebRTC"),
                gpu: programPath("Lilo GPU"))
        } catch {
            logger.error("stitch engine create: \(error, privacy: .public)")
            return nil
        }
        return engine
    }()

    /// The user's system settings, which only pages read: set with the first page, kept in step until quit.
    fileprivate static let environment: Void = {
        guard let engine else { return }
        let notices = [
            (NotificationCenter.default, Notification.Name.NSProcessInfoPowerStateDidChange),
            (NotificationCenter.default, .NSSystemTimeZoneDidChange),
            (NSWorkspace.shared.notificationCenter, NSWorkspace.accessibilityDisplayOptionsDidChangeNotification)
        ]
        // Kept for the app's life, as the engine is.
        for (center, name) in notices {
            _ = center.addObserver(forName: name, object: nil, queue: .main) { _ in MainActor.assumeIsolated { setEnvironment(engine) } }
        }
        appearanceObservation = NSApp?.observe(\.effectiveAppearance) { _, _ in MainActor.assumeIsolated { setEnvironment(engine) } }
        setEnvironment(engine)
    }()

    private static var appearanceObservation: NSKeyValueObservation?

    /// The user's system settings, the same for every page: the engine applies what differs from the last.
    private static func setEnvironment(_ engine: StitchEngineRef) {
        NSTimeZone.resetSystemTimeZone()
        let workspace = NSWorkspace.shared
        do {
            try engine.setEnvironment(
                dark: NSApp?.effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua,
                reducedMotion: workspace.accessibilityDisplayShouldReduceMotion,
                increasedContrast: workspace.accessibilityDisplayShouldIncreaseContrast,
                lowPower: ProcessInfo.processInfo.isLowPowerModeEnabled, timeZone: TimeZone.current.identifier)
        } catch {
            logger.error("stitch environment: \(error, privacy: .public)")
        }
    }

    /// The sessions that have pages now.
    static var live: [StitchSessionRef] { sessions.values.compactMap(\.session) }

    /// The session of the store `identifier`: on disk under `directory` for a persistent store, nil for a private one. One
    /// made now keeps the session cookies of the last when `restoreSessionCookies`, as Chrome's "Continue where you left off",
    /// and shares one set of cookies with the WebKit store `cookies` while it lives.
    static func shared(
        identifier: String, directory: URL?, restoreSessionCookies: Bool = false, cookies: WKHTTPCookieStore? = nil
    ) throws -> StitchSessionRef {
        let session = try sessions[identifier]?.session ?? StitchSessionRef(
            identifier: identifier, directory: directory, restoreSessionCookies: restoreSessionCookies, cookies: cookies)
        sessions[identifier] = Weak(session: session)
        // Each ask keeps a profile's session: one a clear dropped comes back with the next tab.
        if directory != nil { profiles[identifier] = session }
        return session
    }

    /// The profile of `identifier` is gone: its session ends with its last page.
    static func end(_ identifier: String) { profiles[identifier] = nil }

    private init(identifier: String, directory: URL?, restoreSessionCookies: Bool, cookies: WKHTTPCookieStore?) throws {
        self.identifier = identifier
        cookieStore = cookies
        guard Self.isAvailable, let engine = Self.engine else {
            throw StitchError(status: .unsupported, message: "no Stitch engine in this build")
        }
        var options: Options = [.remote, .askCredentials, .extensionHost]
        if restoreSessionCookies { options.insert(.restoreSessionCookies) }
        if cookies != nil { options.insert(.cookieChanges) }
        // A private space's profile is Chrome's incognito one: extensions see it only with the user's incognito access.
        if directory == nil { options.insert(.incognito) }
        // A profile in memory reads no file, so no cookies loaded are told.
        stitchLoaded = directory == nil
        // A mirroring profile's own updates come on its queue, which copies the cookies told and takes only them to main.
        let link = SessionLink()
        let updates = unsafe cookies.map { _ in
            (DispatchQueue(label: "stitch-profile-updates", qos: .utility), { @Sendable update in unsafe Self.profileUpdate(update, link) })
        }
        try unsafe super.init(
            engine: engine, directory: directory?.path ?? "", options: options, cookieKey: directory == nil ? [] : Self.cookieKey,
            updates: updates)
        link.session = self
        if let directory {
            // The website cookies a copy of the installed Lilo left for this profile, once.
            var folder = directory.deletingLastPathComponent().path(percentEncoded: false)
            if unsafe folder.withUTF8({ unsafe lilo_session_import_cookies(handle.raw, $0.baseAddress, $0.count) }) < 0 {
                logger.error("cookie import from Lilo failed")
            }
        }
        guard let cookies else { return }
        // Stitch's own cookies come as one loaded event, read from its disk before any change; WebKit's are copied in
        // once read, before the first page.
        webKitCookieWaiters = []
        hold()
        let observer = CookieObserver { [weak self] in self?.readWebKitCookies() }
        cookies.add(observer)
        cookieObserver = observer
    }

    isolated deinit {
        // A fetch outliving its session hears no response: its waiter ends now.
        for response in fetches.values { response(nil, "") }
        lilo_session_end(handle.raw)
        extensionObservers.forEach(NotificationCenter.default.removeObserver)
        if let cookieObserver { cookieStore?.remove(cookieObserver) }
    }

    func add(_ page: StitchHostedPage) { pages[page.handle.raw] = WeakPage(page: page) }
    func remove(_ page: StitchHostedPage) { pages[page.handle.raw] = nil }

    /// The profile's own update carries its requests; each page hears its own.
    override func didUpdate(_ update: UnsafePointer<StitchUpdate>) {
        for unsafe event in unsafe UnsafeBufferPointer(start: update.pointee.events, count: update.pointee.event_count) {
            switch unsafe event.kind {
            case UInt32(STITCH_EVENT_DOWNLOAD):
                guard let response = unsafe fetches.removeValue(forKey: event.id) else { continue }
                unsafe response(
                    .init(request: StitchReplyRef(event.reply), id: event.id, url: String(event.url), name: String(event.name), size: event.total, isUser: false),
                    String(event.data)
                )
            case UInt32(STITCH_EVENT_DOWNLOAD_PROGRESS):
                // The engine forgets one done or failed as it tells it.
                if unsafe event.download_state == UInt32(STITCH_DOWNLOAD_FAILED), let response = unsafe fetches.removeValue(forKey: event.id) {
                    response(nil, "")
                    continue
                }
                guard let report = unsafe downloads[event.id] else { continue }
                if unsafe event.download_state == UInt32(STITCH_DOWNLOAD_DONE) || event.download_state == UInt32(STITCH_DOWNLOAD_FAILED) {
                    unsafe downloads[event.id] = nil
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

    static let allData = UInt32(STITCH_CLEAR_COOKIES | STITCH_CLEAR_STORAGE | STITCH_CLEAR_CACHE)

    /// Forgets the `kinds` (STITCH_CLEAR_* bits) of the profile's data stored since `since`, of `site` and its subdomains
    /// or of every site when empty, returning once its files are on the drive.
    func clear(_ kinds: UInt32, site: String = "", since: Date = .distantPast) async {
        let tag = nextTag
        nextTag += 1
        // An extension's `since` may be any double, NaN or past Int64 included, which would trap.
        let ms = since.timeIntervalSince1970 * 1000
        let sinceMs = ms > 0 ? min(ms, 1e15) : 0
        await withCheckedContinuation { continuation in
            // Stitch takes a host as a URL writes it: an IPv6 address in brackets.
            let status = unsafe [site.contains(":") ? "[\(site)]" : site].withStitchTexts { text in
                var clear = unsafe StitchClearData(kinds: kinds, site: text[0], since_ms: Int64(sinceMs))
                return unsafe stitch_profile_clear_data(handle, &clear, tag)
            }
            guard status == .ok else {
                logger.error("stitch clear: status \(status.rawValue)")
                return continuation.resume()
            }
            clears[tag] = continuation
        }
    }

    /// A tagged call ended: a clear, an extension's load, or the profile's build (tag 0).
    private func done(_ event: StitchEvent) {
        let failed = unsafe event.error.domain != UInt32(STITCH_ERROR_DOMAIN_NONE)
        if let clear = unsafe clears.removeValue(forKey: event.id) {
            if failed { logger.error("stitch clear: \(unsafe String(event.error.message), privacy: .public)") }
            return clear.resume()
        }
        guard let id = unsafe extensionLoads.removeValue(forKey: event.id) else {
            if unsafe event.id == 0, failed { logger.error("stitch profile could not be built: \(unsafe String(event.error.message), privacy: .public)") }
            return
        }
        guard !failed else {
            logger.error("stitch extension load \(id, privacy: .public): \(unsafe String(event.error.message), privacy: .public)")
            extensions[id] = nil
            return
        }
        let stitchId = unsafe String(event.name)
        guard extensions[id] != nil else {
            // Unloaded while it loaded.
            let status = unsafe stitch_profile_remove_extension(handle, stitchId, stitchId.utf8.count)
            if status != StitchStatus.ok { logger.error("stitch extension remove: status \(status.rawValue)") }
            return
        }
        extensions[id]?.stitchId = stitchId
        setExtensions(wantedExtensions)
    }

    /// What a new session's first page needs and does not have yet (`hold`): its filter lists, WebKit's cookies. The
    /// work waiting for them runs once all are in, so that page's first request already has them.
    private var holds = 0
    private var holdWaiters: [() -> Void] = []

    /// Runs `body` once what the session waits for is in, at once when it waits for nothing.
    func whenReady(_ body: @escaping () -> Void) {
        startMirroring()
        if holds == 0 { body() } else { holdWaiters.append(body) }
    }

    /// The session's pages wait for something until the matching `release`.
    func hold() { holds += 1 }

    func release() {
        holds -= 1
        guard holds == 0 else { return }
        let waiters = holdWaiters
        holdWaiters = []
        waiters.forEach { $0() }
    }

    /// Runs `body` once WebKit holds the session cookies Stitch restored, which WebKit's own store lacks at launch: at
    /// once for a session that mirrors none.
    func whenWebKitHasCookies(_ body: @escaping () -> Void) {
        if webKitCookieWaiters != nil { webKitCookieWaiters?.append(body) } else { body() }
    }

    private func webKitCookiesMaybeIn() {
        guard stitchLoaded, pendingWebKitWrites == 0, let waiters = webKitCookieWaiters else { return }
        webKitCookieWaiters = nil
        StartupMetrics.markOnce("webKitHasStitchCookies")
        waiters.forEach { $0() }
    }

    /// Starts reading WebKit's cookies into Stitch: a Stitch page asks for it once loading, a WebKit one once its load ended,
    /// so a launch's first WebKit load never shares the main thread or WebKit's cookie store with the first read.
    func startMirroring() {
        guard cookieStore != nil, !mirroring else { return }
        mirroring = true
        readWebKitCookies()
    }

    /// Reads WebKit's cookies, one read at a time: a change during a read marks the session for one more read after it.
    /// The read is compared with the mirror off the main thread; the first, with the cookies Stitch read from its disk.
    private func readWebKitCookies() {
        guard let cookieStore, mirroring, stitchLoaded else { return }
        guard !readingCookies else { return cookiesChangedWhileRead = true }
        readingCookies = true
        cookieReads += 1
        let writes = cookieWrites.webKit
        cookieStore.getAllCookies { [weak self] all in
            guard let self else { return }
            let (mirrored, loaded, changed) = (self.mirroredCookies, self.comparedLoaded ? nil : self.loadedBytes, self.changedBeforeRead)
            Task { [weak self] in
                let read = await Task.detached(priority: .utility) {
                    MirroredCookie.read(all, against: mirrored, loaded: loaded.map(MirroredCookie.decode) ?? [], changed: changed)
                }.value
                self?.applyWebKitRead(read, writes: writes, first: loaded != nil)
            }
        }
    }

    /// Takes a WebKit read into Stitch: what differs from the mirror is imported, a cookie gone imported expired, which
    /// deletes it. The first read lets the session's pages go.
    private func applyWebKitRead(_ read: MirroredCookie.Read, writes: Int, first: Bool) {
        readingCookies = false
        // WebKit takes its calls in order: a read begun before one of the mirror's writes may miss it, which the mirror
        // already holds. Each change of the mirror's is such a write, so an equal count also means the compare's mirror is
        // current.
        guard writes == cookieWrites.webKit else {
            cookiesChangedWhileRead = false
            return readWebKitCookies()
        }
        if first { (loadedBytes, changedBeforeRead, comparedLoaded) = ([], [], true) }
        mirroredCookies = read.current
        if !read.toWebKit.isEmpty { writeIntoWebKit(read.toWebKit) }
        if !read.changes.isEmpty { importIntoStitch(read.changes) }
        if first {
            StartupMetrics.markOnce("stitchCookiesImported")
            // The engine takes its calls in order: a page made from now on finds the cookies in.
            release()
        }
        if cookiesChangedWhileRead {
            cookiesChangedWhileRead = false
            readWebKitCookies()
        }
    }

    /// Stores `cookies` in Stitch, each replacing the one of its name, domain, path and partition whenever it was made.
    private func importIntoStitch(_ cookies: [MirroredCookie]) {
        cookieWrites.stitch += cookies.count
        var texts: [String] = []
        texts.reserveCapacity(cookies.count * 5)
        for cookie in cookies { texts += [cookie.key.name, cookie.value, cookie.key.domain, cookie.key.path, cookie.key.partition] }
        let status = unsafe texts.withStitchTexts { text in
            let list = unsafe cookies.enumerated().map { index, cookie in
                unsafe StitchCookie(
                    name: text[index * 5], value: text[index * 5 + 1], domain: text[index * 5 + 2], path: text[index * 5 + 3],
                    partition: text[index * 5 + 4], expiry: cookie.expiry, flags: cookie.flags, same_site: cookie.sameSite, created: 0
                )
            }
            return unsafe stitch_profile_import_cookies(handle, list, list.count, 0)
        }
        if status != StitchStatus.ok { logger.error("stitch cookie import: status \(status.rawValue)") }
    }

    /// The session a profile's updates go to, set once it is made; read on main only.
    @MainActor private final class SessionLink {
        weak var session: StitchSessionRef?
    }

    /// A mirroring profile's update, on its queue: the cookies told are copied there, in one pass for the ones Stitch read
    /// from its disk, and go to main as one call; any other event waits for main, which reads it while it is borrowed.
    private nonisolated static func profileUpdate(_ update: UnsafePointer<StitchUpdate>, _ link: SessionLink) {
        var changed: [(cookie: MirroredCookie, set: Bool)] = []
        var loaded: (session: [MirroredCookie.Key: MirroredCookie], http: [HTTPCookie], persistent: [UInt8])?
        var others = false
        for unsafe event in unsafe UnsafeBufferPointer(start: update.pointee.events, count: update.pointee.event_count) {
            switch unsafe event.kind {
            case UInt32(STITCH_EVENT_COOKIES_LOADED):
                var cookies: (session: [MirroredCookie.Key: MirroredCookie], http: [HTTPCookie], persistent: [UInt8]) = ([:], [], [])
                for unsafe cookie in unsafe UnsafeBufferPointer(start: event.cookies, count: event.cookie_count) {
                    // WebKit's own store keeps the persistent cookies: kept as told, for the first read to compare.
                    guard unsafe cookie.expiry == 0 else {
                        unsafe MirroredCookie.append(cookie, to: &cookies.persistent)
                        continue
                    }
                    let session = unsafe MirroredCookie(cookie)
                    cookies.session[session.key] = session
                    if let http = session.httpCookie { cookies.http.append(http) }
                }
                loaded = cookies
            // The SET that follows an OVERWRITE carries the change.
            case UInt32(STITCH_EVENT_COOKIE) where unsafe event.cookie_change == UInt32(STITCH_COOKIE_CHANGE_OVERWRITE): break
            case UInt32(STITCH_EVENT_COOKIE):
                unsafe changed.append((MirroredCookie(event.cookie), event.cookie_change == UInt32(STITCH_COOKIE_CHANGE_SET)))
            default: others = true
            }
        }
        if loaded != nil || !changed.isEmpty {
            DispatchQueue.main.async { [loaded, changed] in
                MainActor.assumeIsolated {
                    guard let session = link.session else { return }
                    if let loaded { session.stitchCookiesLoaded(session: loaded.session, http: loaded.http, persistent: loaded.persistent) }
                    for (cookie, set) in changed { session.stitchCookieChanged(cookie, set: set) }
                }
            }
        }
        guard others else { return }
        let address = UInt(bitPattern: update)
        DispatchQueue.main.sync {
            MainActor.assumeIsolated {
                guard let update = unsafe UnsafePointer<StitchUpdate>(bitPattern: address) else { return }
                unsafe link.session?.didUpdate(update)
            }
        }
    }

    /// The cookies Stitch read from its disk: the session ones, made into WebKit's on the profile's queue, go into WebKit's
    /// store, which lacks them at launch.
    private func stitchCookiesLoaded(session: [MirroredCookie.Key: MirroredCookie], http: [HTTPCookie], persistent: [UInt8]) {
        loadedBytes = persistent
        // Stitch tells what it loaded before any change, and WebKit is read only after: the mirror holds nothing yet.
        mirroredCookies = session
        if !http.isEmpty { writeIntoWebKit(http) }
        StartupMetrics.markOnce("stitchCookiesLoaded")
        stitchLoaded = true
        webKitCookiesMaybeIn()
        readWebKitCookies()
    }

    /// A change of Stitch's cookies reaches WebKit's store, unless the mirror holds it already.
    private func stitchCookieChanged(_ cookie: MirroredCookie, set: Bool) {
        guard let cookieStore else { return }
        if !comparedLoaded { changedBeforeRead.insert(cookie.key) }
        if set {
            guard mirroredCookies[cookie.key] != cookie else { return }
            mirroredCookies[cookie.key] = cookie
            if let http = cookie.httpCookie { writeIntoWebKit([http]) }
        } else {
            // Before the first read the mirror lacks the cookies Stitch read from its disk: the one removed is told.
            guard let gone = (mirroredCookies[cookie.key] ?? (comparedLoaded ? nil : cookie))?.httpCookie else { return }
            mirroredCookies[cookie.key] = nil
            cookieWrites.webKit += 1
            pendingWebKitWrites += 1
            cookieStore.delete(gone) { [weak self] in self?.webKitWriteDone() }
        }
    }

    /// One call and one answer for the whole set, however many cookies it holds.
    private func writeIntoWebKit(_ cookies: [HTTPCookie]) {
        guard let cookieStore else { return }
        cookieWrites.webKit += 1
        pendingWebKitWrites += 1
        cookieStore.setCookies(cookies) { [weak self] in self?.webKitWriteDone() }
    }

    private func webKitWriteDone() {
        pendingWebKitWrites -= 1
        webKitCookiesMaybeIn()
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
                if status != StitchStatus.ok { logger.error("stitch extension remove: status \(status.rawValue)") }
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
                guard status == StitchStatus.ok else {
                    logger.error("stitch extension load \(id, privacy: .public): status \(status.rawValue)")
                    continue
                }
                extensionLoads[tag] = id
                extensions[id] = (load, "")
            }
            guard let loaded = extensions[id], !loaded.stitchId.isEmpty, loaded.load.userScripts != load.userScripts else { continue }
            let flags = load.flags | (load.userScripts ? UInt32(STITCH_EXTENSION_USER_SCRIPTS) : 0)
            let status = unsafe stitch_profile_set_extension_flags(handle, loaded.stitchId, loaded.stitchId.utf8.count, flags)
            if status != StitchStatus.ok { logger.error("stitch extension flags: status \(status.rawValue)") }
            extensions[id]?.load.userScripts = load.userScripts
        }
    }

    var hasExtensions: Bool { !extensions.isEmpty }

    /// An extension call that needs Lilo's interface: `extensionId` is Lilo's id, `args` the call's arguments as the
    /// extension gave them, `tab` the calling page's tab id (-1 for a background). A notice takes no answer.
    struct ExtensionAsk {
        let request: StitchReplyRef
        let extensionId: String
        let name: String
        let args: [Any]
        let tab: Int32
        let isNotice: Bool
    }

    private func extensionAsk(_ event: StitchEvent) {
        let (stitchId, name, args) = unsafe (String(event.name), String(event.method), String(event.text))
        let request = unsafe StitchReplyRef(event.reply)
        let isNotice = unsafe event.kind == UInt32(STITCH_EVENT_EXTENSION_NOTICE)
        guard let id = extensions.first(where: { $0.value.stitchId == stitchId })?.key, let onExtensionAsk else {
            if !isNotice { failExtensionAsk(request, "\(name) is not available") }
            return
        }
        let values = (try? JSONSerialization.jsonObject(with: Data(args.utf8))) as? [Any] ?? []
        unsafe onExtensionAsk(self, ExtensionAsk(request: request, extensionId: id, name: name, args: values, tab: event.tab, isNotice: isNotice))
    }

    /// Answers `request` with `result`, any JSON value; nil is `null`.
    func answerExtensionAsk(_ request: StitchReplyRef, _ result: Any?) {
        let json = (try? JSONSerialization.data(withJSONObject: result ?? NSNull(), options: .fragmentsAllowed)).flatMap { String(bytes: $0, encoding: .utf8) }
        request.answer(.allow, text: json ?? "null")
    }

    /// Fails `request` with `message`, the call's lastError.
    func failExtensionAsk(_ request: StitchReplyRef, _ message: String) {
        request.answer(.deny, text: message)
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
        return status == StitchStatus.ok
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

    /// Writes `download` to a new file at `path`, or gives it to its fetch's sink when `path` is empty; `progress` hears each
    /// change the engine reports, until it ends.
    func saveDownload(_ download: StitchHostedPage.Download, to path: String, progress: @escaping (StitchEvent) -> Void) {
        download.request.answer(.allow, text: path)
        unsafe downloads[download.id] = unsafe progress
    }

    /// Sends `request` as the profile's own request for the document of `origin` (the URL's when empty) under `topOrigin`
    /// (`origin` when empty), once the session is ready (WebKit's cookies in): its cookies, proxy and rules, redirects as
    /// `redirect` (a STITCH_FETCH_REDIRECT_* mode) says, Set-Cookie stored. With `hosts` (match patterns, one per line) it
    /// is CORS-checked as an extension's request with those host permissions, else unchecked as a download. `response`
    /// hears the response, to answer as a download, and its head ("200\r\nName: value\r\n"), or nil when the engine
    /// refuses the request or the fetch failed before its response. A download saved to an empty path gives its body to
    /// `sink`. Returns what cancels it, after which `response` hears nothing.
    @discardableResult
    func fetch(
        _ request: URLRequest, origin: String = "", topOrigin: String = "", redirect: UInt32 = STITCH_FETCH_REDIRECT_FOLLOW,
        hosts: String? = nil, sink: StitchFetchSink? = nil, response: @escaping (StitchHostedPage.Download?, String) -> Void
    ) -> () -> Void {
        var id: UInt64 = 0
        var cancelled = false
        whenReady { [self] in
            guard !cancelled else { return }
            guard let url = request.url?.absoluteString else { return response(nil, "") }
            let headers = (request.allHTTPHeaderFields ?? [:]).map { "\($0.key): \($0.value)\r\n" }.joined()
            let caller = callers[origin] ?? UInt64(callers.count + 1)
            callers[origin] = caller
            // The engine holds the sink from here to its last call, nil bytes.
            let box = unsafe sink.map { unsafe Unmanaged.passRetained($0) }
            let status = unsafe (request.httpBody ?? Data()).withUnsafeBytes { body in
                unsafe [url, request.httpMethod ?? "", headers, origin, topOrigin, hosts ?? ""].withStitchTexts { text in
                    var fetch = unsafe StitchFetch(
                        url: text[0], method: text[1], headers: text[2],
                        body: StitchText(text: body.baseAddress?.assumingMemoryBound(to: CChar.self), length: body.count),
                        redirect: redirect, mode: hosts == nil ? STITCH_FETCH_MODE_NAVIGATE : STITCH_FETCH_MODE_CORS,
                        credentials: STITCH_FETCH_CREDENTIALS_INCLUDE,
                        origin: text[3], top_origin: text[4], caller: caller, hosts: text[5],
                        sink: box == nil ? nil : takeFetchBody, context: unsafe box?.toOpaque())
                    return unsafe stitch_profile_fetch(handle, &fetch, &id)
                }
            }
            if status == StitchStatus.invalid { unsafe box?.release() }
            guard status == StitchStatus.ok else { return response(nil, "") }
            fetches[id] = response
        }
        return { [weak self] in
            cancelled = true
            // One told done or failed is gone from the engine.
            guard id != 0, let self, unsafe fetches.removeValue(forKey: id) != nil || downloads[id] != nil else { return }
            cancelDownload(id)
        }
    }

    /// Stops download `id`, deleting its file unless it is done, and forgets it.
    func cancelDownload(_ id: UInt64) {
        unsafe downloads[id] = nil
        let status = stitch_profile_cancel_download(handle, id)
        if status != StitchStatus.ok { logger.error("stitch download cancel: status \(status.rawValue)") }
    }

    /// A server's or a proxy's request for credentials, asked by the tab whose page has its origin.
    struct Challenge {
        let request: StitchReplyRef
        let url: URL
        let realm: String
        let isProxy: Bool
        /// The realm was given credentials before, which the server refused.
        let isRetry: Bool
    }

    /// Hands the challenge to a page of its origin, a shown one first, else (a subresource's) to a loading page; one no page
    /// that can ask takes is refused, its 401 the response. The engine does not name the page that asked, so every page
    /// that cannot ask (a preload) remembers the challenge as its own.
    private func challenge(_ event: StitchEvent) {
        let (url, realm) = unsafe (URL(string: String(event.url)), String(event.text))
        let request = unsafe StitchReplyRef(event.reply)
        let origin = { (url: URL?) in url.map { "\($0.scheme ?? "")://\($0.host() ?? ""):\($0.port ?? 0)" } }
        let tabs = pages.values.compactMap { $0.page?.tab }.sorted { $0.isShown && !$1.isShown }
        let ofOrigin = tabs.filter { origin($0.url) == origin(url) }
        for tab in tabs where tab.onCredentials == nil { tab.missedAsk = true }
        guard let url, let tab = ofOrigin.isEmpty ? tabs.first(where: { $0.isLoading && $0.onCredentials != nil }) : ofOrigin.first(where: { $0.onCredentials != nil }),
              let ask = tab.onCredentials else { return request.answer(.deny) }
        let key = "\(origin(url) ?? "") \(realm)"
        let isRetry = !answeredRealms.insert(key).inserted
        unsafe ask(tab, Challenge(request: request, url: url, realm: realm, isProxy: event.proxy, isRetry: isRetry))
    }

    /// Sends the request of the challenge again with the credentials, or without them for a nil `user`.
    func answerChallenge(_ challenge: Challenge, user: String?, password: String) {
        guard let user else { return challenge.request.answer(.deny) }
        challenge.request.answer(.allow, text: user, secret: password)
    }
}

/// What takes a fetch's body on the profile's thread: each piece, then nil for the end, given in order on the main queue. It
/// takes nothing while 1 MiB the reader has not reported read waits, which holds the response in the network.
final class StitchFetchSink: @unchecked Sendable {
    private let take: @MainActor @Sendable (StitchFetchSink, Data?) -> Void
    private let lock = NSLock()
    private var unread = 0
    /// The fetch whose bytes the sink refused, to resume once the reader catches up.
    private var full: UInt64?

    init(take: @escaping @MainActor @Sendable (StitchFetchSink, Data?) -> Void) { self.take = take }

    /// The reader took `bytes` more of what it was given; returns the fetch to resume when that made room.
    func read(_ bytes: Int) -> UInt64? {
        lock.withLock {
            unread -= min(max(bytes, 0), unread)
            guard unread < 1 << 20 else { return nil }
            defer { full = nil }
            return full
        }
    }

    fileprivate func give(_ id: UInt64, _ bytes: UnsafePointer<UInt8>?, _ length: Int) -> Int {
        if unsafe bytes != nil {
            let room = lock.withLock {
                guard unread < 1 << 20 else {
                    full = id
                    return false
                }
                unread += length
                return true
            }
            guard room else { return 0 }
        }
        let data = unsafe bytes.map { unsafe Data(bytes: $0, count: length) }
        DispatchQueue.main.async { MainActor.assumeIsolated { self.take(self, data) } }
        return length
    }
}

/// StitchFetch's sink, on the profile's thread or (its end only) the caller's.
private func takeFetchBody(_ context: UnsafeMutableRawPointer?, _ id: UInt64, _ bytes: UnsafePointer<UInt8>?, _ length: Int) -> Int {
    guard let context = unsafe context else { return 0 }
    let box = unsafe Unmanaged<StitchFetchSink>.fromOpaque(context)
    return unsafe (bytes == nil ? box.takeRetainedValue() : box.takeUnretainedValue()).give(id, bytes, length)
}

/// Hears a WebKit store's cookie changes, which carry no detail.
@MainActor
private final class CookieObserver: NSObject, WKHTTPCookieStoreObserver {
    private let changed: @MainActor () -> Void

    init(_ changed: @escaping @MainActor () -> Void) { self.changed = changed }

    func cookiesDidChange(in cookieStore: WKHTTPCookieStore) { changed() }
}

/// A cookie in Stitch's terms, from either store, so WebKit's copy and Stitch's of one compare equal.
private struct MirroredCookie: Equatable, Sendable {
    struct Key: Hashable, Sendable {
        let name: String
        let domain: String
        let path: String
        let partition: String
    }

    let key: Key
    let value: String
    /// Whole seconds since the Unix epoch, as the stores keep other precisions; 0 for a session cookie.
    var expiry: Double
    let flags: UInt32
    let sameSite: UInt32

    init(_ cookie: HTTPCookie) {
        let partition = cookie.properties?[HTTPCookiePropertyKey("StoragePartition")] as? String ?? ""
        key = Key(name: cookie.name, domain: cookie.domain, path: cookie.path,
                  partition: partition.isEmpty || partition.contains("://") ? partition : "https://" + partition)
        value = cookie.value
        expiry = (cookie.expiresDate?.timeIntervalSince1970 ?? 0).rounded()
        flags = (cookie.isSecure ? UInt32(STITCH_COOKIE_SECURE) : 0) | (cookie.isHTTPOnly ? UInt32(STITCH_COOKIE_HTTP_ONLY) : 0)
            | (cookie.domain.hasPrefix(".") ? 0 : UInt32(STITCH_COOKIE_HOST_ONLY))
        sameSite = switch cookie.sameSitePolicy?.rawValue.lowercased() {
        // WebKit reads a cookie without SameSite as None, which Chrome refuses without Secure: Chrome's default then.
        case "none" where cookie.isSecure: UInt32(STITCH_SAME_SITE_NONE)
        case "lax": UInt32(STITCH_SAME_SITE_LAX)
        case "strict": UInt32(STITCH_SAME_SITE_STRICT)
        default: UInt32(STITCH_SAME_SITE_UNSPECIFIED)
        }
    }

    init(_ cookie: StitchCookie) {
        key = unsafe Key(name: String(cookie.name), domain: String(cookie.domain), path: String(cookie.path), partition: String(cookie.partition))
        value = unsafe String(cookie.value)
        expiry = unsafe cookie.expiry.rounded()
        flags = unsafe cookie.flags
        sameSite = unsafe cookie.same_site
    }

    private init(key: Key, value: String, expiry: Double, flags: UInt32, sameSite: UInt32) {
        (self.key, self.value, self.expiry, self.flags, self.sameSite) = (key, value, expiry.rounded(), flags, sameSite)
    }

    /// Appends `cookie` to `bytes` as `decode` reads it: each text's length and bytes, then its expiry, flags and SameSite.
    static func append(_ cookie: StitchCookie, to bytes: inout [UInt8]) {
        func add(_ text: StitchText) {
            withUnsafeBytes(of: UInt32(unsafe text.length)) { unsafe bytes.append(contentsOf: $0) }
            if unsafe text.length > 0 { unsafe bytes.append(contentsOf: UnsafeRawBufferPointer(start: text.text, count: text.length)) }
        }
        unsafe add(cookie.name); unsafe add(cookie.value); unsafe add(cookie.domain); unsafe add(cookie.path); unsafe add(cookie.partition)
        unsafe withUnsafeBytes(of: (cookie.expiry, cookie.flags, cookie.same_site)) { unsafe bytes.append(contentsOf: $0.prefix(16)) }
    }

    static func decode(_ bytes: [UInt8]) -> [Self] {
        bytes.withUnsafeBytes { raw in
            var cookies: [Self] = []
            var at = 0
            func text() -> String {
                let length = Int(unsafe raw.loadUnaligned(fromByteOffset: at, as: UInt32.self))
                defer { at += 4 + length }
                return unsafe String(bytes: raw[(at + 4)..<(at + 4 + length)], encoding: .utf8) ?? ""
            }
            while at < raw.count {
                let (name, value, domain, path, partition) = (text(), text(), text(), text(), text())
                let expiry = unsafe raw.loadUnaligned(fromByteOffset: at, as: Double.self)
                let flags = unsafe raw.loadUnaligned(fromByteOffset: at + 8, as: UInt32.self)
                let sameSite = unsafe raw.loadUnaligned(fromByteOffset: at + 12, as: UInt32.self)
                at += 16
                cookies.append(Self(key: Key(name: name, domain: domain, path: path, partition: partition), value: value,
                                    expiry: expiry, flags: flags, sameSite: sameSite))
            }
            return cookies
        }
    }

    /// A WebKit read compared with the mirror: WebKit's cookies as the mirror keeps them, what goes to Stitch (a cookie
    /// gone comes expired), and what goes to WebKit.
    struct Read: Sendable {
        let current: [Key: MirroredCookie]
        let changes: [MirroredCookie]
        let toWebKit: [HTTPCookie]
    }

    /// WebKit's cookies `all` against `mirrored`, and against `loaded`, Stitch's persistent cookies read from its disk:
    /// Stitch's copy of each, unless it `changed` since, wins.
    static func read(_ all: [HTTPCookie], against mirrored: [Key: Self], loaded: [Self] = [], changed: Set<Key> = []) -> Read {
        var current: [Key: Self] = [:]
        current.reserveCapacity(all.count)
        for cookie in all {
            let cookie = Self(cookie)
            current[cookie.key] = cookie
        }
        var known = mirrored
        var toWebKit: [HTTPCookie] = []
        for cookie in loaded where !changed.contains(cookie.key) && mirrored[cookie.key] == nil {
            known[cookie.key] = cookie
            if current[cookie.key] != cookie, let http = cookie.httpCookie { toWebKit.append(http) }
            current[cookie.key] = cookie
        }
        var changes = current.values.filter { known[$0.key] != $0 }
        for (key, var gone) in mirrored where current[key] == nil {
            gone.expiry = 1
            changes.append(gone)
        }
        return Read(current: current, changes: changes, toWebKit: toWebKit)
    }

    /// WebKit keeps no SameSite as None: the two are one value here, so neither store's copy echoes as a change.
    static func == (lhs: Self, rhs: Self) -> Bool {
        let none = UInt32(STITCH_SAME_SITE_NONE), unspecified = UInt32(STITCH_SAME_SITE_UNSPECIFIED)
        return lhs.key == rhs.key && lhs.value == rhs.value && lhs.expiry == rhs.expiry && lhs.flags == rhs.flags
            && (lhs.sameSite == none ? unspecified : lhs.sameSite) == (rhs.sameSite == none ? unspecified : rhs.sameSite)
    }

    var httpCookie: HTTPCookie? {
        var properties: [HTTPCookiePropertyKey: Any] = [.name: key.name, .value: value, .domain: key.domain, .path: key.path]
        if expiry != 0 { properties[.expires] = Date(timeIntervalSince1970: expiry) }
        if flags & UInt32(STITCH_COOKIE_SECURE) != 0 { properties[.secure] = "TRUE" }
        if flags & UInt32(STITCH_COOKIE_HTTP_ONLY) != 0 { properties[HTTPCookiePropertyKey("HttpOnly")] = "TRUE" }
        switch sameSite {
        case UInt32(STITCH_SAME_SITE_NONE): properties[.sameSitePolicy] = "none"
        case UInt32(STITCH_SAME_SITE_LAX): properties[.sameSitePolicy] = HTTPCookieStringPolicy.sameSiteLax
        case UInt32(STITCH_SAME_SITE_STRICT): properties[.sameSitePolicy] = HTTPCookieStringPolicy.sameSiteStrict
        default: break
        }
        if !key.partition.isEmpty {
            properties[HTTPCookiePropertyKey("StoragePartition")] = key.partition.hasPrefix("https://") ? String(key.partition.dropFirst(8)) : key.partition
        }
        return HTTPCookie(properties: properties)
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
@safe final class StitchHostedPage: StitchViewRef {
    /// The session of the page, which `profile` is.
    let session: StitchSessionRef
    /// The element DevTools highlights, drawn over the page's frame while its window is open.
    var highlight: CALayer?
    /// The tab showing the page, which its credentials are asked of.
    weak var tab: StitchTabView?
    /// Hears each update once the page's state took it: what changed and the page's events, borrowed for the call.
    var onUpdate: ((UnsafePointer<StitchUpdate>) -> Void)?

    /// The page's state as the engine last delivered it, the one copy: a gone page reads as a fresh one.
    private var delivered: StitchPageState { unsafe (try? pageState()) ?? StitchPageState() }
    var url: String { unsafe String(delivered.url) }
    var title: String { unsafe String(delivered.title) }
    var isLoading: Bool { unsafe delivered.loading }
    var progress: Float { unsafe delivered.progress }
    /// The current entry of the session history, the entries' count and the URLs of the entries either side of it.
    var history: (index: Int, count: Int, back: URL?, forward: URL?) {
        let state = unsafe delivered
        let entries = unsafe UnsafeBufferPointer(start: state.history, count: state.history_count)
        let index = unsafe Int(state.history_index)
        let url = { (at: Int) in entries.indices.contains(at) ? unsafe URL(string: String(entries[at].url)) : nil }
        return (index, entries.count, url(index - 1), url(index + 1))
    }
    /// Why the last navigation failed, "<url>: <net error>", or why the helper ended; empty once one commits.
    var failure: String {
        let error = unsafe delivered.error
        return unsafe error.domain == UInt32(STITCH_ERROR_DOMAIN_NONE) ? "" : unsafe String(error.message)
    }
    /// The helper ended (crashed, hung, refused): nothing runs until the next load.
    var hasEnded: Bool { unsafe delivered.error.domain == UInt32(STITCH_ERROR_DOMAIN_PROCESS) }
    var icons: [Icon] {
        let state = unsafe delivered
        return unsafe UnsafeBufferPointer(start: state.icons, count: state.icon_count).compactMap { icon in
            unsafe URL(string: String(icon.url)).map { unsafe Icon(url: $0, sizes: String(icon.sizes), kind: icon.kind) }
        }
    }
    /// The last find's matches and the active one's ordinal from 1.
    var found: (matches: Int, active: Int) {
        let state = unsafe delivered
        return unsafe (Int(state.find_matches), Int(state.find_active))
    }
    /// When the current document's navigation started, then had its response's first and last byte, first presented a
    /// frame and a contentful one, then fired `DOMContentLoaded` and `load`, on the uptime clock; 0 until then.
    var paint: (start: UInt64, firstByte: UInt64, downloaded: UInt64, first: UInt64, contentful: UInt64, domReady: UInt64, load: UInt64) {
        let state = unsafe delivered
        return unsafe (
            state.navigation_start_ns, state.response_start_ns, state.response_end_ns, state.first_paint_ns, state.first_contentful_paint_ns,
            state.dom_content_loaded_ns, state.load_event_ns
        )
    }
    /// The current document's fetch before its first byte, on the uptime clock, each 0 when not taken: its redirects, its new
    /// connection's host lookup start and connect end (0 on a connection reused), then when its request went.
    var fetch: (redirectStart: UInt64, redirectEnd: UInt64, lookupStart: UInt64, connectEnd: UInt64, requestStart: UInt64) {
        let state = unsafe delivered
        return unsafe (state.redirect_start_ns, state.redirect_end_ns, state.domain_lookup_start_ns, state.connect_end_ns, state.request_start_ns)
    }
    /// The process of the current document's helper, 0 for none.
    var helperPid: Int { unsafe Int(delivered.helper_pid) }
    /// The certificate error the document failed on, 0 for none, and the SHA-256 of its leaf.
    var certificate: (error: Int32, leaf: [UInt8]) {
        let certificate = unsafe delivered.certificate
        return unsafe (certificate.error, withUnsafeBytes(of: certificate.leaf_sha256) { unsafe Array($0) })
    }
    /// The page's tab id as its session's extensions see it, nil until it has one.
    var extensionTabId: Int32? {
        let id = unsafe delivered.extension_tab_id
        return id < 0 ? nil : id
    }
    /// What waits for the engine to give the page its extension tab id.
    private var extensionTabWaiters: [(Int32) -> Void] = []

    /// Runs `body` with the page's extension tab id, at once or with the update that brings it; never if the page goes first.
    func withExtensionTabId(_ body: @escaping (Int32) -> Void) {
        if let extensionTabId { body(extensionTabId) } else { extensionTabWaiters.append(body) }
    }

    /// `url` in a new helper, the page a new-page `request` of another page opens, as the asking document's request, or
    /// the session history `history` holds, as `saveHistory` gave it.
    init(
        session: StitchSessionRef, url: String, opening request: StitchReplyRef? = nil, history: Data? = nil, width: Int, height: Int,
        scale: CGFloat, visibility: Visibility = .visible
    ) throws {
        self.session = session
        let state = StitchViewState(width: Float(width), height: Float(height), scale: Float(scale), visibility: visibility, requests: .permission)
        StitchSessionRef.environment
        try super.init(profile: session, url: url, opener: request, sessionState: history, state: state)
        session.add(self)
    }

    isolated deinit { session.remove(self) }

    /// Gives the page's extension tab id to what waited on it, then lets the tab hear the update.
    override func didUpdate(_ pointer: UnsafePointer<StitchUpdate>) {
        if unsafe pointer.pointee.changed & UInt32(STITCH_CHANGED_EXTENSION_TAB) != 0, let extensionTabId, !extensionTabWaiters.isEmpty {
            let waiters = extensionTabWaiters
            extensionTabWaiters = []
            for waiter in waiters { waiter(extensionTabId) }
        }
        unsafe onUpdate?(pointer)
    }

    /// The page's visibility while it is attached nowhere: attached, it follows its view.
    func setVisibility(_ visibility: Visibility) throws {
        guard visibility.rawValue != state.visibility else { return }
        try setState { $0.visibility = visibility.rawValue }
    }

    /// Shows the page at `width` by `height` points while it is attached nowhere.
    func show(width: Int, height: Int, scale: CGFloat) throws {
        try setState {
            ($0.width, $0.height, $0.scale) = (Float(max(width, 1)), Float(max(height, 1)), Float(scale))
            $0.visibility = Visibility.visible.rawValue
        }
    }

    /// The page's own zoom in percent, 0 to follow its site's.
    func setZoom(percent: Int) throws { try setState { $0.zoom_percent = UInt32(percent) } }

    func setExtensionTab(_ tab: StitchExtensionTab) throws { try setState { $0.tab = tab } }

    /// What a context menu offers for the last secondary press: the point in the page's view, the element pressed.
    struct ContextMenu {
        let point: CGPoint
        let media: UInt32
        let isEditable: Bool
        let linkURL: URL?
        let sourceURL: URL?
        let selection: String
    }

    /// Ends the find, its active match left selected.
    func stopFind() throws { try find("", options: .keepSelection) }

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
        let request: StitchReplyRef
        let name: String
        let origin: String
    }

    /// A response the page does not show, for the host to save or not: `request` answered with a path saves it.
    struct Download {
        let request: StitchReplyRef
        let id: UInt64
        let url: String
        let name: String
        let size: Int64
        let isUser: Bool
    }
}
