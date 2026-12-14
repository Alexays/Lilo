import AppKit
import OSLog

/// Handles chrome UI bridge messages: sidebar resize, interactive zones, readiness.
/// Tab/navigation actions are handled by TabBridgeHandler.
@MainActor
final class ChromeBridgeHandler: BridgeHandler {

    let handledActions: Set<String> = [
        "sidebarResized",
        "setSidebarRail",
        "toggleSidebar",
        "setSidebarCollapseLocked",
        "maximizeWindow",
        "startWindowDrag",
        "showTabSecurityInfo",
        "showBackHistoryMenu",
        "showForwardHistoryMenu",
        "registerInteractiveZones",
        "removeInteractiveZone",
        "traceSpaceSwipe",
        "traceSpaceDnd",
        "ready",
        "startupMark",
        "chromeVisualReady",
        "initialStateApplied",
        "reportChromeError",
        "permissionResponse",
        "extensionPermissionResponse",
        "updateWindowBackground",
        "setPageBarColor",
        "setWallpaperColorWatch",
        "sampleScreenColor",
        "sidebarOverlayChanged",
        "pageShellChanged",
        "showTabContextMenu",
        "showFolderContextMenu",
        "showTabStackContextMenu",
        "showSidebarContextMenu",
        "showTabListMenu",
        "showExtensionContextMenu",
        "showDownloadContextMenu",
        "showHistoryRowMenu",
        "allowCertificateException",
        "loadBypassingContentBlocker",
        "allowPopups"
    ]

    private static let logger = Logger(liloCategory: "chrome-ui")
    private let interactiveZoneStore: ChromeInteractiveZoneStore
    private weak var windowController: MainWindowController?

    init(interactiveZoneStore: ChromeInteractiveZoneStore, windowController: MainWindowController) {
        self.interactiveZoneStore = interactiveZoneStore; self.windowController = windowController
    }

    private func anchorRect(from message: BridgeMessage) -> NSRect? {
        guard let x = message.cgFloat("x"), let y = message.cgFloat("y"),
              let w = message.cgFloat("width"), let h = message.cgFloat("height") else { return nil }
        return NSRect(x: x, y: y, width: w, height: h)
    }

