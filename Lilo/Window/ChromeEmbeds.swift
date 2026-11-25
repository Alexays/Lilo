import AppKit
import StitchC

/// The tabs the interface page embeds, each in a view over its frame where Stitch draws the tab in layers of its own, on
/// its own display link: a tab's frame costs the interface nothing. The page lists the tabs it lets the host stack
/// (`stitch_page_embeds`) after each of its draws.
@MainActor
@safe final class ChromeEmbeds {
    /// Lets every point through to the interface, which routes the embedded tab's input.
    private final class Layer: NSView {
        override var isFlipped: Bool { true }
        override func hitTest(_ point: NSPoint) -> NSView? { nil }

        init() {
            super.init(frame: .zero)
            wantsLayer = true
        }

        required init?(coder: NSCoder) { fatalError("not from a nib") }
    }

    @MainActor private final class Shown {
        /// The embed's rounded rectangle, faded, holding the clip that holds the view the tab is attached to.
        let group = Layer()
        let clip = Layer()
        let view = Layer()
        weak var tab: StitchHostedPage?
        /// Whether the host stacks the tab's frame here, as the page's last draw listed it.
        var lifted = false

        init(tab: StitchHostedPage) {
            self.tab = tab
            clip.layer?.masksToBounds = true
            group.addSubview(clip)
            clip.addSubview(view)
        }
    }

    /// Over the interface, with its origin at the top left.
    let stage: NSView = Layer()
    private var shown: [StitchPage: Shown] = [:]
    private var order: [StitchPage] = []
    private var embeds = unsafe [StitchEmbed](repeating: StitchEmbed(), count: 16)

    init(host: NSView) {
        stage.frame = host.bounds
        host.addSubview(stage)
    }

    isolated deinit {
        reset()
        stage.removeFromSuperview()
    }

    var isEmpty: Bool { shown.isEmpty }

    /// Places the tabs the page's last draw lists, attaching a newly listed one. Every tab of `tabs`, the page's embedded
    /// ones, is attached in this window: one the page draws itself is out of sight, its frames drawn all the same.
    func update(page: StitchScriptPage, tabs: [StitchPage: StitchHostedPage], bounds: CGRect, scale: CGFloat) throws {
        let count = try unsafe page.embeds(into: &embeds)
        if stage.frame != bounds { stage.frame = bounds }
        var seen: [StitchPage] = []
        for index in unsafe 0..<min(count, embeds.count) {
            let (id, x, y, width, height, clip, round, radii, opacity) = unsafe (
                embeds[index].tab, embeds[index].x, embeds[index].y, embeds[index].width, embeds[index].height, embeds[index].clip,
                embeds[index].round, embeds[index].radii, embeds[index].opacity
            )
            guard let tab = tabs[id] else { continue }
            seen.append(id)
            let kept = shown(id, tab)
            // The page lists a tab in one interface only: one shown here is attached here, whoever had it before. Lifted
            // anew, it is attached again, which shows its frame in the view's bounds even if it draws no new one.
            if tab.attachedView !== kept.view || !kept.lifted { try? tab.attach(to: kept.view) }
            kept.lifted = true
            let rounded = round.0 != 0 || round.1 != 0 || round.2 != 0 || round.3 != 0
            // A rounded embed is shown inside its rounded rectangle, with the largest radius its corners take.
            let radius = max(radii.0, radii.1, radii.2, radii.3, radii.4, radii.5, radii.6, radii.7)
            let box = rounded
                ? CGRect(x: CGFloat(round.0) / scale, y: CGFloat(round.1) / scale,
                         width: CGFloat(round.2 - round.0) / scale, height: CGFloat(round.3 - round.1) / scale)
                : bounds
            if kept.group.frame != box { kept.group.frame = box }
            kept.group.layer?.cornerRadius = rounded ? CGFloat(radius) / scale : 0
            kept.group.layer?.masksToBounds = rounded
            if kept.group.alphaValue != CGFloat(opacity) { kept.group.alphaValue = CGFloat(opacity) }
            let shownClip = CGRect(
                x: CGFloat(Int32(bitPattern: clip.x)) / scale, y: CGFloat(Int32(bitPattern: clip.y)) / scale,
                width: CGFloat(clip.width) / scale, height: CGFloat(clip.height) / scale
            )
            let clipFrame = shownClip.offsetBy(dx: -box.minX, dy: -box.minY)
            if kept.clip.frame != clipFrame { kept.clip.frame = clipFrame }
            let at = CGRect(
                x: CGFloat(x) / scale - shownClip.minX, y: CGFloat(y) / scale - shownClip.minY,
                width: CGFloat(width) / scale, height: CGFloat(height) / scale
            )
            if kept.view.frame != at { kept.view.frame = at }
            // The element DevTools highlights, over the tab's frames.
            if let highlight = tab.highlight, let layer = kept.view.layer {
                if layer.sublayers?.last !== highlight { layer.addSublayer(highlight) }
                highlight.isGeometryFlipped = !layer.contentsAreFlipped()
                if highlight.frame != layer.bounds { highlight.frame = layer.bounds }
            }
        }
        let drawn = tabs.filter { !seen.contains($0.key) }
        for (id, tab) in drawn {
            let kept = shown(id, tab)
            if tab.attachedView !== kept.view { try? tab.attach(to: kept.view) }
            kept.lifted = false
            if kept.group.frame != .zero { kept.group.frame = .zero }
        }
        for tab in Set(shown.keys).subtracting(tabs.keys) { remove(tab) }
        let stacked = drawn.keys.sorted() + seen
        if stacked != order {
            stage.subviews = stacked.compactMap { shown[$0]?.group }
            order = stacked
        }
    }

    private func shown(_ id: StitchPage, _ tab: StitchHostedPage) -> Shown {
        if let kept = shown[id] { return kept }
        let made = Shown(tab: tab)
        shown[id] = made
        return made
    }

    /// Detaches a tab no longer listed, unless another view took it since, and drops its views.
    private func remove(_ tab: StitchPage) {
        guard let gone = shown.removeValue(forKey: tab) else { return }
        if let page = gone.tab, page.attachedView === gone.view { try? page.attach(to: nil) }
        gone.group.removeFromSuperview()
    }

    /// Drops every tab: the page lists none any more.
    func reset() {
        shown.keys.forEach(remove)
        order = []
    }
}
