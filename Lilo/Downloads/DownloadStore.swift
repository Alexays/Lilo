import Foundation

/// A download list of the profile's lilo-core: the profile's own, or a private space's, kept in memory until its last row
/// goes so no record of it reaches the disk. Opening the core interrupts the downloads its last run left in flight.
@MainActor
final class DownloadStore {
    let core: LiloCore
    /// The profile whose list this is, or the private space whose memory list this is, stamped on the items it inserts and
    /// fetches.
    let profileId: UUID?
    private let partition: String?

    init(core: LiloCore, profileId: UUID? = nil, privateSpace: UUID? = nil) {
        self.core = core
        self.profileId = privateSpace ?? profileId
        partition = privateSpace?.uuidString
    }

    nonisolated private static let encoder = {
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .secondsSince1970
        return encoder
    }()

    nonisolated private static let decoder = {
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .secondsSince1970
        return decoder
    }()

    @discardableResult
    nonisolated private func call(_ action: String, _ payload: [String: Any] = [:], item: DownloadItem? = nil) throws -> Data {
        var payload = payload
        payload["partition"] = partition
        if let item { payload["item"] = try JSONSerialization.jsonObject(with: Self.encoder.encode(item)) }
        return try core.handle(action, payload)
    }

    func insert(_ item: inout DownloadItem) throws {
        item.profileId = profileId
        let reply = try call("downloads.insert", item: item)
        item.id = String(bytes: reply, encoding: .utf8).flatMap { Int64($0) }
    }

    func update(_ item: DownloadItem) throws {
        try call("downloads.update", item: item)
    }

    /// The item with its resume data.
    func fetch(id: Int64) throws -> DownloadItem? {
        var item = try Self.decoder.decode(DownloadItem?.self, from: call("downloads.get", ["id": id]))
        item?.profileId = profileId
        return item
    }

    func fetchAll(limit: Int = 500) throws -> [DownloadItem] {
        try search(limit: limit)
    }

    func delete(id: Int64) throws {
        try call("downloads.delete", ["id": id])
    }

    /// Search with Chrome's DownloadQuery filters: any of `states`, every `query` term in the url or the destination path
    /// (a "-term" in neither), any case, the exact `url` and destination path `filename`, and `id`. Returns items
    /// newest-first, limited to `limit`, with only whether they have resume data. Safe off the main actor.
    nonisolated func search(states: [DownloadState] = [], query: [String] = [],
                            url: String? = nil, filename: String? = nil,
                            id: Int64? = nil, limit: Int = 1000) throws -> [DownloadItem] {
        var payload: [String: Any] = ["states": states.map(\.rawValue), "query": query, "limit": limit]
        payload["url"] = url
        payload["filename"] = filename
        payload["id"] = id
        return try Self.decoder.decode([DownloadItem].self, from: call("downloads.search", payload))
    }

    func markFileMissing(id: Int64) throws {
        try call("downloads.fileMissing", ["id": id])
    }
}
