import Foundation
import GRDB
import LiloCore

/// Key-value settings, kept by lilo-core in the app support directory: a read copies the value out under the
/// store's lock (accessors sit on hot paths: per-navigation and per-tab-activation); a write returns at once and
/// reaches the disk on the store's own thread.
@MainActor
@safe final class SettingsStore {
    /// Nil once closed at quit: reads then serve defaults and writes go nowhere.
    private var settings: OpaquePointer?
    /// Outlives the store's thread, which close() joins.
    private let failures = WriteFailures()
    /// Set when the stored settings could not be read: every accessor then serves defaults for the session, and
    /// the caller must surface the degradation instead of letting it pass as a fresh install.
    private(set) var initialLoadError: Error?
    /// Told of each write that failed, on the main actor: the store retries it with the next write.
    var writeFailed: ((Error) -> Void)? {
        get { failures.handler }
        set { failures.handler = newValue }
    }

    /// Opens the settings kept in `directory`. Their first open moves in the rows of `legacy`'s settings table.
    init(directory: URL, legacy: DatabasePool?) {
        var fresh = false
        var settings = unsafe Self.open(directory, failures, fresh: &fresh, error: &initialLoadError)
        if fresh, let opened = unsafe settings, let legacy {
            do {
                let rows = try legacy.read { try Row.fetchAll($0, sql: "SELECT key, value FROM settings") }
                for row in rows {
                    if let key: String = row["key"], let value: String = row["value"] { unsafe Self.write(opened, key: key, value: value) }
                }
                unsafe lilo_settings_fold(opened)
            } catch {
                // Kept off the real directory, so the next launch tries the move again.
                unsafe lilo_settings_close(opened)
                initialLoadError = error
                unsafe settings = nil
            }
        }
        if unsafe settings == nil {
            let scratch = FileManager.default.temporaryDirectory.appending(path: "lilo-settings-\(UUID().uuidString)")
            try? FileManager.default.createDirectory(at: scratch, withIntermediateDirectories: true)
            var unread: Error?
            unsafe settings = unsafe Self.open(scratch, failures, fresh: &fresh, error: &unread)
        }
        unsafe self.settings = unsafe settings
    }

    isolated deinit {
        close()
    }

    /// Writes what is still queued; the store then serves defaults.
    func close() {
        guard let settings = unsafe settings else { return }
        unsafe lilo_settings_close(settings)
        unsafe self.settings = nil
    }

    /// Nonisolated: the failure callback runs on the store's thread.
    private nonisolated static func open(_ directory: URL, _ failures: WriteFailures, fresh: inout Bool, error: inout Error?) -> OpaquePointer? {
        var code: Int32 = 0
        var path = directory.path(percentEncoded: false)
        let context = unsafe Unmanaged.passUnretained(failures).toOpaque()
        let settings = unsafe path.withUTF8 { path in
            unsafe lilo_settings_open(path.baseAddress, path.count, { context, code in
                let failures = unsafe Unmanaged<WriteFailures>.fromOpaque(context!).takeUnretainedValue()
                // A full disk reads as the rest of the app reports it.
                let error: Error = code == ENOSPC ? CocoaError(.fileWriteOutOfSpace) : POSIXError(POSIXErrorCode(rawValue: code) ?? .EIO)
                Task { @MainActor in failures.handler?(error) }
            }, context, &fresh, &code)
        }
        if unsafe settings == nil { error = POSIXError(POSIXErrorCode(rawValue: code) ?? .EIO) }
        return unsafe settings
    }

    /// Served while nothing is stored, and never stored themselves, so a newer default reaches everyone who
    /// kept the old one.
    static let defaults = [
        "agentSystemPrompt": "lilo",
        "agentSystemPromptText": ConversationHost.liloSystemPrompt
    ]

    func get(_ key: String) -> String? {
        stored(key) ?? Self.defaults[key]
    }

    private func stored(_ key: String) -> String? {
        guard let settings = unsafe settings else { return nil }
        var key = key, capacity = 64
        return unsafe key.withUTF8 { key in
            while true {
                var length = -1
                let value = unsafe String(unsafeUninitializedCapacity: capacity) { buffer in
                    length = unsafe lilo_settings_get(settings, key.baseAddress, key.count, buffer.baseAddress, capacity)
                    return length <= capacity ? max(length, 0) : 0
                }
                if length < 0 { return nil }
                if length <= capacity { return value }
                // Set longer since the first call: read again into a buffer that long.
                capacity = length
            }
        }
    }

