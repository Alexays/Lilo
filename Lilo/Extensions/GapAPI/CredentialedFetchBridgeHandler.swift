import Foundation
import Stitch

/// An extension's `fetch` with `credentials: "include"` to a host it may access, sent as the profile's own request with
/// every cookie of the profile for that URL as Chrome sends them. WebKit treats an extension origin as another site, so it
/// leaves out `SameSite=Lax` and `Strict` cookies (WEBKIT-GAPS.md, gap 81): signed-in sessions (ChatGPT's) read as signed
/// out. Answers nil for a request WebKit sends as Chrome does, which the page then sends itself. The call answers with the
/// response's head; its body follows as `fetch.onBody` events to the calling context.
@MainActor
final class CredentialedFetchBridgeHandler: NSObject, GapHandler {
    let gapActions: Set<String> = ["fetch.credentialed", "fetch.read", "fetch.cancel"]

    private struct Request {
        let id: String
        let extensionId: String
        weak var registry: ProfileExtensionRegistry?
        /// The context reading the response: nil for the worker, else its page's channel.
        let channel: Int?
        /// Held to the request's end, which a session's teardown would not report.
        let session: StitchSessionRef
        /// Takes the body, the response held while the context leaves 1 MiB unread; credentialed-fetch.ts reports what it read.
        let sink: StitchFetchSink
        var cancel: () -> Void = {}
        var head: CheckedContinuation<Any?, Never>?
        /// The body's end: the sink's last call and the download's last progress, which the engine does not order.
        var bodyEnded = false
        var failed: Bool?
    }

    /// The session of a profile's own requests, nil when there is none.
    private let sessionProvider: (UUID) -> StitchSessionRef?

    /// Each request under way by its profile, extension and request id, which an abort cancels, as Chrome stops the request.
    private var running: [String: Request] = [:]

    nonisolated(unsafe) private var observers: [Any] = []

