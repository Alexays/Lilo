import AppKit
import OSLog

/// The responsive-design preview of a window's active tab: the page lays out at a chosen viewport,
/// drawn scaled to fit the window, with an optional device pixel ratio and a mobile user agent.
///
/// The preview is per tab and lasts as long as the tab lives. It is a developer tool: Safari's
/// Responsive Design Mode, made a first-party part of Lilo instead of a panel inside Web Inspector.
@MainActor
final class ResponsiveDesignController {
    private static let logger = Logger(liloCategory: "responsive-design")

    /// The preview each tab shows, by tab id.
    private var modes: [UUID: ResponsiveMode] = [:]
    /// The tab whose preview is on screen, so only it keeps its viewport.
    private weak var activeEngine: WKWebViewTab?

    /// The viewport of the tab on screen, nil when it shows none.
    var currentMode: ResponsiveMode? {
        guard let activeEngine else { return nil }
        return modes[activeEngine.id]
    }

    /// Whether the tab on screen shows a preview.
    var isActive: Bool { currentMode != nil }

    /// The tab on screen shows its preview at `mode`.
    func apply(_ mode: ResponsiveMode?, to engine: WKWebViewTab) {
        if let mode {
            modes[engine.id] = mode
        } else {
            modes.removeValue(forKey: engine.id)
        }
        engine.responsiveMode = mode
        engine.applyResponsiveMode()
        layout(engine)
    }

    /// The tab on screen, so a switch of tab shows the preview of the new one.
    func show(_ engine: WKWebViewTab?) {
        activeEngine = engine
        guard let engine else { return }
        engine.responsiveMode = modes[engine.id]
        if engine.responsiveMode != nil { engine.applyResponsiveMode() }
        layout(engine)
    }

    /// Lays the preview out in the window's content area.
    func layout(_ engine: WKWebViewTab) {
        guard engine.responsiveMode != nil, let container = unsafe engine.view.superview else { return }
        engine.fitView(in: container.bounds)
        (container as? ContentContainerView)?.updateStage(under: engine.view, fixedSize: true)
    }

    /// The preview off: the tab goes back to the window's full page.
    func clear() {
        guard let engine = activeEngine else { return }
        apply(nil, to: engine)
    }

    /// The tab left the window or closed: its preview goes with it.
    func forget(tabId: UUID) {
        modes.removeValue(forKey: tabId)
    }
}
