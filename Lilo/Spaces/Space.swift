import Foundation

/// A Space groups tabs together within a Profile.
struct Space: Sendable, Identifiable, Equatable {
    let id: UUID
    var name: String
    var icon: String
    var color: String
    var profileId: UUID
    var isPrivate: Bool
    var sortOrder: Int
    /// Idle hours before a top-level unpinned tab is archived; 0 never archives.
    var archiveAfterHours = 12
    /// Where the chrome color comes from; `color` stays the base the other modes light or fall back to.
    var colorMode = Space.fixedColorMode
    /// What the chrome is made of: a solid fill, see-through glass, or grain over the color.
    var material = Space.solidMaterial
    var createdAt: Date
    var modifiedAt: Date

    init(
        id: UUID = UUID(), name: String = "New Space", icon: String = "🌐", color: String = "#5865f2",
        profileId: UUID, isPrivate: Bool = false, sortOrder: Int = 0
    ) {
        self.id = id; self.name = name; self.icon = icon; self.color = color
        self.profileId = profileId; self.isPrivate = isPrivate; self.sortOrder = sortOrder
        createdAt = Date(); modifiedAt = Date()
    }

    /// A row of the app store's spaces index; times in ms.
    init?(row: [String: Any]) {
        guard let id = (row["id"] as? String).flatMap(UUID.init(uuidString:)),
              let profileId = (row["profileId"] as? String).flatMap(UUID.init(uuidString:)) else { return nil }
        self.id = id
        self.profileId = profileId
        name = row["name"] as? String ?? ""
        icon = row["icon"] as? String ?? ""
        color = row["color"] as? String ?? ""
        isPrivate = row["isPrivate"] as? Bool ?? false
        sortOrder = row["sortOrder"] as? Int ?? 0
        archiveAfterHours = row["archiveAfterHours"] as? Int ?? 12
        colorMode = row["colorMode"] as? String ?? Space.fixedColorMode
        material = row["material"] as? String ?? Space.solidMaterial
        createdAt = Date(timeIntervalSince1970: (row["createdAt"] as? Double ?? 0) / 1000)
        modifiedAt = Date(timeIntervalSince1970: (row["modifiedAt"] as? Double ?? 0) / 1000)
    }

    /// The id its tabs' data store goes by: its profile's, or its own for a private space.
    var dataStoreId: UUID { isPrivate ? id : profileId }

    static let fixedColorMode = "fixed"
    static let colorModes: Set<String> = [fixedColorMode, "time", "page", "wallpaper"]
    static let solidMaterial = "solid"
    static let materials: Set<String> = [solidMaterial, "glass", "grain"]

    /// The space as lilo-core keeps it, `spaces.put`'s payload; times in ms.
    var coreProps: [String: Any] {
        [
            "id": id.uuidString, "name": name, "icon": icon, "color": color, "colorMode": colorMode, "material": material,
            "isPrivate": isPrivate, "sortOrder": sortOrder, "archiveAfterHours": archiveAfterHours,
            "createdAt": Int64(createdAt.timeIntervalSince1970 * 1000), "modifiedAt": Int64(modifiedAt.timeIntervalSince1970 * 1000)
        ]
    }

    /// Serializable dictionary for bridge communication.
    var bridgeData: [String: Any] {
        [
            "id": id.uuidString,
            "name": name,
            "icon": icon,
            "color": color,
            "profileId": profileId.uuidString,
            "isPrivate": isPrivate,
            "sortOrder": sortOrder,
            "archiveAfterHours": archiveAfterHours,
            "colorMode": colorMode,
            "material": material
        ]
    }
}
