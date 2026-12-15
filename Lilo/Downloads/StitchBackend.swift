import Foundation
import Stitch

/// Downloads of web tabs on Stitch: the session's network writes the file, and its progress comes with its profile's updates.
@MainActor
final class StitchBackend {
    var store: DownloadStore? {
        get { flight.store }
        set { flight.store = newValue }
    }
    var onUpdated: ((DownloadItem) -> Void)? {
        get { flight.onUpdated }
        set { flight.onUpdated = newValue }
    }
    private let flight = InFlightDownloads()
    /// Each download's session, which lives as long as it writes, and the engine's id for it.
    private var active: [Int64: (session: StitchSessionRef, download: UInt64, replacing: URL?)] = [:]

    /// Saves `download` of a page of `session` to `destination`, recording it as a download in progress; once done, it
    /// takes the place of the file `replacing`.
    @discardableResult
    func start(_ download: StitchHostedPage.Download, of session: StitchSessionRef, to destination: URL, replacing: URL? = nil) throws -> Int64 {
        var item = DownloadItem(
            id: nil, url: download.url, filename: destination.lastPathComponent, destinationPath: destination.path,
            bytesReceived: 0, totalBytes: download.size, state: .inProgress, startedAt: Date(), fileMissing: false
        )
        item.source = "stitch"
        try store?.insert(&item)
        guard let id = item.id else { throw CocoaError(.fileWriteUnknown) }
        unsafe session.saveDownload(download, to: destination.path) { [weak self] progress in unsafe self?.report(progress, for: id) }
        active[id] = (session, download.id, replacing)
        flight.begin(id, item)
        return id
    }

    /// A STITCH_EVENT_DOWNLOAD_PROGRESS of the download.
    private func report(_ progress: StitchEvent, for id: Int64) {
        switch unsafe progress.download_state {
        case UInt32(STITCH_DOWNLOAD_DONE), UInt32(STITCH_DOWNLOAD_FAILED):
            let replacing = active.removeValue(forKey: id)?.replacing
            let done = unsafe progress.download_state == UInt32(STITCH_DOWNLOAD_DONE)
            flight.settle(id) { item in
                if done {
                    if let replacing, (try? FileManager.default.replaceItemAt(replacing, withItemAt: URL(fileURLWithPath: item.destinationPath))) != nil {
                        (item.destinationPath, item.filename) = (replacing.path, replacing.lastPathComponent)
                    }
                    DownloadQuarantine.stamp(path: item.destinationPath, source: item.url)
                }
                item.bytesReceived = unsafe Int64(progress.received)
                if done { item.totalBytes = unsafe Int64(progress.received) }
                item.state = done ? .complete : .interrupted
                // A failed write is -2 (net::ERR_FAILED); any other code is the network's.
                if !done { item.error = unsafe (progress.error.code == -2 ? DownloadInterruptReason.fileFailed : .serverFailed).rawValue }
                item.endedAt = Date()
                return true
            }
        default:
            unsafe flight.tick(id, bytesReceived: Int64(progress.received), totalBytes: progress.total)
        }
    }

    func cancel(id: Int64) {
        guard let entry = active.removeValue(forKey: id) else { return }
        entry.session.cancelDownload(entry.download)
        flight.settle(id) { item in
            (item.state, item.error, item.endedAt) = (.interrupted, DownloadInterruptReason.userCanceled.rawValue, Date())
            item.fileMissing = true
            return true
        }
    }

    func isTracking(id: Int64) -> Bool { active[id] != nil }
}
