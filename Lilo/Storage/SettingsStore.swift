import Foundation
import LiloCore

/// Key-value settings, kept by lilo-core in the app support directory: a read copies the value out under the
/// store's lock (accessors sit on hot paths: per-navigation and per-tab-activation); a write returns at once and
/// reaches the disk on lilo-core's log writer thread, whose failures the chrome shows.
@MainActor
@safe final class SettingsStore {
    /// Nil once closed at quit: reads then serve defaults and writes go nowhere.
    private var settings: OpaquePointer?
    /// Raw handle for lilo-core's direct chrome command drain; valid only while open on the main actor.
    var rawHandle: OpaquePointer? { unsafe settings }
    /// Set when the stored settings could not be read: every accessor then serves defaults for the session, and
    /// the caller must surface the degradation instead of letting it pass as a fresh install.
    private(set) var initialLoadError: Error?
    /// Opens the settings kept in `directory`.
    init(directory: URL) {
        var settings = unsafe Self.open(directory, error: &initialLoadError)
        if unsafe settings == nil {
            let scratch = FileManager.default.temporaryDirectory.appending(path: "lilo-settings-\(UUID().uuidString)")
            try? FileManager.default.createDirectory(at: scratch, withIntermediateDirectories: true)
            var unread: Error?
            unsafe settings = unsafe Self.open(scratch, error: &unread)
        }
        unsafe self.settings = unsafe settings
        if let settings = unsafe settings, let data = try? JSONEncoder().encode(Self.defaults) {
            unsafe data.withUnsafeBytes { bytes in
                unsafe lilo_settings_set_defaults(settings, bytes.baseAddress?.assumingMemoryBound(to: UInt8.self), bytes.count)
            }
        }
        // Settings of the WebKit tab engine: no reader is left.
        for key in ["stitchWebTabs", "stitchWebKitSites"] { remove(key) }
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

    private static func open(_ directory: URL, error: inout Error?) -> OpaquePointer? {
        var code: Int32 = 0
        var path = directory.path(percentEncoded: false)
        let settings = unsafe path.withUTF8 { path in
            unsafe lilo_settings_open(path.baseAddress, path.count, &code)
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

    /// Keeps the Stitch profile `profile` in step with the settings: its languages, fonts and site policies.
    func configure(session profile: UInt64, languages: [String]) {
        guard let settings = unsafe settings else { return }
        var languages = languages.joined(separator: "\n")
        unsafe languages.withUTF8 { unsafe lilo_session_configure(settings, profile, $0.baseAddress, $0.count) }
    }

    /// The user went past `error` on the certificate of SHA-256 `leaf` of `host` in the Stitch profile `profile`.
    func allowCertificate(session profile: UInt64, host: String, error: Int32, leaf: [UInt8]) {
        guard let settings = unsafe settings, leaf.count == 32 else { return }
        var host = host
        unsafe host.withUTF8 { host in
            unsafe leaf.withUnsafeBufferPointer { leaf in
                unsafe lilo_session_allow_certificate(settings, profile, host.baseAddress, host.count, error, leaf.baseAddress)
            }
        }
    }

    private func allSettingsJSON() -> Data {
        guard let settings = unsafe settings else { return Data("{}".utf8) }
        var capacity = 4096
        while true {
            var length = 0
            let json = unsafe [UInt8](unsafeUninitializedCapacity: capacity) { buffer, count in
                length = unsafe lilo_settings_all(settings, buffer.baseAddress, capacity)
                count = length <= capacity ? length : 0
            }
            if length <= capacity { return Data(json) }
            capacity = length
        }
    }

    /// `{"event":"settingsLoaded","settings":{...}}` directly from lilo-core, with unset defaults spliced in.
    func settingsLoadedJSON() -> Data {
        guard let settings = unsafe settings else {
            let body = (try? JSONEncoder().encode(Self.defaults)) ?? Data("{}".utf8)
            return Data(#"{"event":"settingsLoaded","settings":"#.utf8) + body + Data("}".utf8)
        }
        var reply = unsafe LiloBytes(start: nil, length: 0)
        unsafe lilo_settings_loaded_json(settings, &reply)
        guard let start = unsafe reply.start, unsafe reply.length > 0 else {
            return Data(#"{"event":"settingsLoaded","settings":{}}"#.utf8)
        }
        return unsafe Data(bytesNoCopy: start, count: unsafe reply.length, deallocator: .custom { start, length in
            unsafe lilo_core_free(LiloBytes(start: start.assumingMemoryBound(to: UInt8.self), length: length))
        })
    }

    func allSettings() -> [String: String] {
        let stored = (try? JSONDecoder().decode([String: String].self, from: allSettingsJSON())) ?? [:]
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
}