    func handle(message: BridgeMessage) async -> Any? {
        switch message.action {

        case "sidebarResized":
            if let width = message.cgFloat("width") { windowController?.updateSidebarWidth(width) }

        case "setSidebarRail":
            windowController?.setSidebarRail(message.bool("rail"))

        case "toggleSidebar":
            windowController?.toggleSidebar()

        case "setSidebarCollapseLocked":
            windowController?.setSidebarCollapseLocked(message.bool("locked"))

        case "maximizeWindow":
            windowController?.window?.zoom(nil)

        case "startWindowDrag":
            windowController?.startWindowDrag()

        case "showTabSecurityInfo":
            windowController?.showActiveTabSecurityInfo()

        case "allowCertificateException":
            if let host = message.string("host") { windowController?.allowInsecureTrust(forHost: host) }

        case "allowPopups":
            windowController?.allowPopupsForActiveTab()

        case "loadBypassingContentBlocker":
            if let tabManager = windowController?.tabManager {
                tabManager.activeEngineTab?.bypassesContentBlockersOnce = true
                tabManager.reloadActiveTab()
            }

        case "showBackHistoryMenu":
            windowController?.showNavigationHistoryMenu(direction: .back, anchorRect: anchorRect(from: message))

        case "showForwardHistoryMenu":
            windowController?.showNavigationHistoryMenu(direction: .forward, anchorRect: anchorRect(from: message))

        case "registerInteractiveZones":
            let zones = (message.payload["zones"] as? [[String: Any]] ?? []).compactMap { zone -> (id: String, rect: NSRect)? in
                guard let id = zone["id"] as? String,
                      let x = zone["x"] as? NSNumber, let y = zone["y"] as? NSNumber,
                      let width = zone["width"] as? NSNumber, let height = zone["height"] as? NSNumber else { return nil }
                return (id, NSRect(x: x.doubleValue, y: y.doubleValue, width: width.doubleValue, height: height.doubleValue))
            }
            interactiveZoneStore.registerZones(zones)

        case "removeInteractiveZone":
            if let id = message.string("id") { interactiveZoneStore.removeZone(id: id) }

        case "traceSpaceSwipe":
            // The field extraction rides inside trace's autoclosure: skipped entirely when tracing
            // is off (these fire per swipe frame).
            StartupMetrics.trace("swipe-ui", unsafe """
                stage=\(message.string("stage", default: "unknown")) source=\(message.string("source", default: "ui")) \
                active=\(message.string("activeSpaceId", default: "")) focused=\(message.string("focusedSpaceId", default: "")) \
                target=\(message.string("targetId", default: "")) transition=\(message.string("transitionId", default: "")) \
                virtualIndex=\(String(format: "%.3f", message.double("virtualIndex") ?? -1)) \
                scrollLeft=\(String(format: "%.1f", message.double("scrollLeft") ?? -1)) \
                width=\(String(format: "%.1f", message.double("width") ?? -1)) \
                anchor=\(String(format: "%.2f", message.double("anchorIndex") ?? -1))
                """)

        case "traceSpaceDnd":
            // Formatted lazily like traceSpaceSwipe; these fire per drag frame.
            StartupMetrics.trace("space-dnd", """
                stage=\(message.string("stage", default: "unknown")) event=\(message.string("event", default: "")) \
                id=\(message.string("id", default: "")) trigger=\(message.string("trigger", default: "")) \
                source=\(message.string("source", default: "")) shadowIndex=\(message.int("shadowIndex") ?? -1) \
                base=\(message.string("baseOrder", default: "")) items=\(message.string("itemsOrder", default: "")) \
                visual=\(message.string("visualOrder", default: ""))
                """)

        case "ready":
            StartupMetrics.mark("chromeReady", occurredAt: message.double("at"))
            windowController?.handleChromeReady()

        case "startupMark":
            let event = message.string("event", default: "").trimmingCharacters(in: .whitespacesAndNewlines)
            if !event.isEmpty { StartupMetrics.mark(event, occurredAt: message.double("at")) }

        case "reportChromeError":
            // Public: the chrome's own messages and bundle stack, which a release log would otherwise redact.
            Self.logger.error("\(message.string("message", default: ""), privacy: .public)\n\(message.string("stack", default: ""), privacy: .public)")

        case "initialStateApplied":
            // At launch the first paint loads the tab after the extensions (restoreExtensionsThenActiveTab); a reloaded chrome's tab is live.
            if windowController?.didChromeVisualReady == true { windowController?.activateRestoredActiveRuntimeIfNeeded() }

        case "chromeVisualReady":
            windowController?.handleChromeVisualReady(occurredAt: message.double("at"))

        case "permissionResponse":
            if let requestId = message.string("requestId").flatMap(UUID.init(uuidString:)) {
                windowController?.resolvePermissionRequest(
                    requestId: requestId, granted: message.bool("granted"), remember: message.bool("remember", default: true)
                )
            }

        case "extensionPermissionResponse":
            if let requestId = message.string("requestId") { windowController?.resolveExtensionPermissionRequest(requestId: requestId, granted: message.bool("granted")) }

        case "updateWindowBackground":
            if message.bool("swiping"), let color = message.string("color") {
                windowController?.applySwipeFrameColor(color)
                break
            }
            if let color = message.string("color") { windowController?.applyWindowChromeColors(color) }
            if let accent = message.string("accent") { windowController?.sidePanel.setAccentColor(accent) }
            windowController?.applyWindowMaterial(message.string("material"))

        case "setPageBarColor":
            windowController?.systemScreenBarColor = message.string("color")
            windowController?.syncPageBar()

        case "setWallpaperColorWatch":
            windowController?.setWallpaperColorWatch(message.bool("enabled"))

        case "sampleScreenColor":
            let picked = await withCheckedContinuation { continuation in NSColorSampler().show { continuation.resume(returning: $0) } }
            let channel = { (value: CGFloat) in Int((min(max(value, 0), 1) * 255).rounded()) }
            let color = picked?.usingColorSpace(.sRGB).map {
                unsafe String(format: "#%02x%02x%02x", channel($0.redComponent), channel($0.greenComponent), channel($0.blueComponent))
            }
            windowController?.bridgeRouter.send(event: "screenColorSampled", data: color.map { ["color": $0] } ?? [:])

        case "sidebarOverlayChanged":
            windowController?.handleSidebarOverlay(visible: message.bool("visible"))

        case "pageShellChanged":
            windowController?.pageShellOpen = message.bool("open")

        case "showTabContextMenu":
            if let id = message.string("id") {
                windowController?.showTabContextMenu(tabId: id, selectedIds: message.payload["selectedIds"] as? [String] ?? [], anchorRect: anchorRect(from: message))
            }

        case "showFolderContextMenu":
            if let id = message.string("id") { windowController?.showFolderContextMenu(folderId: id, anchorRect: anchorRect(from: message)) }

        case "showTabStackContextMenu":
            let ids = (message.payload["ids"] as? [String] ?? []).compactMap(UUID.init(uuidString:))
            if let host = message.string("host"), let name = message.string("name") {
                windowController?.showTabStackContextMenu(tabIds: ids, host: host, name: name, anchorRect: anchorRect(from: message))
            }

        case "showSidebarContextMenu":
            windowController?.showSidebarContextMenu(spaceId: message.string("spaceId"), anchorRect: anchorRect(from: message))

        case "showTabListMenu":
            windowController?.showTabListMenu(spaceId: message.string("spaceId"), anchorRect: anchorRect(from: message))

        case "showExtensionContextMenu":
            if let id = message.string("id") {
                windowController?.showExtensionContextMenu(
                    extensionId: id,
                    anchorRect: anchorRect(from: message),
                    pinned: message.payload["pinned"] as? Bool,
                    profileId: message.uuid("profileId")
                )
            }

        case "showHistoryRowMenu":
            if let key = message.string("key"), let url = message.string("url") {
                windowController?.showHistoryRowMenu(
                    key: key, url: url, host: message.string("host", default: ""), anchorRect: anchorRect(from: message)
                )
            }

        case "showDownloadContextMenu":
            if let id = message.int("id") {
                windowController?.showDownloadContextMenu(
                    downloadId: id,
                    anchorRect: anchorRect(from: message),
                    state: message.string("state", default: "complete"),
                    fileMissing: message.bool("fileMissing")
                )
            }

        default:
            break
        }

        return nil
    }
}
