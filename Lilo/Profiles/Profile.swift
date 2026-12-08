import Foundation

/// A Profile provides full session isolation: separate cookies, cache, storage, and database.
struct Profile: Sendable, Identifiable {
    /// The Space color presets (SpaceEditor.svelte): profile avatars take the same pastels.
    static let palette = [
        "#92a8ff", "#b39df4", "#f1a7a5", "#f4bb8c", "#e8d98f", "#9bd3b4",
        "#8fd5cf", "#9ac7eb", "#c3a5ea", "#f0a8c8", "#a7bcc7", "#c8ab98"
    ]

    let id: UUID
    var name: String
    var isDefault: Bool
    var color: String
    var createdAt = Date()
    var modifiedAt = Date()

    init(id: UUID = UUID(), name: String = "Default", isDefault: Bool = false, color: String = Profile.palette[0]) {
        self.id = id
        self.name = name
        self.isDefault = isDefault
        self.color = color
    }

    var bridgeData: [String: Any] {
        ["id": id.uuidString, "name": name, "isDefault": isDefault, "color": color]
    }
}

// MARK: - App state

extension Profile {
    /// A profile as the app store keeps it under `profile`, its id the key; dates in ms.
    init?(id: String, state: Any) {
        guard let id = UUID(uuidString: id), let state = state as? [String: Any] else { return nil }
        self.init(id: id, name: state["name"] as? String ?? "Default", isDefault: state["isDefault"] as? Bool ?? false,
                  color: state["color"] as? String ?? Profile.palette[0])
        createdAt = Date(timeIntervalSince1970: (state["createdAt"] as? Double ?? 0) / 1000)
        modifiedAt = Date(timeIntervalSince1970: (state["modifiedAt"] as? Double ?? 0) / 1000)
    }

    var state: [String: Any] {
        ["name": name, "isDefault": isDefault, "color": color,
         "createdAt": Int64(createdAt.timeIntervalSince1970 * 1000), "modifiedAt": Int64(modifiedAt.timeIntervalSince1970 * 1000)]
    }

    /// Every profile the app store keeps, oldest first.
    static func all(in store: AppStore) -> [Profile] {
        store.state("profile").compactMap { Profile(id: $0.key, state: $0.value) }
            .sorted { ($0.createdAt, $0.id.uuidString) < ($1.createdAt, $1.id.uuidString) }
    }
}
