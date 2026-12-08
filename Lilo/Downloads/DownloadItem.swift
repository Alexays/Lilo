import Foundation

enum DownloadState: String, Codable {
    case inProgress, paused, complete, interrupted
}

/// The Chrome InterruptReason `DownloadItem.error` holds for a failure Lilo names itself; a system error keeps its
/// localized description. The chrome translates these codes, so they never change.
enum DownloadInterruptReason: String {
    case userCanceled = "USER_CANCELED"
    case serverFailed = "SERVER_FAILED"
    case serverBadContent = "SERVER_BAD_CONTENT"
    case serverUnauthorized = "SERVER_UNAUTHORIZED"
    case serverForbidden = "SERVER_FORBIDDEN"
    case serverNoRange = "SERVER_NO_RANGE"
    case fileFailed = "FILE_FAILED"
    case fileNoSpace = "FILE_NO_SPACE"
    case fileAccessDenied = "FILE_ACCESS_DENIED"
}

/// Names a download across profiles, whose databases each number their rows from 1.
struct DownloadKey: Hashable {
    let profileId: UUID?
    let id: Int64
}

struct DownloadItem: Codable {
    var id: Int64?
    var url: String
    var filename: String
    var destinationPath: String
    var bytesReceived: Int64
    var totalBytes: Int64       // -1 if unknown
    var state: DownloadState
    var error: String?
    var resumeData: Data?
    var startedAt: Date
    var endedAt: Date?
    var mimeType: String?
    var fileMissing: Bool
    var source: String = "wk"
    /// Set only by DownloadStore searches, which tell whether there is resume data in place of the
    /// blob; a fetch leaves it nil and `resumeData` itself answers.
    var hasResumeData: Bool?
    /// The profile whose store holds the row, which its events go to. Set by the store, never persisted.
    var profileId: UUID?

    var canResume: Bool { state == .paused || hasResumeData ?? (resumeData != nil) }
    var key: DownloadKey? { id.map { DownloadKey(profileId: profileId, id: $0) } }

    // resumeData intentionally excluded: it is a URLSession-internal blob
    // used only by URLSessionBackend for pause/resume and must not cross the JS bridge.
    var bridgeData: [String: Any] {
        var data: [String: Any] = [
            "id": id ?? 0,
            "url": url,
            "filename": filename,
            "bytesReceived": bytesReceived,
            "totalBytes": totalBytes,
            "state": state.rawValue,
            "fileMissing": fileMissing,
            "source": source,
            "startedAt": startedAt.timeIntervalSince1970
        ]
        if let error { data["error"] = error }
        if let endedAt { data["endedAt"] = endedAt.timeIntervalSince1970 }
        return data
    }
}
