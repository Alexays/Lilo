import Foundation
import StitchC

/// Downloads of web tabs on Stitch: the session's network writes the file, and its progress comes with its pumps.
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
    private var active: [Int64: (session: StitchSessionRef, download: UInt64)] = [:]

    /// Saves `download` of a page of `session` to `destination`, recording it as a download in progress.
    func start(_ download: StitchHostedPage.Download, of session: StitchSessionRef, to destination: URL) throws {
        var item = DownloadItem(
            id: nil, url: download.url, filename: destination.lastPathComponent, destinationPath: destination.path,
            bytesReceived: 0, totalBytes: download.size, state: .inProgress, startedAt: Date(), fileMissing: false
        )
        item.source = "stitch"
        try store?.insert(&item)
        guard let id = item.id else { return session.cancelDownload(download.id) }
        do {
            try session.saveDownload(download.id, to: destination.path) { [weak self] progress in self?.report(progress, for: id) }
        } catch {
            session.cancelDownload(download.id)
            flight.begin(id, item)
            flight.settle(id) { item in
                (item.state, item.error, item.endedAt) = (.interrupted, DownloadInterruptReason.fileFailed.rawValue, Date())
                return true
            }
            return
        }
        active[id] = (session, download.id)
        flight.begin(id, item)
    }

    private func report(_ progress: StitchDownloadProgress, for id: Int64) {
        switch progress.state {
        case STITCH_DOWNLOAD_DONE, STITCH_DOWNLOAD_FAILED:
            active[id] = nil
            let done = progress.state == STITCH_DOWNLOAD_DONE
            flight.settle(id) { item in
                item.bytesReceived = Int64(progress.received)
                if done { item.totalBytes = Int64(progress.received) }
                item.state = done ? .complete : .interrupted
                // A failed write is -2 (net::ERR_FAILED); any other code is the network's.
                if !done { item.error = (progress.error == -2 ? DownloadInterruptReason.fileFailed : .serverFailed).rawValue }
                item.endedAt = Date()
                return true
            }
        default:
            flight.tick(id, bytesReceived: Int64(progress.received), totalBytes: progress.total)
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
