import AppKit

extension BrowserContext {
    /// Sends every window its media tabs when they changed, once per main-thread turn.
    func mediaActivityChanged() {
        guard !mediaActivityPending else { return }
        mediaActivityPending = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            mediaActivityPending = false
            var sent: [ObjectIdentifier: NSDictionary] = [:]
            for window in windows.windows {
                let router = window.bridgeRouter
                let key = ObjectIdentifier(window)
                let data: [String: Any] = ["tabs": window.mediaSummaries(), "calls": window.callSummaries()]
                let bridged = data as NSDictionary
                sent[key] = bridged
                guard sentMediaActivity[key]?.isEqual(bridged) != true else { continue }
                router.send(event: "mediaActivity", data: data)
            }
            sentMediaActivity = sent
        }
    }
}

extension MainWindowController {
    /// The tabs of `ids` this window may show, sorted: those of a private Space only while the window shows it.
    private func shownTabs(_ ids: some Sequence<UUID>) -> [(tab: Tab, spaceId: UUID)] {
        ids.sorted { $0.uuidString < $1.uuidString }.compactMap { id in
            guard let tab = tabManager.tab(for: id), !tab.isClosed,
                  let spaceId = context.browserState.owningSpaceId(forTab: id),
                  let space = context.spaceManager?.space(with: spaceId),
                  !space.isPrivate || spaceId == tabManager.currentSpaceId else { return nil }
            return (tab, spaceId)
        }
    }

    func mediaSummaries() -> [[String: Any]] {
        shownTabs(context.mediaTabIds).map { tab, spaceId in
            [
                "id": tab.id.uuidString,
                "spaceId": spaceId.uuidString,
                "title": tab.title,
                "faviconDataURL": faviconDataURL(of: tab) ?? "",
                "playing": tab.isAudioPlaying,
                "muted": tab.isMuted,
                "hasTrackControls": false
            ]
        }
    }

    /// The calls this window may show: Stitch tabs sharing a screen, a window or a tab.
    func callSummaries() -> [[String: Any]] {
        shownTabs(context.callTabIds).compactMap { tab, spaceId in
            guard let sharing = context.stitchTabs.view(for: tab.id)?.sharing else { return nil }
            var share: [String: Any] = ["token": Self.stitchShareToken + tab.id.uuidString, "fixed": true]
            switch sharing.surface {
            case .monitor: share["surface"] = "monitor"
            case .window: share["surface"] = "window"
            case .browser:
                guard let shared = tabManager.openTabs.first(where: { context.stitchTabs.view(for: $0.id)?.page?.handle.raw == sharing.key })
                else { break }
                (share["tabId"], share["title"]) = (shared.id.uuidString, shared.title)
            }
            return [
                "id": tab.id.uuidString, "spaceId": spaceId.uuidString, "title": tab.title, "faviconDataURL": faviconDataURL(of: tab) ?? "",
                "hasMicrophone": false, "microphoneMuted": false, "hasCamera": false, "cameraOff": false,
                "microphoneInLilo": false, "cameraInLilo": false, "muted": tab.isMuted, "canHangUp": false, "share": share
            ]
        }
    }

    /// A Stitch tab's share token: the engine keeps the share, the token names the tab that asked it.
    static let stitchShareToken = "stitch:"

    func mediaPlaybackChanged(_ engine: WKWebViewTab, isPlaying: Bool) {
        let id = engine.id
        if isPlaying {
            context.mediaTabIds.insert(id)
        } else if tabManager.tab(for: id)?.pausedFromCardAt == nil {
            context.mediaTabIds.remove(id)
        }
        context.mediaActivityChanged()
    }

    /// Pauses a WebKit tab's media from the sidebar's media card: Stitch tabs have no card of their own.
    func controlMedia(tabId: UUID, action: String) {
        guard action == "pause", context.mediaTabIds.contains(tabId), let engine = context.browserState.liveEngine(forTab: tabId) else { return }
        context.browserState.updateTab(id: tabId) { $0.pausedFromCardAt = Date() }
        engine.wkWebView.pauseAllMediaPlayback()
    }
}