    /// An empty value for a key with a default restores that default.
    func set(_ key: String, value: String) {
        if let fallback = Self.defaults[key], value.isEmpty || value == fallback { return remove(key) }
        unsafe Self.write(settings, key: key, value: value)
    }

    func remove(_ key: String) {
        guard let settings = unsafe settings else { return }
        var key = key
        unsafe key.withUTF8 { key in unsafe lilo_settings_remove(settings, key.baseAddress, key.count) }
    }

    private static func write(_ settings: OpaquePointer?, key: String, value: String) {
        guard let settings = unsafe settings else { return }
        var (key, value) = (key, value)
        unsafe key.withUTF8 { key in
            unsafe value.withUTF8 { value in
                unsafe lilo_settings_set(settings, key.baseAddress, key.count, value.baseAddress, value.count)
            }
        }
    }

    func allSettings() -> [String: String] {
        var stored: [String: String] = [:]
        if let settings = unsafe settings {
            var capacity = 4096
            while true {
                var length = 0
                let json = unsafe [UInt8](unsafeUninitializedCapacity: capacity) { buffer, count in
                    length = unsafe lilo_settings_all(settings, buffer.baseAddress, capacity)
                    count = length <= capacity ? length : 0
                }
                if length <= capacity {
                    stored = (try? JSONDecoder().decode([String: String].self, from: Data(json))) ?? [:]
                    break
                }
                capacity = length
            }
        }
        return stored.merging(Self.defaults) { stored, _ in stored }
    }

    // MARK: - Typed Helpers

    var searchEngine: String { self.get("searchEngine") ?? "google" }

    var askDownloadLocation: Bool {
        get { get("askDownloadLocation") == "true" }
        set { set("askDownloadLocation", value: newValue ? "true" : "false") }
    }

    var searchSuggestions: Bool { (get("searchSuggestions") ?? "true") == "true" }

    var lifecyclePreset: LifecyclePreset {
        get { LifecyclePreset(rawValue: get("lifecyclePreset") ?? "") ?? .balanced }
        set { set("lifecyclePreset", value: newValue.rawValue) }
    }

    var defaultZoom: Double {
        get { Double(get("defaultZoom") ?? "1.0") ?? 1.0 }
        set { set("defaultZoom", value: String(newValue)) }
    }

    var sidebarWidth: Double {
        get { Double(get("sidebarWidth") ?? "256") ?? 256 }
        set { set("sidebarWidth", value: String(newValue)) }
    }

    var sidebarRail: Bool {
        get { get("sidebarRail") == "true" }
        set { set("sidebarRail", value: newValue ? "true" : "false") }
    }

    /// One Agents space per profile agents work in, comma-separated.
    var agentsSpaceIds: [UUID] {
        (get(AgentControl.agentsSpaceKey) ?? "").split(separator: ",").compactMap { UUID(uuidString: String($0)) }
    }

    var sidebarVisible: Bool {
        get { (get("sidebarVisible") ?? "true") == "true" }
        set { set("sidebarVisible", value: newValue ? "true" : "false") }
    }

    var toolbarVisible: Bool {
        get { (get("toolbarVisible") ?? "true") == "true" }
        set { set("toolbarVisible", value: newValue ? "true" : "false") }
    }

    var tabLayout: TabLayout {
        TabLayout(storedPosition: get("tabPosition"), storedAddress: get("addressPlacement"))
    }

    var windowBackgroundColor: String {
        get { get("windowBackgroundColor") ?? "" }
        set { set("windowBackgroundColor", value: newValue) }
    }

    var downloadsFolder: URL {
        get {
            get("downloadsFolder").map { URL(fileURLWithPath: $0) }
                ?? BuildIdentity.defaultDownloadsDirectory
        }
        set { set("downloadsFolder", value: newValue.path) }
    }

    /// Set at each clean quit: how long the user was away decides whether a launch opens on no tab.
    var lastQuitAt: Date? {
        get { get("lastQuitAt").flatMap(Double.init).map(Date.init(timeIntervalSince1970:)) }
        set { set("lastQuitAt", value: String(newValue?.timeIntervalSince1970 ?? 0)) }
    }

