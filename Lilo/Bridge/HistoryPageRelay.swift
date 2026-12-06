import Foundation
import os

private let historyPageLogger = Logger(liloCategory: "history")

extension Notification.Name {
    /// A profile's history changed (visits written or removed); the object is the profile's UUID.
    static let historyChanged = Notification.Name("LiloHistoryChanged")
}

/// The History page's window side: its messages go untouched to the profile's lilo-core, which answers with the page's
/// events; this adds the favicons the window has not sent yet, and while the page is open reloads it on changes.
@MainActor
final class HistoryPageRelay {

    static let actions: Set<String> = ["loadHistoryPage", "loadHistorySidebar", "deleteHistoryRows", "deleteHistorySite", "closeHistoryPage"]

    /// Visits land about once a second while browsing: the open page reloads at most this often.
    private static let changeInterval: Duration = .seconds(3)

    private let profileContextProvider: () -> ProfileContext?
    private weak var bridgeRouter: BridgeRouter?
    /// Changes reach the page only while it is open: nothing is read for a closed page.
    private var pageOpen = false
    /// Favicons the page already holds, by site, so each one crosses the bridge once per window.
    var sentFaviconHosts: Set<String> = []
    private var changeThrottle: Task<Void, Never>?
    private var changeMissed = false
    nonisolated(unsafe) private var changeObserver: Any?

    init(profileContextProvider: @escaping () -> ProfileContext?, bridgeRouter: BridgeRouter) {
        self.profileContextProvider = profileContextProvider
        self.bridgeRouter = bridgeRouter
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
        guard let context = profileContextProvider() else {
            if action == "loadHistoryPage" { sendEmptyPage(for: message) }
            return
        }
        let core = context.history
        switch action {
        case "loadHistoryPage":
            pageOpen = true
            let favicons = context.favicons
            let sent = sentFaviconHosts
            Task {
                let reply = await Task.detached(priority: .userInitiated) { () -> (Data, [String: String])? in
                    do {
                        let reply = try core.handle(message)
                        guard let end = reply.firstIndex(of: 0) else { return (reply, [:]) }
                        // Favicons are keyed by the page's own host; the chrome looks them up by site.
                        var siteByHost: [String: String] = [:]
                        for line in reply[(end + 1)...].split(separator: UInt8(ascii: "\n")) {
                            let fields = line.split(separator: UInt8(ascii: "\t"), maxSplits: 1)
                            guard fields.count == 2, let site = String(bytes: fields[0], encoding: .utf8), !sent.contains(site),
                                  let host = String(bytes: fields[1], encoding: .utf8).flatMap(URL.init(string:))?.faviconKey else { continue }
                            siteByHost[host] = site
                        }
                        let icons = Dictionary(try favicons.entries(forHosts: Set(siteByHost.keys)).compactMap { entry in
                            siteByHost[entry.host].map { ($0, entry.dataURL) }
                        }, uniquingKeysWith: { first, _ in first })
                        var page = reply[..<end]
                        // The reply ends with an empty "favicons":{}}.
                        if !icons.isEmpty, let json = try? JSONSerialization.data(withJSONObject: icons) {
                            page = page.dropLast(3) + json + Data("}".utf8)
                        }
                        return (Data(page), icons)
                    } catch {
                        historyPageLogger.error("history page read failed: \(error.localizedDescription, privacy: .public)")
                        return nil
                    }
                }.value
                // A failed read still answers, or the page would wait on it and never load more.
                guard let (page, icons) = reply else { return sendEmptyPage(for: message) }
                sentFaviconHosts.formUnion(icons.keys)
                bridgeRouter?.send(json: page)
            }

        case "loadHistorySidebar":
            Task {
                guard let reply = await Self.run(core, message) else { return }
                bridgeRouter?.send(json: reply)
            }

        default:
            // A deletion shows at once: its reload skips the change interval and covers the changes held back. One that
            // removes no whole page has no change to report, so its reply has the page reload.
            changeThrottle?.cancel()
            changeThrottle = nil
            changeMissed = false
            Task {
                guard let reply = await Self.run(core, message), !reply.isEmpty else { return }
                bridgeRouter?.send(json: reply)
            }
        }
    }

    private nonisolated static func run(_ core: LiloCore, _ message: Data) async -> Data? {
        await Task.detached(priority: .userInitiated) {
            do { return try core.handle(message) } catch {
                historyPageLogger.error("history page failed: \(error.localizedDescription, privacy: .public)")
                return nil
            }
        }.value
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
