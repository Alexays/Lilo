import Foundation

/// A profile's installed extensions, kept in the app store under the profile's id: `extension <id>` the install,
/// `access <id>` what the user decided about it, so an install or update never rewrites that. Its `chrome.userScripts`
/// registrations are in the profile's own store.
final class ExtensionStorage: @unchecked Sendable {
    struct InstalledExtension: Sendable, Equatable {
        let id: String
        let name: String
        let version: String
        let path: String
        let isEnabled: Bool
    }

    private let profileId: UUID
    private let appStore: AppStore
    /// The profile's stores, which hold its `chrome.userScripts` registrations; without them they last for the session only.
    private let core: LiloCore?
    /// Held around each read and write back of an install, so two of them never lose one's change.
    private let lock = NSLock()

    init(profileId: UUID, store: AppStore, core: LiloCore? = nil) {
        self.profileId = profileId
        self.appStore = store
        self.core = core
    }

    private var owner: String { profileId.uuidString }

    private func installed() -> [String: [String: Any]] {
        appStore.state(owner).reduce(into: [:]) { installs, entry in
            guard entry.key.hasPrefix("extension "), let install = entry.value as? [String: Any] else { return }
            installs[String(entry.key.dropFirst("extension ".count))] = install
        }
    }

    private static func installedExtension(id: String, _ install: [String: Any]) -> InstalledExtension {
        InstalledExtension(id: id, name: install["name"] as? String ?? "", version: install["version"] as? String ?? "",
                           path: install["path"] as? String ?? "", isEnabled: install["enabled"] as? Bool ?? true)
    }

    // MARK: - CRUD Operations

    /// Store a new extension, or replace an installed one's version and path.
    func store(id: String, name: String, version: String, path: String, enabled: Bool) async throws {
        try lock.withLock {
            try appStore.setState(owner, "extension \(id)", [
                "name": name, "version": version, "path": path, "enabled": enabled, "installDate": Int64(Date().timeIntervalSince1970 * 1000)
            ])
        }
    }

    /// Load a specific extension by ID for the current profile.
    func load(id: String) async throws -> InstalledExtension? {
        installed()[id].map { Self.installedExtension(id: id, $0) }
    }

    /// Load all extensions for the current profile, by id.
    func loadAll() async throws -> [InstalledExtension] {
        installed().sorted { $0.key < $1.key }.map { Self.installedExtension(id: $0.key, $0.value) }
    }

    /// Delete an extension by ID from the current profile, with what the user decided about it and its user scripts.
    func delete(id: String) async throws {
        try lock.withLock {
            try appStore.setState(owner, "extension \(id)", nil)
            try appStore.setState(owner, "access \(id)", nil)
        }
        try core?.handle("userScripts.removeAll", ["owner": id])
    }

    /// Update the enabled flag for an extension.
    func setEnabled(id: String, enabled: Bool) async throws {
        try lock.withLock {
            guard var install = installed()[id] else { return }
            install["enabled"] = enabled
            try appStore.setState(owner, "extension \(id)", install)
        }
    }

    // MARK: - Access state

    /// What the user decided about one extension (access, shortcuts), kept in the `site_access` column
    /// next to the row rather than in the Codable record, so an install or update never rewrites it.
    struct AccessState: Codable, Equatable, Sendable {
        /// Hosts the extension is restricted to, empty for none; nil keeps every host its manifest asks for.
        var hosts: [String]?
        /// Optional permissions and match patterns granted at runtime through `permissions.request`.
        var optionalPermissions: [String] = []
        var optionalMatchPatterns: [String] = []
        /// Optional permissions WebKit grants no request for (Gap API ones, `nativeMessaging`), granted at
        /// Lilo's prompt (`PermissionsBridgeHandler`); nil stays out of the stored JSON.
        var gapPermissions: [String]?
        /// An update version whose added permissions the user declined, so it is not offered again.
        var declinedUpdateVersion: String?
        /// nil is "not allowed" / "no override", and stays out of the stored JSON.
        var allowsPrivateAccess: Bool?
        /// User-rebound command shortcuts by command id; a nil key removes the shortcut.
        var commandShortcuts: [String: CommandShortcut]?
        /// "Allow user scripts": `chrome.userScripts` works and its scripts run only with it, as in Chrome.
        var allowsUserScripts: Bool?
        /// "Allow access to file URLs": grants `STITCH_EXTENSION_FILE_ACCESS` when enabled.
        var allowsFileAccess: Bool?

        var isEmpty: Bool { self == AccessState() }
    }

