import Foundation

/// Every profile's spaces, globally ordered, each linked to exactly one profile. The app store keeps them: every change is
/// one of its actions, and `spaces` is what its replies say, never changed here otherwise.
@MainActor
final class SpaceManager {
    private let store: AppStore

    /// All spaces across every profile: the persistent ones by sortOrder, then the private ones.
    private(set) var spaces: [Space] = []

    /// The currently active space ID.
    var activeSpaceId: UUID?

    weak var delegate: BrowserContext?

    init(store: AppStore) {
        self.store = store
    }

    /// Call once on startup with the store's spaces.
    func loadSpaces(_ loadedSpaces: [Space]) {
        spaces = loadedSpaces
    }

    func space(with id: UUID?) -> Space? {
        guard let id else { return nil }
        return spaces.first { $0.id == id }
    }

    func spaces(for profileId: UUID) -> [Space] {
        spaces.filter { $0.profileId == profileId }
    }

    func hasSpaces(for profileId: UUID) -> Bool {
        spaces.contains { $0.profileId == profileId }
    }

    @discardableResult
    func createHomeSpace(for profileId: UUID) throws -> Space {
        let name = "Home".localized
        // The English name too: the space may predate a language change.
        if let existing = spaces.first(where: { !$0.isPrivate && $0.profileId == profileId && ($0.name == name || $0.name == "Home") }) {
            return existing
        }
        return try createSpace(name: name, icon: "🏠", profileId: profileId)
    }

    @discardableResult
    func createSpace(
        name: String = "New Space",
        icon: String = "🌐",
        color: String = "#5865f2",
        colorMode: String = Space.fixedColorMode,
        material: String = Space.solidMaterial,
        profileId: UUID,
        isPrivate: Bool = false
    ) throws -> Space {
        let payload: [String: Any] = [
            "name": name, "icon": icon, "color": color, "colorMode": colorMode, "material": material, "isPrivate": isPrivate
        ]
        return try createSpace(JSONSerialization.data(withJSONObject: ["action": "createSpace", "payload": payload]), profileId: profileId)
    }

    /// Runs `createSpace` as the chrome posted it, in `profileId`.
    @discardableResult
    func createSpace(_ message: Data, profileId: UUID) throws -> Space {
        let id = UUID()
        try store.handle(message, fields: #""id":"\#(id.uuidString)","profileId":"\#(profileId.uuidString)","#)
        try reload()
        guard let space = space(with: id) else { throw LiloCoreError(errorDescription: "space not created") }
        delegate?.spaceManager(self, didCreateSpace: space)
        if activeSpaceId == nil { activateSpace(id: space.id) }
        return space
    }

    func deleteSpace(id: UUID) throws {
        try deleteSpace(JSONSerialization.data(withJSONObject: ["action": "deleteSpace", "payload": ["id": id.uuidString]]))
    }

    /// Runs `deleteSpace` as the chrome posted it.
    func deleteSpace(_ message: Data) throws {
        guard let space = (try JSONSerialization.jsonObject(with: store.handle(message), options: .fragmentsAllowed) as? [String: Any])
            .flatMap(Space.init(row:)), let index = spaces.firstIndex(where: { $0.id == space.id }) else { return }
        try reload()
        let replacementIndex = index < spaces.count ? index : max(0, index - 1)
        let replacementSpaceId: UUID? = activeSpaceId == space.id && spaces.indices.contains(replacementIndex) ? spaces[replacementIndex].id : nil
        if activeSpaceId == space.id { activeSpaceId = replacementSpaceId }
        delegate?.spaceManager(self, didDeleteSpace: space)
        if let replacementSpaceId {
            delegate?.spaceManager(self, didActivateSpace: replacementSpaceId)
        }
    }

    /// Sets the fields `mutate` changed, but the profile: see `setProfile`.
    func updateSpace(id: UUID, mutate: (inout Space) -> Void) throws {
        guard var space = space(with: id) else { return }
        mutate(&space)
        let payload: [String: Any] = [
            "id": id.uuidString, "name": space.name, "icon": space.icon, "color": space.color,
            "archiveAfterHours": space.archiveAfterHours, "colorMode": space.colorMode, "material": space.material
        ]
        try updateSpace(JSONSerialization.data(withJSONObject: ["action": "updateSpace", "payload": payload]))
    }

    /// Runs `updateSpace` as the chrome posted it.
    func updateSpace(_ message: Data) throws {
        try replace(store.handle(message))
    }

    /// Moves the space to `profileId`, where its sidebar moved first.
    func setProfile(id: UUID, profileId: UUID) throws {
        try replace(store.handle("spaces.setProfile", ["id": id.uuidString, "profileId": profileId.uuidString]))
    }

    private func replace(_ reply: Data) throws {
        guard let space = (try JSONSerialization.jsonObject(with: reply, options: .fragmentsAllowed) as? [String: Any])
            .flatMap(Space.init(row:)), let index = spaces.firstIndex(where: { $0.id == space.id }) else { return }
        spaces[index] = space
        delegate?.spaceManager(self, didUpdateSpace: space)
    }

    func activateSpace(id: UUID) {
        guard space(with: id) != nil else { return }
        activeSpaceId = id; delegate?.spaceManager(self, didActivateSpace: id)
    }

    func moveSpace(id: UUID, toIndex: Int) throws {
        try moveSpace(JSONSerialization.data(withJSONObject: ["action": "moveSpace", "payload": ["id": id.uuidString, "toIndex": toIndex]]))
    }

    /// Runs `moveSpace` as the chrome posted it; a private space keeps its place.
    func moveSpace(_ message: Data) throws {
        let moved = try (JSONSerialization.jsonObject(with: store.handle(message)) as? [[String: Any]] ?? []).compactMap(Space.init(row:))
        guard moved.map(\.id) != spaces.map(\.id) else { return }
        spaces = moved
        StartupMetrics.trace("space-dnd", "stage=managerMoveSpaceDone after=\(StartupMetrics.spaceOrderDescription(spaces))")
        delegate?.spaceManager(self, didReorderSpaces: spaces)
    }

    /// Refreshes Swift's cached `[Space]` after a direct Rust `SpacesPlugin` mutation (no chrome re-broadcast).
    func reloadFromStore() throws {
        try reload()
    }

    private func reload() throws {
        spaces = try store.spaces()
    }
}
