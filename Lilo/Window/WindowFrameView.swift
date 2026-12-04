import AppKit

/// Distances from each window edge to the content hole, the content inset included.
struct ContentEdges: Equatable {
    var left: CGFloat
    var right: CGFloat
    var top: CGFloat
    var bottom: CGFloat

    static func uniform(_ inset: CGFloat) -> ContentEdges {
        ContentEdges(left: inset, right: inset, top: inset, bottom: inset)
    }
}

/// Pure frame geometry: four opaque bands tiling everything outside the content
/// hole, plus four corner squares carrying the concave rounded-corner bites.
/// Bottom-left-origin (CALayer) coordinates, matching `contentFrameRect()`.
struct WindowFrameGeometry: Equatable {
    var contentHole: CGRect
    var leftBand: CGRect
    var rightBand: CGRect
    var topBand: CGRect
    var bottomBand: CGRect
    var topLeftCorner: CGRect
    var topRightCorner: CGRect
    var bottomLeftCorner: CGRect
    var bottomRightCorner: CGRect
    /// Effective corner radius after clamping to the hole size.
    var cornerRadius: CGFloat

    init(size: CGSize, edges: ContentEdges, cornerRadius: CGFloat) {
        let hole = CGRect(
            x: edges.left,
            y: edges.bottom,
            width: max(0, size.width - edges.left - edges.right),
            height: max(0, size.height - edges.top - edges.bottom)
        )
        contentHole = hole
        leftBand = CGRect(x: 0, y: 0, width: hole.minX, height: size.height)
        rightBand = CGRect(x: hole.maxX, y: 0, width: max(0, size.width - hole.maxX), height: size.height)
        bottomBand = CGRect(x: hole.minX, y: 0, width: hole.width, height: hole.minY)
        topBand = CGRect(x: hole.minX, y: hole.maxY, width: hole.width, height: max(0, size.height - hole.maxY))

        let radius = max(0, min(cornerRadius, hole.width / 2, hole.height / 2))
        self.cornerRadius = radius
        bottomLeftCorner = CGRect(x: hole.minX, y: hole.minY, width: radius, height: radius)
        topLeftCorner = CGRect(x: hole.minX, y: hole.maxY - radius, width: radius, height: radius)
        bottomRightCorner = CGRect(x: hole.maxX - radius, y: hole.minY, width: radius, height: radius)
        topRightCorner = CGRect(x: hole.maxX - radius, y: hole.maxY - radius, width: radius, height: radius)
    }
}

/// Native opaque frame around the content (sidebar band, inset ring, rounded corners) as CALayers between content and chrome web views,
/// so color fades and the sidebar toggle stay compositor work instead of web-process raster and layout.
final class WindowFrameView: NSView {
    /// Matches `--chrome-overlay-boundary-radius` (`--radius-md`) in the chrome UI.
    static let contentCornerRadius: CGFloat = 10
    /// Matches the chrome sidebar slide: `--motion-duration-overlay` with `--motion-ease-standard`.
    static let toggleDuration: TimeInterval = 0.22
    static let toggleTiming = CAMediaTimingFunction(controlPoints: 0.4, 0, 0.2, 1)
    /// Matches the chrome sidebar's `background-color var(--motion-duration-overlay) var(--motion-ease-spring)` fade.
    static let colorFadeDuration: TimeInterval = 0.22
    private static let colorFadeTiming = CAMediaTimingFunction(controlPoints: 0.22, 1, 0.36, 1)

    private(set) var edges: ContentEdges
    private(set) var frameColor: CGColor?
    private var cornerPathRadius: CGFloat = -1

    private let leftBand = CALayer()
    private let rightBand = CALayer()
    private let topBand = CALayer()
    private let bottomBand = CALayer()
    private let topLeftCorner = CAShapeLayer()
    private let topRightCorner = CAShapeLayer()
    private let bottomLeftCorner = CAShapeLayer()
    private let bottomRightCorner = CAShapeLayer()
    /// The bar over the page in the page's color, from the content inset down to the hole: drawn here, it slides
    /// with the hole in the same transaction, and squares the hole's top corners in its own colors.
    private let barLayer = CAGradientLayer()
    private var barColors: [CGColor]?
    /// Film grain over the bands and bites for the Grain material, masked off the content hole: the window's only grain,
    /// which the chrome lets through as it does the glass, so one texture covers the frame. Built on first use.
    private var grainLayer: CALayer?
    private let grainMask = CAShapeLayer()

    private var bandLayers: [CALayer] { [leftBand, rightBand, topBand, bottomBand] }
    private var cornerLayers: [CAShapeLayer] { [topLeftCorner, topRightCorner, bottomLeftCorner, bottomRightCorner] }