    init(sessionProvider: @escaping (UUID) -> StitchSessionRef?) {
        self.sessionProvider = sessionProvider
        super.init()
        // A request outlives neither the page or worker reading it nor its extension. A worker's notification names no channel.
        for name in [Notification.Name.extensionPageChannelDidClose, .extensionWorkerDidStop, .extensionDidUnload] {
            unsafe observers.append(NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] note in
                guard let extensionId = note.userInfo?["extensionId"] as? String else { return }
                let channel = note.userInfo?["channel"] as? Int
                // A registry for an unload, its GapEvents for a page or worker.
                let sender = (note.object as AnyObject?).map(ObjectIdentifier.init)
                MainActor.assumeIsolated {
                    guard let self else { return }
                    for (key, request) in self.running where request.extensionId == extensionId
                        && (name == .extensionDidUnload ? request.registry.map(ObjectIdentifier.init) == sender
                            : request.channel == channel && request.registry.map { ObjectIdentifier($0.gapEvents) } == sender) {
                        self.stop(key)
                    }
                }
            })
        }
    }

    deinit {
        unsafe observers.forEach { NotificationCenter.default.removeObserver($0) }
    }

    func handle(_ call: GapCall) async -> Any? {
        guard let id = call.string("requestId") else { return nil }
        let key = "\(ObjectIdentifier(call.registry).hashValue)\u{1f}\(call.extensionId)\u{1f}\(id)"
        switch call.action {
        case "fetch.cancel": stop(key)
        case "fetch.read":
            guard let request = running[key], let full = request.sink.read(call.int("bytes") ?? 0) else { break }
            _ = stitch_profile_fetch_resume(request.session.handle, full)
        default: return await send(call, id: id, key: key)
        }
        return nil
    }

    private func stop(_ key: String) {
        guard let request = running.removeValue(forKey: key) else { return }
        request.cancel()
        request.head?.resume(returning: BridgeError("Failed to fetch"))
    }

    private func send(_ call: GapCall, id: String, key: String) async -> Any? {
        let headers = (call.payload["headers"] as? [[String]] ?? []).filter { $0.count == 2 }
        // The engine's header text is lines: no field may add one.
        guard let context = call.context, running[key] == nil,
              !headers.joined().contains(where: { $0.contains("\r") || $0.contains("\n") || $0.contains("\0") }),
              !headers.contains(where: { $0[0].contains(":") }),
              let url = call.string("url").flatMap(URL.init(string:)), ["http", "https"].contains(url.scheme?.lowercased() ?? ""),
              context.hasAccess(to: url), let session = sessionProvider(call.registry.profileId) else { return nil }
        // Stitch takes no extension proxy: while one applies, WebKit sends the request through it, without the Lax cookies.
        guard call.registry.controller.configuration.defaultWebsiteDataStore?.proxyConfigurations.isEmpty != false else { return nil }
        let redirect = call.string("redirect") == "error" ? STITCH_FETCH_REDIRECT_ERROR : STITCH_FETCH_REDIRECT_FOLLOW
        // The engine's patterns are http and https ones.
        let hosts = context.currentPermissionMatchPatterns.map(\.string)
            .filter { $0 == "<all_urls>" || ["*://", "http://", "https://"].contains(where: $0.hasPrefix) }.joined(separator: "\n")
        var request = URLRequest(url: url)
        request.httpMethod = call.string("method") ?? "GET"
        request.httpBody = call.string("body").flatMap { Data(base64Encoded: $0) }
        for header in headers { request.addValue(header[1], forHTTPHeaderField: header[0]) }
        let sink = StitchFetchSink { [weak self] sink, bytes in self?.take(bytes, key: key, from: sink) }
        running[key] = Request(
            id: id, extensionId: call.extensionId, registry: call.registry, channel: call.int("pageChannel"), session: session, sink: sink)
        return await withCheckedContinuation { head in
            running[key]?.head = head
            // As Chrome, first-party at each host the extension may access, CORS-checked once it leaves them: the extension is
            // the top level, so a hop elsewhere is cross-site. The response may come within fetch, which must not run inside an
            // access to `running`.
            let cancel = session.fetch(
                request, origin: "chrome-extension://\(call.extensionId)", redirect: redirect, hosts: hosts, sink: sink,
                response: { [weak self] download, head in
                    guard let self, let waiting = running[key]?.head else {
                        download?.request.answer(.deny)
                        return
                    }
                    running[key]?.head = nil
                    // A new JSON value, read only by the call resumed on this same actor.
                    nonisolated(unsafe) let value = answer(download, head: head, key: key, requested: url, session: session)
                    unsafe waiting.resume(returning: value)
                }
            )
            running[key]?.cancel = cancel
        }
    }

    /// Answers request `key`'s response at once, before any later event of its download.
    private func answer(_ download: StitchHostedPage.Download?, head: String, key: String, requested: URL, session: StitchSessionRef) -> Any? {
        // Failed before its response, a failed CORS check included: the page sends no second request, as fetch rejects.
        guard let download else {
            running[key] = nil
            return BridgeError("Failed to fetch")
        }
        let lines = head.split(separator: "\r\n")
        let status = Int(lines.first ?? "") ?? 0
        // A response's URL has no fragment.
        let url = String(download.url.prefix { $0 != "#" })
        unsafe session.saveDownload(download, to: "") { [weak self] event in
            let state = unsafe event.download_state
            guard state == UInt32(STITCH_DOWNLOAD_DONE) || state == UInt32(STITCH_DOWNLOAD_FAILED) else { return }
            self?.running[key]?.failed = state == UInt32(STITCH_DOWNLOAD_FAILED)
            self?.endIfOver(key)
        }
        return [
            "status": status,
            "headers": lines.dropFirst().compactMap { line -> [String]? in
                guard let colon = line.firstIndex(of: ":") else { return nil }
                return [String(line[..<colon]), line[line.index(after: colon)...].trimmingCharacters(in: .whitespaces)]
            },
            "url": url,
            "redirected": url != String(requested.absoluteString.prefix { $0 != "#" })
        ] as [String: Any]
    }

    /// A piece of request `key`'s body, or its end for nil, unless `sink` is a stopped request's.
    private func take(_ bytes: Data?, key: String, from sink: StitchFetchSink) {
        guard let request = running[key], request.sink === sink else { return }
        guard let bytes else {
            running[key]?.bodyEnded = true
            return endIfOver(key)
        }
        request.registry?.gapEvents.emit(
            "fetch", "onBody", args: [["requestId": request.id, "chunk": bytes.base64EncodedString()]],
            to: request.extensionId, contexts: [request.channel], wakes: false
        )
    }

    private func endIfOver(_ key: String) {
        guard let request = running[key], request.bodyEnded, let failed = request.failed else { return }
        running[key] = nil
        end(request, failed: failed)
    }

    private func end(_ request: Request, failed: Bool) {
        request.registry?.gapEvents.emit(
            "fetch", "onBody", args: [["requestId": request.id, "failed": failed]],
            to: request.extensionId, contexts: [request.channel], wakes: false
        )
    }
}
