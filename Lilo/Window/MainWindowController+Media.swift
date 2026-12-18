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
                "muted": tab.isMuted
            ]
        }
    }

    /// The calls this window may show: Stitch tabs sharing a screen, a window or a tab, and extension pages capturing,
    /// with what they share through the ferry.
    func callSummaries() -> [[String: Any]] {
        shownTabs(context.callTabIds).compactMap { tab, spaceId in
            var summary: [String: Any] = [
                "id": tab.id.uuidString, "spaceId": spaceId.uuidString, "title": tab.title, "faviconDataURL": faviconDataURL(of: tab) ?? "",
                "muted": tab.isMuted
            ]
            if let view = context.stitchTabs.view(for: tab.id) {
                guard let sharing = view.sharing else { return nil }
                var share: [String: Any] = ["token": Self.stitchShareToken + tab.id.uuidString, "fixed": true]
                switch sharing.surface {
                case .monitor: share["surface"] = "monitor"
                case .window: share["surface"] = "window"
                case .browser:
                    guard let shared = tabManager.openTabs.first(where: { context.stitchTabs.view(for: $0.id)?.page?.handle.raw == sharing.key })
                    else { break }
                    (share["tabId"], share["title"]) = (shared.id.uuidString, shared.title)
                }
                summary["share"] = share
                return summary
            }
            guard let engine = context.browserState.liveEngine(forTab: tab.id) else { return nil }
            // What the call shares through the ferry, wherever its session runs: a tab, or a screen or window.
            for window in context.windows.windows {
                guard let share = window.tabShareSessions.share(requestedBy: engine.wkWebView) else { continue }
                if let engineId = share.engineId {
                    guard let shared = tabManager.tab(for: engineId) else { continue }
                    summary["share"] = ["token": share.token, "tabId": shared.id.uuidString, "title": shared.title]
                } else {
                    summary["share"] = ["token": share.token, "surface": share.surface]
                }
                break
            }
            return summary
        }
    }

    /// A Stitch tab's share token: the engine keeps the share, the token names the tab that asked it.
    static let stitchShareToken = "stitch:"

    func mediaPlaybackChanged(_ engine: WKWebViewTab, isPlaying: Bool) {
        let id = engine.id
        if isPlaying {
            context.mediaTabIds.insert(id)
        } else if context.browserState.runtimeOverlay.applied(to: Tab(id: id)).pausedFromCardAt == nil {
            context.mediaTabIds.remove(id)
        }
        context.mediaActivityChanged()
    }

    /// Pauses a WebKit tab's media from the sidebar's media card: Stitch tabs have no card of their own.
    func controlMedia(tabId: UUID, action: String) {
        guard action == "pause", context.mediaTabIds.contains(tabId), let engine = context.browserState.liveEngine(forTab: tabId) else { return }
        context.browserState.updateRuntimeState(id: tabId) { $0.pausedFromCardAt = Date() }
        engine.wkWebView.pauseAllMediaPlayback()
    }

    /// An extension page capturing the microphone or camera is a call: on the call card, and rendering in the background.
    func callUsageChanged(_ engine: WKWebViewTab) {
        let usage = engine.effectivePermissionUsageState
        let inCall = usage.usesMicrophone || usage.usesCamera
        guard inCall != context.callTabIds.contains(engine.id) else { return }
        if inCall { context.callTabIds.insert(engine.id) } else { context.callTabIds.remove(engine.id) }
        context.mediaActivityChanged()
        // A background call keeps rendering under the active view: WebKit stops the timers and frames a page's camera
        // pipeline runs on once it leaves the window. The call ended, the tab goes back to the background rules.
        guard tabManager.activeOpenTabId != engine.id, tabManager.engineTab(for: engine.id) === engine else { return }
        if inCall, unsafe engine.view.window == nil {
            attachBelowContent(engine)
        } else if !inCall, unsafe engine.view.superview === contentContainerView {
            processOutgoingContentViews([engine.view])
        }
    }
}
