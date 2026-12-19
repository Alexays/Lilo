import Foundation

/// Handles network search-suggestion fetches and top-hit preloads; candidate ranking, history results, and
/// empty/disabled/custom suggestion short-circuits run directly in `lilo-core`'s `SearchPlugin`.
@MainActor
final class SearchBridgeHandler: BridgeHandler {

    let handledActions: Set<String> = [
        "searchSuggestions",
        "preloadTopHit"
    ]

    private let suggestionsEnabledProvider: () -> Bool
    private let preconnect: (URL) -> Void
    private let preloadTopHit: (URL?) -> Void
    private var lastEnginePreconnect: (engine: String, at: Date)?
    private weak var bridgeRouter: BridgeRouter?
    /// One suggestion fetch at a time, then the newest query typed meanwhile: on a slow link, cancelling
    /// at each keystroke would leave nothing to show until typing stops. The command bar keeps a
    /// reply to a prefix of what is typed.
    private var inFlightSuggestionsTask: Task<Void, Never>?
    private var queuedSuggestionQuery: (query: String, engine: String)?

    init(
        bridgeRouter: BridgeRouter,
        suggestionsEnabledProvider: @escaping () -> Bool,
        preconnect: @escaping (URL) -> Void,
        preloadTopHit: @escaping (URL?) -> Void
    ) {
        self.bridgeRouter = bridgeRouter; self.suggestionsEnabledProvider = suggestionsEnabledProvider
        self.preconnect = preconnect
        self.preloadTopHit = preloadTopHit
    }

    func handle(message: BridgeMessage) async -> Any? {
        switch message.action {
        case "searchSuggestions":
            guard let query = message.string("query") else { break }
            let engine = message.string("engine", default: "google")
            // Typing in the address bar most often ends on the engine's results page: open that
            // connection while the user types. Renewed at most every 30 s, about an idle connection's life.
            if lastEnginePreconnect?.engine != engine || Date().timeIntervalSince(lastEnginePreconnect?.at ?? .distantPast) >= 30,
               let url = Self.searchEngineOrigins[engine] {
                lastEnginePreconnect = (engine, Date())
                preconnect(url)
            }
            queuedSuggestionQuery = (query, engine)
            guard inFlightSuggestionsTask == nil else { break }
            inFlightSuggestionsTask = Task { [weak self] in
                while let self, let next = self.queuedSuggestionQuery {
                    self.queuedSuggestionQuery = nil
                    await self.sendSearchSuggestions(query: next.query, engine: next.engine)
                }
                self?.inFlightSuggestionsTask = nil
            }

        // An empty URL drops the preload: the top hit changed to a row not worth one, or the bar closed.
        case "preloadTopHit":
            preloadTopHit(message.url("url"))

        default:
            break
        }

        return nil
    }

    private func sendSearchSuggestions(query: String, engine: String) async {
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard suggestionsEnabledProvider(), !trimmed.isEmpty,
              let url = Self.searchSuggestionURL(query: trimmed, engine: engine) else {
            bridgeRouter?.send(event: "searchSuggestions", data: ["query": query, "suggestions": []])
            return
        }

        do {
            var request = URLRequest(url: url)
            request.timeoutInterval = 4
            let (data, _) = try await Self.suggestionSession.data(for: request)
            bridgeRouter?.send(event: "searchSuggestions", data: [
                "query": query,
                "suggestions": Self.parseSuggestionPayload(data)
            ])
        } catch {
            bridgeRouter?.send(event: "searchSuggestions", data: ["query": query, "suggestions": []])
        }
    }

    /// Ephemeral: the engine's cookies stay out of the app-wide jar, which clearing browsing data
    /// never reaches. One session so keystrokes reuse its connection.
    private static let suggestionSession = URLSession(configuration: .ephemeral)

    private static let searchEngineOrigins: [String: URL] = [
        "google": URL(string: "https://www.google.com")!,
        "bing": URL(string: "https://www.bing.com")!,
        "brave": URL(string: "https://search.brave.com")!,
        "duckduckgo": URL(string: "https://duckduckgo.com")!
    ]

    static func searchSuggestionURL(query: String, engine: String) -> URL? {
        let base: String
        let queryItemName: String

        switch engine {
        case "google":
            base = "https://suggestqueries.google.com/complete/search"
            queryItemName = "q"
        case "bing":
            base = "https://api.bing.com/osjson.aspx"
            queryItemName = "query"
        case "brave":
            base = "https://search.brave.com/api/suggest"
            queryItemName = "q"
        case "duckduckgo":
            base = "https://duckduckgo.com/ac/"
            queryItemName = "q"
        default:
            return nil // custom engine: no known suggestion endpoint
        }

        guard var components = URLComponents(string: base) else { return nil }
        var items = [URLQueryItem(name: queryItemName, value: query)]
        if engine == "google" {
            items.append(URLQueryItem(name: "client", value: "firefox"))
        } else if engine == "duckduckgo" {
            items.append(URLQueryItem(name: "type", value: "list"))
        }
        components.queryItems = items
        return components.url
    }

    static func parseSuggestionPayload(_ data: Data) -> [String] {
        guard let json = try? JSONSerialization.jsonObject(with: data) else { return [] }

        if let array = json as? [Any],
           array.count > 1,
           let suggestions = array[1] as? [String] {
            return suggestions
        }

        if let objects = json as? [[String: Any]] {
            return objects.compactMap { $0["phrase"] as? String }
        }

        return []
    }
}