    var emptyWindowOnLaunch: Bool { self.get("emptyWindowOnLaunch") == "true" }

    var sessionCleanShutdown: Bool {
        get { (get("sessionCleanShutdown") ?? "true") == "true" }
        set { set("sessionCleanShutdown", value: newValue ? "true" : "false") }
    }

    /// "false" from a fresh install until the onboarding ends; "true" for an install that already has data.
    func resolveOnboarding(freshInstall: Bool) {
        guard get("onboardingCompleted") == nil else { return }
        // A failed load looks empty but is not a fresh install.
        set("onboardingCompleted", value: freshInstall && initialLoadError == nil ? "false" : "true")
    }

    var shouldShowOnboarding: Bool { self.get("onboardingCompleted") == "false" }

    var onboardingStep: Int {
        get { Int(get("onboardingStep") ?? "0") ?? 0 }
        set { set("onboardingStep", value: String(newValue)) }
    }

    func completeOnboarding() {
        set("onboardingCompleted", value: "true")
        remove("onboardingStep")
    }

    var didPromptDefaultBrowser: Bool {
        get { (get("didPromptDefaultBrowser") ?? "false") == "true" }
        set { set("didPromptDefaultBrowser", value: newValue ? "true" : "false") }
    }

    var contentBlockerEnabled: Bool { (get("contentBlockerEnabled") ?? "true") == "true" }

    /// The content blocker's list categories: all on but annoyances, regional lists by system language.
    var filterListSelection: FilterListService.ListSelection {
        FilterListService.ListSelection(
            trackers: get("blockerTrackers") != "false",
            cookieNotices: get("blockerCookieNotices") != "false",
            annoyances: get("blockerAnnoyances") == "true",
            badware: get("blockerBadware") != "false",
            regional: get("blockerRegional") != "false",
            languages: Locale.preferredLanguages
        )
    }

    /// Global Privacy Control / Do Not Track signals, injected via JS only.
    var sendGPC: Bool { (get("sendGPC") ?? "true") == "true" }

    /// Pages render at the display's refresh rate rather than near 60 fps.
    var fullRefreshRate: Bool { (get("fullRefreshRate") ?? "true") == "true" }

    /// WebKit's tracking prevention (ITP); on unless the user turns it off.
    var preventCrossSiteTracking: Bool { (get("preventCrossSiteTracking") ?? "true") == "true" }

    var minimumFontSize: CGFloat { CGFloat(Double(get("minimumFontSize") ?? "") ?? 0) }

    /// Upgrade http navigations to https, showing a warning page on failure.
    var httpsOnly: Bool { (get("httpsOnly") ?? "false") == "true" }

    /// Remove every persistent profile's cookies and website data when the app quits.
    var clearSiteDataOnQuit: Bool { (get("clearSiteDataOnQuit") ?? "false") == "true" }

    /// The quit shortcut must be held about a second to quit; a tap only shows the HUD.
    var holdToQuit: Bool { self.get("holdToQuit") == "true" }

    /// Auto-enter Picture-in-Picture when leaving a tab with active media (a call or playing video).
    var autoPictureInPicture: Bool { (get("autoPictureInPicture") ?? "true") == "true" }

    /// While Lilo is in front, a left call docks in the sidebar rather than the floating panel.
    var dockCallsInSidebar: Bool { (get("dockCallsInSidebar") ?? "true") == "true" }

    /// Requests for a new window (New Window, a tab moved out, an extension window) open tabs in the
    /// current window instead.
    var singleWindow: Bool { self.get("singleWindow") == "true" }

    /// Cmd+Opt+N opens a Little window from any app.
    var littleWindowHotKey: Bool { self.get("littleWindowHotKey") != "false" }

    enum ExternalLinkDestination: Equatable {
        case currentSpace, littleWindow, space(UUID)
    }

