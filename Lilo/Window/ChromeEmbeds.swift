import IOSurface
import QuartzCore
import StitchC

/// The tabs the interface page embeds, as Core Animation layers over its frame: each tab's surface, and the frames of
/// other sites it shows, are IOSurfaces the window server composites as they are, so a tab's frame costs the interface
/// nothing. The page lists the tabs it lets the host stack (`stitch_page_embeds`) after each of its draws; a tab that
/// presents a frame asks for `update` again.
@MainActor
@safe final class ChromeEmbeds {
    /// A surface shown inside a rectangle of the stage, which clips it.
    private final class Piece {
        let clip = CALayer()
        let image = CALayer()

        init() {
            clip.anchorPoint = .zero
            clip.masksToBounds = true
            image.anchorPoint = .zero
            image.contentsGravity = .topLeft
            clip.addSublayer(image)
        }

        /// `x`, `y`, `width` and `height` place the surface and `clip` bounds what shows, in device pixels of `origin`.
        func place(_ surface: IOSurface?, x: Int32, y: Int32, width: UInt32, height: UInt32, clip bounds: StitchRect, origin: (x: Int32, y: Int32), scale: CGFloat) {
            let shown = CGRect(
                x: CGFloat(Int32(bitPattern: bounds.x) + origin.x) / scale, y: CGFloat(Int32(bitPattern: bounds.y) + origin.y) / scale,
                width: CGFloat(bounds.width) / scale, height: CGFloat(bounds.height) / scale
            )
            // Position and size, not frame: a pinch zoom transforms the clips of the frames.
            if clip.position != shown.origin { clip.position = shown.origin }
            if clip.bounds.size != shown.size { clip.bounds.size = shown.size }
            let at = CGPoint(x: CGFloat(x + origin.x) / scale - shown.minX, y: CGFloat(y + origin.y) / scale - shown.minY)
            if image.position != at { image.position = at }
            let size = CGSize(width: CGFloat(width) / scale, height: CGFloat(height) / scale)
            if image.bounds.size != size { image.bounds.size = size }
            if image.contentsScale != scale { image.contentsScale = scale }
            // Left alone when it is the surface shown: assigning it again makes the window server read it again.
            if let surface, (image.contents as AnyObject?) !== surface { image.contents = surface }
            let whole = surface.map { CGRect(x: 0, y: 0, width: CGFloat(width) / CGFloat($0.width), height: CGFloat(height) / CGFloat($0.height)) }
            if let whole, image.contentsRect != whole { image.contentsRect = whole }
        }
    }

    private final class Shown {
        /// Holds the embed's pieces, masked to its rounded rectangle and faded.
        let group = CALayer()
        /// The tab's surface, clipped to the part shown, which clips its frames too.
        let own = Piece()
        var frames: [Piece] = []

        init() {
            group.anchorPoint = .zero
            group.addSublayer(own.clip)
        }
    }

    /// Over the view's layer, with its origin at the top left whatever the view's flip.
    let stage = CALayer()
    private var shown: [StitchPage: Shown] = [:]
    private var order: [StitchPage] = []
    private var embeds = unsafe [StitchEmbed](repeating: StitchEmbed(), count: 16)
    private var frames = unsafe [StitchFrame](repeating: StitchFrame(), count: 64)

    init(root: CALayer) {
        stage.anchorPoint = .zero
        stage.frame = root.bounds
        stage.isGeometryFlipped = !root.contentsAreFlipped()
        root.addSublayer(stage)
    }

    isolated deinit { stage.removeFromSuperlayer() }

    var isEmpty: Bool { shown.isEmpty }