    init(frame: NSRect, edges: ContentEdges) {
        self.edges = edges
        super.init(frame: frame)
        wantsLayer = true
        layerContentsRedrawPolicy = .never
        for band in bandLayers {
            band.isOpaque = true
            layer?.addSublayer(band)
        }
        for corner in cornerLayers {
            corner.fillRule = .evenOdd
            corner.masksToBounds = true
            layer?.addSublayer(corner)
        }
        barLayer.isHidden = true
        barLayer.startPoint = CGPoint(x: 0, y: 0.5)
        barLayer.endPoint = CGPoint(x: 1, y: 0.5)
        barLayer.cornerRadius = Self.contentCornerRadius
        barLayer.maskedCorners = [.layerMinXMaxYCorner, .layerMaxXMaxYCorner]
        layer?.addSublayer(barLayer)
        applyLayout(animated: false)
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    /// Click-through: the shield/zone routing decides chrome vs content, never this view.
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    /// Standalone sublayers don't inherit the backing scale from AppKit; without this the
    /// rasterized corner bites stay at 1x and blur on retina (and on display moves).
    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        let scale = unsafe window?.backingScaleFactor ?? 2
        cornerLayers.forEach { $0.contentsScale = scale }
    }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        applyLayout(animated: false)
    }

    /// Updates the content hole. Non-animated sets are cheap layer-frame writes
    /// (sidebar live-resize drag); animated runs the 220ms compositor-only curtain sweep.
    func setEdges(_ edges: ContentEdges, animated: Bool, completion: (() -> Void)? = nil) {
        self.edges = edges
        applyLayout(animated: animated, completion: completion)
    }

    /// Applies the frame color, fading from the current presentation value. The first
    /// set (bootstrap/default path, before any bridge message) is applied instantly, and so is
    /// each frame of a swipe, which already moves the color with the finger.
    func setFrameColor(_ color: NSColor, animated: Bool = true) {
        let cgColor = color.cgColor
        guard cgColor != frameColor else { return }
        let fade = animated && frameColor != nil
        frameColor = cgColor

        CATransaction.begin()
        if fade {
            CATransaction.setAnimationDuration(Self.colorFadeDuration)
            CATransaction.setAnimationTimingFunction(Self.colorFadeTiming)
        } else {
            CATransaction.setDisableActions(true)
        }
        bandLayers.forEach { $0.backgroundColor = cgColor }
        cornerLayers.forEach { $0.fillColor = cgColor }
        applyBarColors()
        CATransaction.commit()
    }

    /// The page's colors for the bar, left to right, or nil for none. They switch with the page, never fading.
    func setBarColors(_ colors: [CGColor]?) {
        guard colors != barColors else { return }
        barColors = colors
        let barWasHidden = barLayer.isHidden
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        if let colors { barLayer.colors = colors.count == 1 ? [colors[0], colors[0]] : colors }
        applyBarColors()
        // Only the mask's path depends on the bar: a full layout would cut a curtain sweep in flight short.
        if grainLayer != nil, barLayer.isHidden != barWasHidden {
            grainMask.path = grainMaskPath(WindowFrameGeometry(size: bounds.size, edges: edges, cornerRadius: Self.contentCornerRadius))
        }
        CATransaction.commit()
    }

    /// The bar shows, and squares the hole's top corners in its colors, only where the layout leaves room for one.
    private func applyBarColors() {
        let colors = barLayer.frame.height > 0 ? barColors : nil
        barLayer.isHidden = colors == nil
        topLeftCorner.fillColor = colors?.first ?? frameColor
        topRightCorner.fillColor = colors?.last ?? frameColor
    }

    /// Shows or hides the grain, fading with the frame color.
    func setGrain(_ visible: Bool) {
        guard visible != ((grainLayer?.opacity ?? 0) > 0) else { return }
        let grain = grainLayer ?? makeGrainLayer()
        CATransaction.begin()
        CATransaction.setAnimationDuration(Self.colorFadeDuration)
        CATransaction.setAnimationTimingFunction(Self.colorFadeTiming)
        grain.opacity = visible ? 1 : 0
        CATransaction.commit()
    }

    private func makeGrainLayer() -> CALayer {
        let grain = CALayer()
        if let tile = Self.grainTile() {
            // Half a point per noise pixel: one per Retina pixel.
            grain.backgroundColor = NSColor(patternImage: NSImage(cgImage: tile, size: NSSize(width: tile.width / 2, height: tile.height / 2))).cgColor
        }
        // Overlay, like the Space editor's previews (`grain.svg` with `background-blend-mode: overlay`).
        grain.compositingFilter = "overlayBlendMode"
        grain.opacity = 0
        grainMask.fillRule = .evenOdd
        grain.mask = grainMask
        layer?.addSublayer(grain)
        grainLayer = grain
        applyLayout(animated: false)
        return grain
    }

    /// Gray noise matching the previews' `grain.svg`: contrast 2.4 around mid-gray, at 42% alpha (premultiplied).
    private static func grainTile() -> CGImage? {
        let side = 320
        let white = (0..<side * side).map { _ in (Double.random(in: 0...1) + .random(in: 0...1) + .random(in: 0...1)) / 3 }
        var pixels = [UInt8](repeating: 0, count: side * side * 2)
        for y in 0..<side {
            for x in 0..<side {
                // Blended with its four neighbors, wrapping so the tile still repeats seamlessly: softer, like the SVG's fractal noise.
                let sample = { (dx: Int, dy: Int) in white[(y + dy + side) % side * side + (x + dx + side) % side] }
                let soft = (2 * sample(0, 0) + sample(-1, 0) + sample(1, 0) + sample(0, -1) + sample(0, 1)) / 6
                let gray = min(max(2.4 * soft - 0.7, 0), 1)
                let index = (y * side + x) * 2
                pixels[index] = UInt8(gray * 0.42 * 255)
                pixels[index + 1] = UInt8(0.42 * 255)
            }
        }
        guard let provider = CGDataProvider(data: Data(pixels) as CFData) else { return nil }
        return unsafe CGImage(
            width: side, height: side, bitsPerComponent: 8, bitsPerPixel: 16, bytesPerRow: side * 2,
            space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue),
            provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent
        )
    }

    private func applyLayout(animated: Bool, completion: (() -> Void)? = nil) {
        let geometry = WindowFrameGeometry(
            size: bounds.size,
            edges: edges,
            cornerRadius: Self.contentCornerRadius
        )
        updateCornerPathsIfNeeded(radius: geometry.cornerRadius)

        CATransaction.begin()
        if animated {
            CATransaction.setAnimationDuration(Self.toggleDuration)
            CATransaction.setAnimationTimingFunction(Self.toggleTiming)
        } else {
            CATransaction.setDisableActions(true)
            // Geometry is authoritative: drop any in-flight curtain animation so a window
            // resize or sidebar drag mid-toggle cannot leave layers gliding to stale frames.
            for sublayer in bandLayers + cornerLayers + [barLayer] {
                sublayer.removeAnimation(forKey: "position")
                sublayer.removeAnimation(forKey: "bounds")
            }
            grainMask.removeAnimation(forKey: "path")
        }
        if let completion { CATransaction.setCompletionBlock(completion) }
        leftBand.frame = geometry.leftBand
        rightBand.frame = geometry.rightBand
        topBand.frame = geometry.topBand
        bottomBand.frame = geometry.bottomBand
        topLeftCorner.frame = geometry.topLeftCorner
        topRightCorner.frame = geometry.topRightCorner
        bottomLeftCorner.frame = geometry.bottomLeftCorner
        bottomRightCorner.frame = geometry.bottomRightCorner
        let barBottom = geometry.contentHole.maxY
        let barHeight = max(0, bounds.height - MainWindowController.contentInset - barBottom)
        barLayer.frame = CGRect(x: geometry.contentHole.minX, y: barBottom, width: geometry.contentHole.width, height: barHeight)
        CATransaction.setDisableActions(true)
        applyBarColors()
        CATransaction.setDisableActions(!animated)
        if let grainLayer {
            grainLayer.frame = bounds
            grainMask.frame = bounds
            // Sweeps with the bands during a toggle.
            grainMask.path = grainMaskPath(geometry)
        }
        CATransaction.commit()
    }

    /// The hole is a rounded rect cut out of the whole view, and so is the bar when it shows.
    private func grainMaskPath(_ geometry: WindowFrameGeometry) -> CGPath {
        let path = CGMutablePath()
        path.addRect(bounds)
        path.addRoundedRect(in: geometry.contentHole, cornerWidth: geometry.cornerRadius, cornerHeight: geometry.cornerRadius)
        if !barLayer.isHidden { path.addRect(barLayer.frame) }
        return path
    }

    private func updateCornerPathsIfNeeded(radius: CGFloat) {
        guard radius != cornerPathRadius else { return }
        cornerPathRadius = radius
        // Circle center sits on the corner square's vertex diagonal to the hole corner.
        topLeftCorner.path = Self.cornerBitePath(radius: radius, circleCenter: CGPoint(x: radius, y: 0))
        topRightCorner.path = Self.cornerBitePath(radius: radius, circleCenter: CGPoint(x: 0, y: 0))
        bottomLeftCorner.path = Self.cornerBitePath(radius: radius, circleCenter: CGPoint(x: radius, y: radius))
        bottomRightCorner.path = Self.cornerBitePath(radius: radius, circleCenter: CGPoint(x: 0, y: radius))
    }

    /// Square minus the rounded-corner disk (even-odd fill, clipped to bounds): the
    /// concave "bite" that rounds one content corner.
    static func cornerBitePath(radius: CGFloat, circleCenter: CGPoint) -> CGPath {
        let path = CGMutablePath()
        path.addRect(CGRect(x: 0, y: 0, width: radius, height: radius))
        path.addEllipse(in: CGRect(
            x: circleCenter.x - radius,
            y: circleCenter.y - radius,
            width: radius * 2,
            height: radius * 2
        ))
        return path
    }
}