    struct CommandShortcut: Codable, Equatable, Sendable {
        var key: String?
        /// `NSEvent.ModifierFlags` raw value.
        var modifiers: UInt
    }

    private struct LossyDecodable<Value: Decodable>: Decodable {
        let value: Value?
        init(from decoder: Decoder) { value = try? Value(from: decoder) }
    }

    private struct DynamicKey: CodingKey {
        var stringValue: String
        var intValue: Int? { nil }
        init?(stringValue: String) { self.stringValue = stringValue }
        init?(intValue: Int) { nil }
    }

    func loadAccessStates() async throws -> [String: AccessState] {
        let data = try appStore.handle("state.list", ["owner": owner, "prefix": "access "])
        let prefix = "\(owner) access "
        let decoded = (try? JSONDecoder().decode([String: LossyDecodable<AccessState>].self, from: data)) ?? [:]
        return decoded.reduce(into: [:]) { states, entry in
            guard entry.key.hasPrefix(prefix), let state = entry.value.value else { return }
            states[String(entry.key.dropFirst(prefix.count))] = state
        }
    }

    /// Kept only for an installed extension; an empty state is none.
    func setAccessState(id: String, _ state: AccessState) async throws {
        let json: String? = state.isEmpty ? nil : String(bytes: try JSONEncoder().encode(state), encoding: .utf8)
        try lock.withLock {
            guard installed()[id] != nil else { return }
            try appStore.setStateJSON(owner, "access \(id)", json)
        }
    }

    // MARK: - User scripts

    /// One `chrome.userScripts` registration, in Chrome's `RegisteredUserScript` shape. Every field but
    /// `id` is optional so an `update` can name only what changes; stored registrations are complete.
    struct UserScript: Codable, Equatable, Sendable {
        struct Source: Codable, Equatable, Sendable {
            var code: String?
            var file: String?
        }

        var id: String
        var matches: [String]?
        var excludeMatches: [String]?
        var includeGlobs: [String]?
        var excludeGlobs: [String]?
        var js: [Source]?
        var allFrames: Bool?
        var runAt: String?
        var world: String?
        var worldId: String?
    }

    /// A `chrome.userScripts.configureWorld` configuration; a nil `worldId` is the default world.
    struct UserScriptWorld: Codable, Equatable, Sendable {
        var worldId: String?
        var csp: String?
        var messaging: Bool?
    }

    /// Registration order is kept: each change rewrites the extension's list in order.
    func loadUserScripts(extensionId: String) async throws -> (scripts: [UserScript], worlds: [UserScriptWorld]) {
        guard let core else { return ([], []) }
        struct Envelope: Decodable {
            var scripts: [UserScript] = []
            var worlds: [UserScriptWorld] = []
            init() {}
            init(from decoder: Decoder) throws {
                let container = try decoder.container(keyedBy: DynamicKey.self)
                for key in container.allKeys {
                    if key.stringValue.hasSuffix(" scripts") {
                        scripts = (try? container.decode([UserScript].self, forKey: key)) ?? []
                    } else if key.stringValue.hasSuffix(" worlds") {
                        worlds = (try? container.decode([UserScriptWorld].self, forKey: key)) ?? []
                    }
                }
            }
        }
        let data = try core.handle("userScripts.list", ["owner": extensionId])
        let decoded = (try? JSONDecoder().decode(Envelope.self, from: data)) ?? Envelope()
        return (decoded.scripts, decoded.worlds)
    }

    /// Kept complete, Chrome's defaults filled in.
    func setUserScripts(_ scripts: [UserScript], extensionId: String) async throws {
        try setUserScriptList("scripts", scripts.map { script in
            var script = script
            script.matches = script.matches ?? []
            script.js = script.js ?? []
            script.allFrames = script.allFrames ?? false
            script.runAt = script.runAt ?? "document_idle"
            script.world = script.world ?? "USER_SCRIPT"
            script.worldId = script.worldId == "" ? nil : script.worldId
            return script
        }, extensionId: extensionId)
    }

    func setUserScriptWorlds(_ worlds: [UserScriptWorld], extensionId: String) async throws {
        try setUserScriptList("worlds", worlds.map { world in
            UserScriptWorld(worldId: world.worldId == "" ? nil : world.worldId, csp: world.csp, messaging: world.messaging ?? false)
        }, extensionId: extensionId)
    }

    private func setUserScriptList(_ key: String, _ list: some Encodable, extensionId: String) throws {
        let json = String(bytes: try JSONEncoder().encode(list), encoding: .utf8)
        try core?.handle("userScripts.set", ["owner": extensionId, "key": key, "value": json as Any])
    }
}
