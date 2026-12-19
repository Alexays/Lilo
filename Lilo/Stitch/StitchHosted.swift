import AppKit
import LiloCore
import OSLog
import Security
import Stitch

private let logger = Logger(liloCategory: "stitch")

/// A profile's network and storage for its Stitch tabs: one per website data store, made with its first tab, so a profile
/// that never opens one pays nothing. A profile's lives until quit or the profile's deletion, as its session does; a private
/// store's ends with its last tab. Its pages run in sandboxed "Lilo Web Content" processes on
/// the engine's thread, which pushes what changed to the main queue: nothing runs here between two of its updates.
@MainActor
@safe final class StitchSessionRef: StitchProfileRef {
    /// The website data store it serves.
    let identifier: String
    /// Whether this session is an off-the-record (private) profile.
    let isPrivate: Bool
    /// Regular profile's Rust core handle for direct history/bookmark extension routing (always nil for private sessions).
    private weak var attachedCore: LiloCore?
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
    private var nextTag: UInt64 = 1
    /// What each tagged call (a clear, a cookie read, removal or import) is told when it ends.
    private var calls: [UInt64: (StitchEvent) -> Void] = unsafe [:]
    /// The observers that keep extensions in step with the profile's.
    var extensionObservers: [NSObjectProtocol] = []
    /// The profile whose extensions the session runs.
    weak var extensionRegistry: ProfileExtensionRegistry?
    /// The context menu items each extension added, by Lilo's extension id, in creation order.
    var extensionMenus: [String: [[String: Any]]] = [:]
    /// Answers the extension calls the engine leaves to Lilo; a notice expects no answer.
    var onExtensionAsk: ((StitchSessionRef, ExtensionAsk) -> Void)?
    /// Handles Rust extension UI directives (`webstoreBeginInstall`, `openPopup`, `sidePanelNotice`, `devtoolsNotice`, etc.).
    var onExtensionDirective: ((StitchSessionRef, [String: Any], StitchReplyRef?) -> Void)?
    /// Gives each page the tab state its extensions see; run once per turn after `extensionTabsChanged`.
    var syncExtensionTabs: ((StitchSessionRef) -> Void)?
    private var extensionTabsSyncScheduled = false
    /// The realms given credentials, as "<origin> <realm>": asked again, the server refused them.
    private var answeredRealms: Set<String> = []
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
        func fileStat(_ url: URL) -> stat? {
            var info = stat()
            return unsafe stat(url.path, &info) == 0 ? info : nil
        }
        // The file's device and number, as the engine names a program's links.
        func identity(_ info: stat?) -> String? {
            guard let info else { return nil }
            return String(UInt64(bitPattern: Int64(info.st_dev)), radix: 16) + "-" + String(info.st_ino, radix: 16)
        }
        let links = ["Lilo Web Content", "Lilo Media", "Lilo WebRTC", "Lilo GPU"].compactMap { name -> URL? in
            let program = directory.appendingPathComponent(name)
            guard let programInfo = fileStat(program), let id = identity(programInfo) else { return nil }
            // Then the program's path from its innermost app bundle, as the engine keeps it.
            let parts = program.pathComponents
            let link = root.appendingPathComponent(id)
                .appendingPathComponent(parts.lastIndex { $0.hasSuffix(".app") }.map { parts[$0...].joined(separator: "/") } ?? name)
            guard identity(fileStat(link)) != id else { return nil }
            // The engine uses the links only in a directory no other user can enter.
            try? files.createDirectory(at: root, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])
            // Hard links cannot cross volumes (e.g. an app on an external drive): never remove the engine's cross-volume copy.
            guard let rootInfo = fileStat(root), rootInfo.st_dev == programInfo.st_dev else { return nil }
            try? files.createDirectory(at: link.deletingLastPathComponent(), withIntermediateDirectories: true)
            if (try? files.linkItem(at: program, to: link)) == nil {
                // Made by the engine meanwhile, whose page pays the scan; else a link to an earlier file.
                guard identity(fileStat(link)) != id else { return nil }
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
    /// made now keeps the session cookies of the last when `restoreSessionCookies`, as Chrome's "Continue where you left off".
    static func shared(identifier: String, directory: URL?, restoreSessionCookies: Bool = false) throws -> StitchSessionRef {
        let session = try sessions[identifier]?.session ?? StitchSessionRef(
            identifier: identifier, directory: directory, restoreSessionCookies: restoreSessionCookies)
        sessions[identifier] = Weak(session: session)
        // Each ask keeps a profile's session: one a clear dropped comes back with the next tab.
        if directory != nil { profiles[identifier] = session }
        return session
    }

    /// The profile of `identifier` is gone: its session ends with its last page.
    static func end(_ identifier: String) { profiles[identifier] = nil }

    private init(identifier: String, directory: URL?, restoreSessionCookies: Bool) throws {
        self.identifier = identifier
        self.isPrivate = directory == nil
        guard Self.isAvailable, let engine = Self.engine else {
            throw StitchError(status: .unsupported, message: "no Stitch engine in this build")
        }
        var options: Options = [.remote, .askCredentials, .extensionHost]
        if restoreSessionCookies { options.insert(.restoreSessionCookies) }
        // A private space's profile is Chrome's incognito one: extensions see it only with the user's incognito access.
        // A regular profile reports cookie changes and permits extension-created private windows.
        if directory == nil {
            options.insert(.incognito)
        } else {
            options.insert([.cookieChanges, .extensionPrivateWindows])
        }
        try unsafe super.init(engine: engine, directory: directory?.path ?? "", options: options, cookieKey: directory == nil ? [] : Self.cookieKey)
        unsafe lilo_ext_profile_register(handle.raw, isPrivate, nil)
        if let directory {
            // The website cookies a copy of the installed Lilo left for this profile, once.
            var folder = directory.deletingLastPathComponent().path(percentEncoded: false)
            if unsafe folder.withUTF8({ unsafe lilo_session_import_cookies(handle.raw, $0.baseAddress, $0.count) }) < 0 {
                logger.error("cookie import from Lilo failed")
            }
        }
    }

    /// Associates a regular session with its profile's `LiloCore` for direct Rust history/bookmark extension routing
    /// and non-private data event publishing. Private sessions ignore this call (fail-closed).
    func attachCore(_ core: LiloCore?) {
        guard !isPrivate else { return }
        attachedCore = core
        unsafe lilo_ext_profile_register(handle.raw, false, core?.rawHandle)
    }

    isolated deinit {
        // A fetch outliving its session hears no response: its waiter ends now.
        for response in fetches.values { response(nil, "") }
        lilo_session_end(handle.raw)
        extensionObservers.forEach(NotificationCenter.default.removeObserver)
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
            // Only a profile on disk tells them: a private space's are not its extensions'.
            case UInt32(STITCH_EVENT_COOKIE):
                unsafe extensionRegistry?.cookieChanged(ProfileCookie(event.cookie), change: event.cookie_change)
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
        // An extension's `since` may be any double, NaN or past Int64 included, which would trap.
        let ms = since.timeIntervalSince1970 * 1000
        let sinceMs = ms > 0 ? min(ms, 1e15) : 0
        await unsafe tagged((), "clear") { tag in
            // Stitch takes a host as a URL writes it: an IPv6 address in brackets.
            unsafe [site.contains(":") ? "[\(site)]" : site].withStitchTexts { text in
                var clear = unsafe StitchClearData(kinds: kinds, site: text[0], since_ms: Int64(sinceMs))
                return unsafe stitch_profile_clear_data(handle, &clear, tag)
            }
        } done: { _ in }
    }

    /// The profile's cookies a request to `url` would send (any when empty) of `name` (any when nil), `domain` and its
    /// subdomains, `path`, unpartitioned or of `partition`'s, as STITCH_COOKIE_QUERY_* `flags` filter them, in Chrome's order;
    /// removed from the profile when `remove`, each told to cookies.onChanged. Empty when the engine refuses the query.
    func cookies(
        url: String = "", name: String? = nil, domain: String = "", path: String = "", partition: String = "", flags: UInt32 = 0,
        remove: Bool = false
    ) async -> [ProfileCookie] {
        await unsafe tagged([], "cookies") { tag in
            unsafe [url, name ?? "", domain, path, partition].withStitchTexts { text in
                var query = unsafe StitchCookieQuery(
                    url: text[0], name: name == nil ? StitchText() : text[1], domain: text[2], path: text[3], partition: text[4], flags: flags)
                return unsafe remove ? stitch_profile_remove_cookie(handle, &query, tag) : stitch_profile_cookies(handle, &query, tag)
            }
        } done: { event in
            unsafe UnsafeBufferPointer(start: event.cookies, count: event.cookie_count).map { unsafe ProfileCookie($0) }
        }
    }

    /// Stores `cookies` as stitch_profile_import_cookies does, returning how many the profile took; nil when the engine
    /// refused the import.
    func importCookies(_ cookies: [ProfileCookie]) async -> Int? {
        guard !cookies.isEmpty else { return 0 }
        return await unsafe tagged(nil, "cookie import") { tag in
            unsafe cookies.flatMap { [$0.name, $0.value, $0.domain, $0.path, $0.partition] }.withStitchTexts { text in
                let list = unsafe cookies.enumerated().map { index, cookie in
                    unsafe StitchCookie(
                        name: text[index * 5], value: text[index * 5 + 1], domain: text[index * 5 + 2], path: text[index * 5 + 3],
                        partition: text[index * 5 + 4], expiry: cookie.expiry, flags: cookie.flags, same_site: cookie.sameSite,
                        created: cookie.created)
                }
                return unsafe stitch_profile_import_cookies(handle, list, list.count, tag)
            }
        } done: { event in unsafe Int(event.received) }
    }

    /// Makes tagged call `call`, then returns what `done` reads of its DONE event, or `refused` when the engine refused it.
    private func tagged<T: Sendable>(
        _ refused: T, _ name: String, _ call: (UInt64) -> StitchStatus, done: @escaping (StitchEvent) -> T
    ) async -> T {
        let tag = nextTag
        nextTag += 1
        return await withCheckedContinuation { continuation in
            let status = call(tag)
            guard status == .ok else {
                logger.error("stitch \(name, privacy: .public): status \(status.rawValue)")
                return continuation.resume(returning: refused)
            }
            unsafe calls[tag] = { event in
                if unsafe event.error.domain != UInt32(STITCH_ERROR_DOMAIN_NONE) {
                    logger.error("stitch \(name, privacy: .public): \(unsafe String(event.error.message), privacy: .public)")
                }
                unsafe continuation.resume(returning: done(event))
            }
        }
    }

    /// A tagged call ended: a clear or cookie call, an extension's load, or the profile's build (tag 0).
    private func done(_ event: StitchEvent) {
        let failed = unsafe event.error.domain != UInt32(STITCH_ERROR_DOMAIN_NONE)
        if let call = unsafe calls.removeValue(forKey: event.id) { return unsafe call(event) }
        var stitchId = unsafe String(event.name)
        let handled = unsafe stitchId.withUTF8 { bytes in
            unsafe lilo_ext_done(handle.raw, event.id, bytes.baseAddress, bytes.count, failed)
        }
        if handled {
            if failed {
                logger.error("stitch extension load failed: \(unsafe String(event.error.message), privacy: .public)")
            }
            return
        }
        if unsafe event.id == 0, failed {
            logger.error("stitch profile could not be built: \(unsafe String(event.error.message), privacy: .public)")
        }
    }

    /// What a new session's first page needs and does not have yet (`hold`): its filter lists. The
    /// work waiting for them runs once all are in, so that page's first request already has them.
    private var holds = 0
    private var holdWaiters: [() -> Void] = []

    /// Runs `body` once what the session waits for is in, at once when it waits for nothing.
    func whenReady(_ body: @escaping () -> Void) {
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

    /// Synchronizes the session's extensions in lilo-core's Rust host: loads new/changed extensions (passing
    /// `STITCH_EXTENSION_RESUME` on regular profile startup), removes unloaded ones, and updates user flags & site access.
    func setExtensions(_ wanted: [String: StitchExtensionLoad]) {
        extensionMenus = extensionMenus.filter { wanted[$0.key] != nil }
        let items: [[String: Any]] = wanted.map { id, load in
            var access: [String: Any] = ["mode": load.accessMode]
            if !load.accessSites.isEmpty { access["sites"] = load.accessSites }
            return [
                "id": id,
                "path": load.path,
                "version": load.version,
                "fileAccess": load.fileAccess,
                "incognito": load.incognito,
                "userScripts": load.userScripts,
                "resume": load.resume,
                "access": access
            ]
        }
        guard let data = try? JSONSerialization.data(withJSONObject: items) else { return }
        unsafe data.withUnsafeBytes { bytes in
            unsafe lilo_ext_sync(handle.raw, bytes.baseAddress?.assumingMemoryBound(to: UInt8.self), bytes.count)
        }
    }

    var hasExtensions: Bool { lilo_ext_has_extensions(handle.raw) }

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
        var stitchId = unsafe String(event.name)
        var name = unsafe String(event.method)
        var args = unsafe String(event.text)
        let isNotice = unsafe event.kind == UInt32(STITCH_EVENT_EXTENSION_NOTICE)
        let replyRaw = unsafe event.reply.raw
        var out = unsafe LiloBytes(start: nil, length: 0)
        unsafe stitchId.withUTF8 { callerBytes in
            unsafe name.withUTF8 { methodBytes in
                unsafe args.withUTF8 { argsBytes in
                    unsafe lilo_ext_handle_event(
                        handle.raw,
                        isPrivate ? nil : attachedCore?.rawHandle,
                        isNotice,
                        replyRaw,
                        callerBytes.baseAddress, callerBytes.count,
                        methodBytes.baseAddress, methodBytes.count,
                        argsBytes.baseAddress, argsBytes.count,
                        event.tab,
                        &out
                    )
                }
            }
        }
        defer { unsafe lilo_core_free(out) }
        guard unsafe out.length > 0, let ptr = unsafe out.start else {
            // Completely handled (and replied, if applicable) in Rust.
            return
        }
        let data = unsafe Data(bytes: ptr, count: out.length)
        guard let directive = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
              let action = directive["action"] as? String else {
            if !isNotice, replyRaw != 0 {
                unsafe StitchReplyRef(event.reply).answer(.deny, text: "\(name) failed")
            }
            return
        }
        if action == "forward" {
            let request = unsafe StitchReplyRef(event.reply)
            guard let id = directive["extensionId"] as? String, let onExtensionAsk else {
                if !isNotice { failExtensionAsk(request, "\(name) is not available") }
                return
            }
            let values = (try? JSONSerialization.jsonObject(with: Data(args.utf8))) as? [Any] ?? []
            unsafe onExtensionAsk(self, ExtensionAsk(request: request, extensionId: id, name: name, args: values, tab: event.tab, isNotice: isNotice))
            return
        }
        let replyRef: StitchReplyRef? = (!isNotice && replyRaw != 0) ? unsafe StitchReplyRef(event.reply) : nil
        if let onExtensionDirective {
            onExtensionDirective(self, directive, replyRef)
        } else if let replyRef {
            failExtensionAsk(replyRef, "\(name) is not available")
        }
    }

    /// Resolves a pending `webstorePrivate.beginInstallWithManifest3` user confirmation through Rust.
    @discardableResult
    func confirmWebStoreInstall(extensionId: String, request: StitchReplyRef?, approved: Bool) -> Bool {
        let replyRaw = request?.take()?.raw ?? 0
        var id = extensionId
        return unsafe id.withUTF8 { bytes in
            unsafe lilo_ext_webstore_confirm(handle.raw, bytes.baseAddress, bytes.count, replyRaw, approved)
        }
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
        guard let data = try? JSONSerialization.data(withJSONObject: args) else { return false }
        var idCopy = id
        var nameCopy = name
        return unsafe idCopy.withUTF8 { idBytes in
            unsafe nameCopy.withUTF8 { nameBytes in
                unsafe data.withUnsafeBytes { argBytes in
                    unsafe lilo_ext_send_event(
                        handle.raw,
                        idBytes.baseAddress, idBytes.count,
                        nameBytes.baseAddress, nameBytes.count,
                        argBytes.baseAddress?.assumingMemoryBound(to: UInt8.self), argBytes.count
                    )
                }
            }
        }
    }

    /// Publishes a host data event (bookmarks, non-private history, tabGroups, windows, zoom, idle, sessions) through Rust.
    /// Fail-closed: `isPrivateSource == true` or a private session drops the event.
    @discardableResult
    func publishExtensionDataEvent(_ name: String, args: Any, isPrivateSource: Bool = false) -> Bool {
        guard !isPrivate, !isPrivateSource,
              let data = try? JSONSerialization.data(withJSONObject: args) else { return false }
        var nameCopy = name
        return unsafe nameCopy.withUTF8 { nameBytes in
            unsafe data.withUnsafeBytes { argBytes in
                unsafe lilo_ext_publish_data_event(
                    handle.raw,
                    nameBytes.baseAddress, nameBytes.count,
                    argBytes.baseAddress?.assumingMemoryBound(to: UInt8.self), argBytes.count,
                    isPrivateSource
                )
            }
        }
    }

    /// Applies batched tab placements atomically via Rust (auto-tagging shifted neighbors with `STITCH_EXTENSION_TAB_INDEX_SHIFT`).
    @discardableResult
    func placeTabs(_ placements: [[String: Any]], muteReply: StitchReplyRef? = nil) -> Bool {
        guard let data = try? JSONSerialization.data(withJSONObject: placements) else { return false }
        let replyRaw = muteReply?.take()?.raw ?? 0
        return unsafe data.withUnsafeBytes { bytes in
            unsafe lilo_ext_place_tabs(handle.raw, bytes.baseAddress?.assumingMemoryBound(to: UInt8.self), bytes.count, replyRaw)
        }
    }

    /// Opens hidden `STITCH_VIEW_DEVTOOLS` pages for installed extensions declaring `devtools_page`.
    @discardableResult
    func openDevToolsExtensions(for inspectedTabId: Int32) -> UInt32 {
        lilo_ext_devtools_open(handle.raw, inspectedTabId)
    }

    /// Destroys all `STITCH_VIEW_DEVTOOLS` pages and state for `inspectedTabId`.
    func closeDevToolsExtensions(for inspectedTabId: Int32) {
        lilo_ext_devtools_close(handle.raw, inspectedTabId)
    }

    /// Reads the current Rust-owned DevTools extension panels/sidebars/buttons/recorder state for `inspectedTabId`.
    func devToolsExtensionState(for inspectedTabId: Int32) -> [String: Any]? {
        var out = unsafe LiloBytes(start: nil, length: 0)
        unsafe lilo_ext_devtools_state(handle.raw, inspectedTabId, &out)
        defer { unsafe lilo_core_free(out) }
        guard unsafe out.length > 0, let ptr = unsafe out.start else { return nil }
        return (try? JSONSerialization.jsonObject(with: unsafe Data(bytes: ptr, count: out.length))) as? [String: Any]
    }

    /// Reads the current Rust-owned side panel behavior/URL info for `extensionId` and `tabId` (< 0 for global).
    func sidePanelInfo(for extensionId: String, tabId: Int32 = -1) -> [String: Any]? {
        var idCopy = extensionId
        var out = unsafe LiloBytes(start: nil, length: 0)
        unsafe idCopy.withUTF8 { bytes in
            unsafe lilo_ext_side_panel_info(handle.raw, bytes.baseAddress, bytes.count, tabId, &out)
        }
        defer { unsafe lilo_core_free(out) }
        guard unsafe out.length > 0, let ptr = unsafe out.start else { return nil }
        return (try? JSONSerialization.jsonObject(with: unsafe Data(bytes: ptr, count: out.length))) as? [String: Any]
    }

    /// The tabs' order, activation or window changed: their state reaches the engine once, at the end of the turn.
    func extensionTabsChanged() {
        guard hasExtensions, syncExtensionTabs != nil, !extensionTabsSyncScheduled else { return }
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

    /// Sends `request` as the profile's own request made by `origin` (the URL's when empty), once the session is ready
    /// (its filter lists in): its cookies, proxy and rules, redirects as `redirect` (a STITCH_FETCH_REDIRECT_* mode) says,
    /// Set-Cookie stored. With `hosts` (match patterns, one per line) it is CORS-checked as an extension's request with
    /// those host permissions, else unchecked as a download, a top-level visit of the URL as Chrome's. `response`
    /// hears the response, to answer as a download, and its head ("200\r\nName: value\r\n"), or nil when the engine
    /// refuses the request or the fetch failed before its response. A download saved to an empty path gives its body to
    /// `sink`. Returns what cancels it, after which `response` hears nothing.
    @discardableResult
    func fetch(
        _ request: URLRequest, origin: String = "", redirect: UInt32 = STITCH_FETCH_REDIRECT_FOLLOW,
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
                unsafe [url, request.httpMethod ?? "", headers, origin, hosts ?? ""].withStitchTexts { text in
                    var fetch = unsafe StitchFetch(
                        url: text[0], method: text[1], headers: text[2],
                        body: StitchText(text: body.baseAddress?.assumingMemoryBound(to: CChar.self), length: body.count),
                        redirect: redirect, mode: hosts == nil ? STITCH_FETCH_MODE_NAVIGATE : STITCH_FETCH_MODE_CORS,
                        credentials: STITCH_FETCH_CREDENTIALS_INCLUDE,
                        origin: text[3], top_origin: StitchText(), caller: caller, hosts: text[4],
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

/// A cookie of a profile, as Stitch keeps it, or one of another store to import.
struct ProfileCookie: Equatable, Sendable {
    var name: String
    var value: String
    /// The host of a host-only cookie, else the domain with its leading dot.
    var domain: String
    var path: String
    /// The top-level site of a partitioned cookie, as "https://example.com"; empty for an unpartitioned one.
    var partition = ""
    /// Seconds since the Unix epoch; 0 for a session cookie.
    var expiry: Double = 0
    /// STITCH_COOKIE_* bits.
    var flags: UInt32 = 0
    var sameSite = UInt32(STITCH_SAME_SITE_UNSPECIFIED)
    /// Seconds since the Unix epoch; 0 for unknown, which an import takes as now and lets replace any.
    var created: Double = 0

    init(name: String, value: String, domain: String, path: String) {
        (self.name, self.value, self.domain, self.path) = (name, value, domain, path)
    }

    /// A cookie of another store; a domain cookie has its leading dot, `sameSite` is "lax", "strict" or "none" in any case.
    init(name: String, value: String, domain: String, path: String, expires: Date?, secure: Bool, httpOnly: Bool, sameSite: String?) {
        self.init(name: name, value: value, domain: domain, path: path)
        expiry = expires?.timeIntervalSince1970 ?? 0
        flags = (secure ? UInt32(STITCH_COOKIE_SECURE) : 0) | (httpOnly ? UInt32(STITCH_COOKIE_HTTP_ONLY) : 0)
            | (domain.hasPrefix(".") ? 0 : UInt32(STITCH_COOKIE_HOST_ONLY))
        self.sameSite = switch sameSite?.lowercased() {
        // WebKit reads a cookie without SameSite as None, which Chrome refuses without Secure: Chrome's default then.
        case "none" where secure: UInt32(STITCH_SAME_SITE_NONE)
        case "lax": UInt32(STITCH_SAME_SITE_LAX)
        case "strict": UInt32(STITCH_SAME_SITE_STRICT)
        default: UInt32(STITCH_SAME_SITE_UNSPECIFIED)
        }
    }

    /// A cookie of WebKit's store, with its creation time.
    init(_ cookie: HTTPCookie) {
        self.init(
            name: cookie.name, value: cookie.value, domain: cookie.domain, path: cookie.path, expires: cookie.expiresDate,
            secure: cookie.isSecure, httpOnly: cookie.isHTTPOnly, sameSite: cookie.sameSitePolicy?.rawValue)
        created = Self.creation(at: (cookie.properties?[HTTPCookiePropertyKey("Created")] as? Double).map { $0 + Date.timeIntervalBetween1970AndReferenceDate })
    }

    /// `created` for a cookie of another store created at `seconds` since 1970: when it keeps no time, not one or one
    /// to come, 1, older than any cookie, so the import replaces none.
    static func creation(at seconds: Double?) -> Double {
        guard let seconds, seconds > 0, seconds <= Date().timeIntervalSince1970 else { return 1 }
        return seconds
    }

    init(_ cookie: StitchCookie) {
        (name, value, domain, path, partition) = unsafe (String(cookie.name), String(cookie.value), String(cookie.domain), String(cookie.path), String(cookie.partition))
        (expiry, flags, sameSite, created) = unsafe (cookie.expiry, cookie.flags, cookie.same_site, cookie.created)
    }

    var isSecure: Bool { flags & UInt32(STITCH_COOKIE_SECURE) != 0 }

    /// The cookie for a WebKit store, unpartitioned.
    var httpCookie: HTTPCookie? {
        var properties: [HTTPCookiePropertyKey: Any] = [.name: name, .value: value, .domain: domain, .path: path]
        if expiry != 0 { properties[.expires] = Date(timeIntervalSince1970: expiry) }
        if isSecure { properties[.secure] = "TRUE" }
        if flags & UInt32(STITCH_COOKIE_HTTP_ONLY) != 0 { properties[HTTPCookiePropertyKey("HttpOnly")] = "TRUE" }
        return HTTPCookie(properties: properties)
    }
}

/// An extension as lilo-core's Rust host loads it into Stitch: unpacked path, version, user flags,
/// startup resume flag (`STITCH_EXTENSION_RESUME`), and site access mode/patterns.
struct StitchExtensionLoad: Equatable {
    var path: String
    var version: String
    var fileAccess: Bool = false
    var incognito: Bool = false
    var userScripts: Bool = false
    var resume: Bool = false
    var accessMode: String = "all"
    var accessSites: [String] = []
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

    /// The page's intrinsic content size (used to auto-size `STITCH_VIEW_POPUP` popovers).
    var contentSize: CGSize {
        let state = unsafe delivered
        return unsafe CGSize(width: CGFloat(state.content_width), height: CGFloat(state.content_height))
    }

    /// `url` in a new helper, the page a new-page `request` of another page opens, as the asking document's request, or
    /// the session history `history` holds, as `saveHistory` gave it.
    init(
        session: StitchSessionRef, url: String, opening request: StitchReplyRef? = nil, history: Data? = nil,
        kind: Kind = .tab, initialTab: StitchExtensionTab? = nil,
        width: Int, height: Int, scale: CGFloat, visibility: Visibility = .visible
    ) throws {
        self.session = session
        var state = StitchViewState(width: Float(width), height: Float(height), scale: Float(scale), visibility: visibility, requests: .permission)
        if let initialTab { state.tab = initialTab }
        StitchSessionRef.environment
        try super.init(profile: session, url: url, opener: request, sessionState: history, kind: kind, state: state)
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

    /// Sets the page's zoom factor via stitch-sdk (`lilo_ext_view_set_zoom`).
    @discardableResult
    func setZoomFactor(_ factor: Double) -> Bool {
        lilo_ext_view_set_zoom(handle.raw, Float(factor))
    }

    /// Discards the committed page via stitch-sdk (`lilo_ext_view_discard`).
    @discardableResult
    func discard() -> Bool {
        lilo_ext_view_discard(handle.raw)
    }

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
