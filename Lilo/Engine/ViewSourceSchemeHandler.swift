import WebKit

/// Serves `view-source:<url>`: renders the raw markup the tab already loaded when it was handed over,
/// else re-fetches the page with the tab's cookies.
@MainActor
final class ViewSourceSchemeHandler: NSObject, WKURLSchemeHandler {
    nonisolated static let scheme = "view-source"

    private var running: [ObjectIdentifier: Task<Void, Never>] = [:]
    /// The markup of the page whose source is about to open, used once.
    private var handedOver: (url: URL, data: Data)?

    func handOver(_ data: Data, of url: URL) {
        handedOver = (url, data)
    }

    nonisolated func webView(_ webView: WKWebView, start urlSchemeTask: any WKURLSchemeTask) {
        nonisolated(unsafe) let urlSchemeTask = urlSchemeTask
        MainActor.assumeIsolated { unsafe start(urlSchemeTask, in: webView) }
    }

    // Stop arrives on the main thread before any later answer, so cancelling here guarantees a
    // stopped task is never answered (WKURLSchemeTask raises on that).
    nonisolated func webView(_ webView: WKWebView, stop urlSchemeTask: any WKURLSchemeTask) {
        nonisolated(unsafe) let urlSchemeTask = urlSchemeTask
        MainActor.assumeIsolated { unsafe running.removeValue(forKey: ObjectIdentifier(urlSchemeTask))?.cancel() }
    }

    private func start(_ task: any WKURLSchemeTask, in webView: WKWebView) {
        let key = ObjectIdentifier(task)
        // Top-level documents only: the fetch carries the user's cookies, so a page must not be able
        // to frame or fetch it.
        guard let url = task.request.url, task.request.mainDocumentURL == url,
              let target = URL(string: String(url.absoluteString.dropFirst(Self.scheme.count + 1))),
              target.scheme == "http" || target.scheme == "https" else {
            respond(to: task, url: task.request.url, html: Self.page(title: "view-source", body: "Unsupported URL"))
            return
        }
        if let handedOver, handedOver.url == target {
            self.handedOver = nil
            respond(to: task, url: url, html: Self.page(title: url.absoluteString, body: Self.decode(handedOver.data, encodingName: nil)))
            return
        }
        // The cookies are the profile's, which its running Stitch session holds; a private space's are not reached.
        let store = webView.configuration.websiteDataStore
        let profile = store.isPersistent ? "persistent:\(store.identifier?.uuidString ?? "default")" : nil
        let session = StitchSessionRef.live.first { $0.identifier == profile }
        // The user agent the page itself was sent: `customUserAgent` is empty unless a site overrides it.
        let userAgent = webView.responds(to: NSSelectorFromString("_userAgent")) ? webView.value(forKey: "_userAgent") as? String : webView.customUserAgent
        running[key] = Task { [weak self] in
            let html: String
            do {
                html = try await Self.page(title: url.absoluteString, body: Self.fetchSource(target, session: session, userAgent: userAgent))
            } catch {
                html = Self.page(title: url.absoluteString, body: error.localizedDescription)
            }
            guard let self, running.removeValue(forKey: key) != nil else { return }
            respond(to: task, url: url, html: html)
        }
    }

    private func respond(to task: any WKURLSchemeTask, url: URL?, html: String) {
        let data = Data(html.utf8)
        // A bare scheme always parses.
        // swiftlint:disable:next force_unwrapping
        let response = URLResponse(url: url ?? URL(string: "\(Self.scheme):")!, mimeType: "text/html",
                                   expectedContentLength: data.count, textEncodingName: "utf-8")
        task.didReceive(response)
        task.didReceive(data)
        task.didFinish()
    }

    private static func fetchSource(_ url: URL, session: StitchSessionRef?, userAgent: String?) async throws -> String {
        let config = URLSessionConfiguration.ephemeral
        config.httpCookieStorage = nil
        let urlSession = URLSession(configuration: config)
        defer { urlSession.finishTasksAndInvalidate() }
        var request = URLRequest(url: url)
        if let userAgent, !userAgent.isEmpty { request.setValue(userAgent, forHTTPHeaderField: "User-Agent") }
        let (data, response) = try await urlSession.data(for: await ProfileCookies.sent(request, by: session), delegate: ProfileCookies(session: session))
        return decode(data, encodingName: (response as? HTTPURLResponse)?.textEncodingName)
    }

    private nonisolated static func decode(_ data: Data, encodingName: String?) -> String {
        let encoding = encodingName
            .map { CFStringConvertEncodingToNSStringEncoding(CFStringConvertIANACharSetNameToEncoding($0 as CFString)) }
        if let encoding, encoding != UInt(kCFStringEncodingInvalidId), let text = String(data: data, encoding: String.Encoding(rawValue: encoding)) {
            return text
        }
        // Latin-1 maps every byte, so a page that is not valid UTF-8 still shows.
        return String(bytes: data, encoding: .utf8) ?? String(bytes: data, encoding: .isoLatin1) ?? ""
    }

    nonisolated static func page(title: String, body: String) -> String {
        var lines = ""
        lines.reserveCapacity(body.utf8.count + body.utf8.count / 4)
        for line in body.split(separator: "\n", omittingEmptySubsequences: false) {
            lines += "<span>"
            lines += escape(line.hasSuffix("\r") ? line.dropLast() : line)
            lines += "</span>\n"
        }
        return """
        <!doctype html><html><head><meta charset="utf-8"><title>\(escape(Substring(title)))</title>
        <meta name="color-scheme" content="light dark"><style>
        body{margin:0;font:12px/1.5 ui-monospace,SFMono-Regular,Menlo,monospace}
        pre{margin:0;padding:8px 0;white-space:pre-wrap;word-break:break-all;counter-reset:l}
        span{display:block;padding-left:5.5em;text-indent:-4.5em}
        span::before{counter-increment:l;content:counter(l);display:inline-block;width:3.5em;margin-right:1em;text-align:right;color:GrayText;user-select:none}
        </style></head><body><pre>\(lines)</pre></body></html>
        """
    }

    nonisolated static func escape(_ text: some StringProtocol) -> String {
        var out = ""
        out.reserveCapacity(text.utf8.count)
        for char in text {
            switch char {
            case "&": out += "&amp;"
            case "<": out += "&lt;"
            case ">": out += "&gt;"
            case "\"": out += "&quot;"
            default: out.append(char)
            }
        }
        return out
    }
}

/// Gives each hop of a view-source fetch the cookies a visit of its URL sends, from the profile's Stitch session.
private final class ProfileCookies: NSObject, URLSessionTaskDelegate, Sendable {
    private let session: StitchSessionRef?

    init(session: StitchSessionRef?) { self.session = session }

    @MainActor static func sent(_ request: URLRequest, by session: StitchSessionRef?) async -> URLRequest {
        var request = request
        guard let url = request.url else { return request }
        let cookies = await session?.cookies(url: url.absoluteString, partition: CookiesBridgeHandler.site(of: url) ?? "") ?? []
        request.setValue(cookies.isEmpty ? nil : cookies.map { $0.name.isEmpty ? $0.value : "\($0.name)=\($0.value)" }.joined(separator: "; "),
                         forHTTPHeaderField: "Cookie")
        return request
    }

    func urlSession(_ urlSession: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest) async -> URLRequest? {
        await Self.sent(request, by: session)
    }
}