    /// Stacks the tabs the page's last draw lists. `tabs` finds a listed tab's page, to read its surfaces.
    func update(page: StitchScriptPage, tabs: (StitchPage) -> StitchHostedPage?, bounds: CGRect, scale: CGFloat) throws {
        let count = try unsafe page.embeds(into: &embeds)
        if stage.frame != bounds { stage.frame = bounds }
        var seen: [StitchPage] = []
        for index in unsafe 0..<min(count, embeds.count) {
            let (id, x, y, width, height, clip, round, radii, opacity, zoom) = unsafe (
                embeds[index].tab, embeds[index].x, embeds[index].y, embeds[index].width, embeds[index].height, embeds[index].clip,
                embeds[index].round, embeds[index].radii, embeds[index].opacity, embeds[index].zoom
            )
            guard let tab = tabs(id) else { continue }
            seen.append(id)
            let kept = shown[id] ?? { let made = Shown(); shown[id] = made; return made }()
            let rounded = round.0 != 0 || round.1 != 0 || round.2 != 0 || round.3 != 0
            // A rounded embed is shown inside its rounded rectangle, with the largest radius its corners take.
            let radius = max(radii.0, radii.1, radii.2, radii.3, radii.4, radii.5, radii.6, radii.7)
            // The group is the rounded rectangle when there is one, else the whole stage, so its children keep stage coordinates.
            let box = rounded
                ? CGRect(x: CGFloat(round.0) / scale, y: CGFloat(round.1) / scale,
                         width: CGFloat(round.2 - round.0) / scale, height: CGFloat(round.3 - round.1) / scale)
                : bounds
            if kept.group.frame != box { kept.group.frame = box }
            kept.group.sublayerTransform = CATransform3DMakeTranslation(-box.minX, -box.minY, 0)
            kept.group.cornerRadius = rounded ? CGFloat(radius) / scale : 0
            kept.group.masksToBounds = rounded
            if kept.group.opacity != opacity { kept.group.opacity = opacity }
            kept.own.place(tab.surface, x: x, y: y, width: width, height: height, clip: clip, origin: (0, 0), scale: scale)
            // A pinch zoom scales the tab's surface and frames about its top left, inside the part shown: a point p of
            // the tab shows at k p + t.
            let (k, t) = (CGFloat(zoom.0), CGPoint(x: CGFloat(zoom.1) / scale, y: CGFloat(zoom.2) / scale))
            let top = (x: x - Int32(bitPattern: clip.x), y: y - Int32(bitPattern: clip.y))
            let tabOrigin = CGPoint(x: CGFloat(top.x) / scale, y: CGFloat(top.y) / scale)
            Self.transform(kept.own.image, to: CATransform3DScale(CATransform3DMakeTranslation(t.x, t.y, 0), k, k, 1))
            let listed = try unsafe min(tab.frames(into: &frames), frames.count)
            while kept.frames.count < listed {
                let piece = Piece()
                kept.frames.append(piece)
                kept.own.clip.addSublayer(piece.clip)
            }
            for (at, piece) in kept.frames.enumerated() {
                guard at < listed else { piece.clip.isHidden = true; continue }
                let (pointer, frameX, frameY, frameWidth, frameHeight, frameClip) = unsafe (
                    frames[at].surface, frames[at].x, frames[at].y, frames[at].width, frames[at].height, frames[at].clip
                )
                piece.clip.isHidden = false
                // A frame is placed in the tab's own pixels, which the embed puts at `x`, `y` of the stage, `top` of the
                // tab's clip that holds it.
                let surface = unsafe pointer.map { unsafe Unmanaged<IOSurface>.fromOpaque($0).takeUnretainedValue() }
                piece.place(surface, x: frameX, y: frameY, width: frameWidth, height: frameHeight, clip: frameClip, origin: top, scale: scale)
                let at = piece.clip.position
                let moved = CGPoint(x: (tabOrigin.x - at.x) * (1 - k) + t.x, y: (tabOrigin.y - at.y) * (1 - k) + t.y)
                Self.transform(piece.clip, to: CATransform3DScale(CATransform3DMakeTranslation(moved.x, moved.y, 0), k, k, 1))
            }
            // The element DevTools highlights, over the tab's frames, in its points from its top left.
            if let highlight = tab.highlight {
                if kept.group.sublayers?.last !== highlight { kept.group.addSublayer(highlight) }
                highlight.isGeometryFlipped = false
                let at = CGRect(x: CGFloat(x) / scale, y: CGFloat(y) / scale, width: CGFloat(width) / scale, height: CGFloat(height) / scale)
                if highlight.frame != at { highlight.frame = at }
            }
        }
        for tab in Set(shown.keys).subtracting(seen) {
            shown.removeValue(forKey: tab)?.group.removeFromSuperlayer()
        }
        if seen != order {
            stage.sublayers = seen.compactMap { shown[$0]?.group }
            order = seen
        }
    }

    private static func transform(_ layer: CALayer, to transform: CATransform3D) {
        if !CATransform3DEqualToTransform(layer.transform, transform) { layer.transform = transform }
    }

    /// Drops every layer: the page lists no tab any more.
    func reset() {
        shown.values.forEach { $0.group.removeFromSuperlayer() }
        shown = [:]
        order = []
    }
}
