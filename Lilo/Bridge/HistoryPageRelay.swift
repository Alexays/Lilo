import Foundation
import os

private let historyPageLogger = Logger(liloCategory: "history")

extension Notification.Name {
    /// A profile's history changed (visits written or removed); the object is the profile's UUID.
    static let historyChanged = Notification.Name("LiloHistoryChanged")
}

/// The window side of the History page and of the command bar's history results: their messages go to the profile's
/// lilo-core as they are, naming this window, and it answers with their events, the favicons the window lacks joined in.
/// While the page is open, this reloads it on changes.
@MainActor
final class HistoryPageRelay {

    static let actions: Set<String> = [
        "loadHistoryPage", "loadHistorySidebar", "deleteHistoryRows", "deleteHistorySite", "closeHistoryPage",
        "searchHistory", "getRecentHistory", "deleteHistoryEntry"
    ]

    /// Visits land about once a second while browsing: the open page reloads at most this often.
    private static let changeInterval: Duration = .seconds(3)

    private let profileContextProvider: () -> ProfileContext?
    private weak var bridgeRouter: BridgeRouter?
    /// Names this window's chrome to lilo-core, which sends it each favicon once.
    private let window: Int
    /// Changes reach the page only while it is open: nothing is read for a closed page.
    private var pageOpen = false
    /// Newest query wins: a search still in flight is cancelled, so its stale reply never lands over the newer one.
    private var search: Task<Void, Never>?
    private var changeThrottle: Task<Void, Never>?
    private var changeMissed = false
    nonisolated(unsafe) private var changeObserver: Any?

    init(profileContextProvider: @escaping () -> ProfileContext?, bridgeRouter: BridgeRouter, window: Int) {
        self.profileContextProvider = profileContextProvider
        self.bridgeRouter = bridgeRouter
        self.window = window
        unsafe changeObserver = NotificationCenter.default.addObserver(forName: .historyChanged, object: nil, queue: .main) { [weak self] note in
            let profileId = note.object as? UUID
            MainActor.assumeIsolated {
                guard let self, self.pageOpen, profileId == self.profileContextProvider()?.profileId else { return }
                self.reportChange()
            }
        }
    }

    deinit {
        if let changeObserver = unsafe changeObserver { NotificationCenter.default.removeObserver(changeObserver) }
    }

    func receive(_ action: String, _ message: Data) {
        if action == "closeHistoryPage" {
            pageOpen = false
            return
        }
        guard let core = profileContextProvider()?.history else {
            if action == "loadHistoryPage" { sendEmptyPage(for: message) }
            return
        }
        let window = window
        switch action {
        case "loadHistoryPage":
            pageOpen = true
            Task {
                // A failed read still answers, or the page would wait on it and never load more.
                guard let reply = await Self.run(core, message, window: window) else { return sendEmptyPage(for: message) }
                bridgeRouter?.send(json: reply)
            }

        case "searchHistory", "deleteHistoryEntry":
            search?.cancel()
            search = Task {
                let read = Task.detached(priority: .userInitiated) { () -> Data? in
                    // A superseded keystroke cancels its read, so a stale query never reaches the store.
                    guard !Task.isCancelled else { return nil }
                    core.flushPendingWrites()
                    return Self.read(core, message, window: window)
                }
                let reply = await withTaskCancellationHandler { await read.value } onCancel: { read.cancel() }
                guard !Task.isCancelled, let reply else { return }
                bridgeRouter?.send(json: reply)
            }

        case "loadHistorySidebar", "getRecentHistory":
            Task {
                guard let reply = await Self.run(core, message, window: window) else { return }
                bridgeRouter?.send(json: reply)
            }

        default:
            // A deletion shows at once: its reload skips the change interval and covers the changes held back. One that
            // removes no whole page has no change to report, so its reply has the page reload.
            changeThrottle?.cancel()
            changeThrottle = nil
            changeMissed = false
            Task {
                guard let reply = await Self.run(core, message, window: window), !reply.isEmpty else { return }
                bridgeRouter?.send(json: reply)
            }
        }
    }

    private nonisolated static func run(_ core: LiloCore, _ message: Data, window: Int) async -> Data? {
        await Task.detached(priority: .userInitiated) { read(core, message, window: window) }.value
    }

    private nonisolated static func read(_ core: LiloCore, _ message: Data, window: Int) -> Data? {
        do { return try core.handle(message, window: window) } catch {
            historyPageLogger.error("history read failed: \(error.localizedDescription, privacy: .public)")
            return nil
        }
    }

    /// Reports a change at once, then at most one more per interval for the changes that arrive meanwhile.
    private func reportChange() {
        guard changeThrottle == nil else {
            changeMissed = true
            return
        }
        bridgeRouter?.send(event: "historyChanged")
        changeThrottle = Task { [weak self] in
            do { try await Task.sleep(for: Self.changeInterval) } catch { return }
            guard let self else { return }
            self.changeThrottle = nil
            guard self.changeMissed else { return }
            self.changeMissed = false
            if self.pageOpen { self.reportChange() }
        }
    }

    private func sendEmptyPage(for message: Data) {
        let payload = (try? JSONSerialization.jsonObject(with: message) as? [String: Any])?["payload"] as? [String: Any]
        bridgeRouter?.send(event: "historyPage", data: ["requestId": payload?["requestId"] as? Int ?? 0, "rows": [], "favicons": [:]])
    }
}