    /// Where a link from another app opens: the first matching `externalLinkRules` entry (host, subdomain or contained text), else
    /// `externalLinkDefault`. A destination is "little" or a Space id; a missing Space falls back to the default, then the current one.
    func externalLinkDestination(for url: URL, spaceExists: (UUID) -> Bool) -> ExternalLinkDestination {
        func resolve(_ value: String?) -> ExternalLinkDestination? {
            if value == "little" { return .littleWindow }
            return value.flatMap(UUID.init(uuidString:)).flatMap { spaceExists($0) ? .space($0) : nil }
        }
        let fallback = resolve(get("externalLinkDefault")) ?? .currentSpace
        guard let json = get("externalLinkRules"),
              let rules = try? JSONSerialization.jsonObject(with: Data(json.utf8)) as? [[String: String]] else { return fallback }
        let host = url.host()?.lowercased() ?? ""
        let text = url.absoluteString.lowercased()
        let rule = rules.first { rule in
            let pattern = (rule["pattern"] ?? "").trimmingCharacters(in: .whitespaces).lowercased()
            guard !pattern.isEmpty else { return false }
            return rule["match"] == "host" ? host == pattern || host.hasSuffix("." + pattern) : text.contains(pattern)
        }
        return rule.map { resolve($0["destination"]) ?? fallback } ?? fallback
    }

    /// Terminal tabs can be opened; when off, existing ones stay until closed.
    var terminalEnabled: Bool { self.get("terminalEnabled") != "false" }

    /// Web tabs made from now on run on Stitch instead of WebKit.
    var stitchWebTabs: Bool { self.get("stitchWebTabs") == "true" }

    /// Whether sites asking for `type` are refused without a prompt: the user's default for sites
    /// they have not answered. Camera and microphone share one default.
    func refusesPermissionRequests(_ type: String) -> Bool {
        let kind = ["camera", "microphone", "camera and microphone"].contains(type) ? "media" : type
        return get("permissionDefault.\(kind)") == "block"
    }

    /// Minutes of user inactivity before unlocked folders lock again.
    var folderAutoLockMinutes: Int { self.get("folderAutoLockMinutes").flatMap(Int.init) ?? 15 }

    var contentBlockerAllowlist: [String] {
        get {
            guard let json = get("contentBlockerAllowlist"),
                  let data = json.data(using: .utf8),
                  let list = try? JSONDecoder().decode([String].self, from: data) else { return [] }
            return list
        }
        set {
            let json = (try? String(data: JSONEncoder().encode(newValue), encoding: .utf8)) ?? "[]"
            set("contentBlockerAllowlist", value: json)
        }
    }

    static let hiddenElementsKey = "hiddenElements"

    /// The elements the user hid, as selectors by host without `www.`. A selector holding a brace could close its rule and add
    /// another, so none is kept.
    var hiddenElements: [String: [String]] {
        get {
            guard let data = get(Self.hiddenElementsKey)?.data(using: .utf8),
                  let table = try? JSONDecoder().decode([String: [String]].self, from: data) else { return [:] }
            return table.compactMapValues { selectors in
                let kept = selectors.filter { !$0.isEmpty && !$0.contains("{") && !$0.contains("}") }
                return kept.isEmpty ? nil : kept
            }
        }
        set {
            let data = (try? JSONSerialization.data(withJSONObject: newValue, options: .sortedKeys)) ?? Data("{}".utf8)
            set(Self.hiddenElementsKey, value: String(data: data, encoding: .utf8) ?? "{}")
        }
    }

    /// Domains whose requests are never blocked, whatever the page: the user's comma or space
    /// separated list, with entries that are not plain hostnames dropped.
    var blockerAllowlist: BlockerAllowlist {
        let domains = (get("contentBlockerAllowedDomains") ?? "")
            .lowercased()
            .split(whereSeparator: { $0 == "," || $0.isWhitespace })
            .filter { $0.allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "." || $0 == "-") } }
            .map(String.init)
        return BlockerAllowlist(sites: contentBlockerAllowlist, domains: domains)
    }

    /// WebKit feature-flag overrides for `about:config`: `featureKey -> enabled`. Only flags that
    /// differ from their WebKit default are stored, so the set stays minimal and adapts across updates.
    var featureFlagOverrides: [String: Bool] {
        get {
            guard let json = get("featureFlagOverrides"),
                  let data = json.data(using: .utf8),
                  let dict = try? JSONDecoder().decode([String: Bool].self, from: data) else { return [:] }
            return dict
        }
        set {
            let json = (try? String(data: JSONEncoder().encode(newValue), encoding: .utf8)) ?? "{}"
            set("featureFlagOverrides", value: json)
        }
    }
}

/// Where the store's thread reports a failed write: retained by the store for as long as that thread runs.
@MainActor
private final class WriteFailures {
    var handler: ((Error) -> Void)?
}
