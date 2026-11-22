import IOSurface
import QuartzCore
import StitchC

/// The page's retained layers (a scroll area's tiles, its stuck sticky boxes) as Core Animation layers over the frame's
/// surface: each tile an IOSurface the window server composites, so a scroll moves layers. The engine draws a scroll
/// area's new or changed tile into a free surface lent before the draw, which the layer then shows as it is; a tile it
/// drew into its own memory is copied, the rows the engine drew and those the surface written missed.
@MainActor
@safe final class ChromeHostLayers {
    private struct Key: Hashable {
        let area: UInt32
        let sticky: UInt32
    }

    private struct Size: Hashable {
        let width: Int
        let height: Int
    }

    private final class Tile {
        let layer = CALayer()
        var surface: IOSurface?
        /// Surfaces shown before, each with the rows from its top it misses: at most two.
        var spares: [(surface: IOSurface, missing: (UInt32, UInt32))] = []
        var address: UInt = 0
        var color: UInt32 = 0
        /// The shown surface was lent: the engine reads it in draws and captures until a draw moves the tile off it.
        var lent = false
    }

    private final class Kept {
        /// Clips to the port; `content` moves inside it.
        let clip = CALayer()
        let content = CALayer()
        var tiles: [UInt32: Tile] = [:]
        /// The alpha bytes of the mask shown, compared with each draw's: a mask is made again only when they change.
        var mask: [UInt8] = []
    }

    /// Over the view's layer, with its origin at the top left whatever the view's flip.
    private let stage = CALayer()
    private var kept: [Key: Kept] = [:]
    private var order: [Key] = []
    /// Surfaces off every layer, by size, kept locked so a draw writes those lent without a lock each; and those the
    /// window server may still read.
    private var pool: [Size: [IOSurface]] = [:]
    private var retired: [IOSurface] = []
    /// The free surfaces lent to the next draw, locked, by the address of their memory.
    private var lending: [UInt: IOSurface] = [:]
    /// The scroll areas' tile sizes at the last update, each with the number of its tiles that update redrew: what
    /// `lend` lends surfaces for.
    private var redrawn: [Size: Int] = [:]
    private var layers = unsafe [StitchHostLayer](repeating: StitchHostLayer(), count: 64)
    private var tiles = unsafe [StitchHostTile](repeating: StitchHostTile(), count: 256)
    /// The bytes the last update copied into surfaces, for the frame trace.
    private(set) var bytesCopied = 0
    var isEmpty: Bool { kept.isEmpty }
    /// Spare and pooled surfaces: what an idle view gives back with `releaseSpares`.
    var hasSpares: Bool { !pool.isEmpty || !lending.isEmpty || !retired.isEmpty || kept.values.contains { $0.tiles.values.contains { !$0.spares.isEmpty } } }

    init(root: CALayer) {
        stage.anchorPoint = .zero
        stage.frame = root.bounds
        stage.isGeometryFlipped = !root.contentsAreFlipped()
        root.addSublayer(stage)
    }

    isolated deinit { remove() }

    /// Takes the stage, its ports and tiles out of the tree and unlocks the pooled surfaces.
    func remove() {
        dropPool()
        stage.removeFromSuperlayer()
    }

    /// The bytes of every surface held: on layers, spare, pooled, lent, or still read by the window server.
    var surfaceBytes: Int {
        let shown = kept.values.flatMap { $0.tiles.values }.flatMap { [$0.surface].compactMap { $0 } + $0.spares.map(\.surface) }
        return (shown + pool.values.joined() + lending.values + retired).reduce(0) { $0 + $1.allocationSize }
    }

    /// Lends the next draw free surfaces of each scroll area's tile size, as many as the last draw redrew tiles of it,
    /// one to four: only those the window server stopped reading, as the engine may write any lent surface.
    func lend(page: StitchScriptPage) throws {
        for surface in retired where !surface.isInUse { keep(surface, locked: false) }
        retired.removeAll { !$0.isInUse }
        for surface in lending.values { keep(surface, locked: true) }
        lending = [:]
        guard !redrawn.isEmpty else { return }
        var lent: [IOSurface] = []
        for (size, tiles) in redrawn {
            for _ in 0..<min(max(tiles, 1), 4) {
                let surface = try take(size)
                lending[UInt(bitPattern: unsafe surface.baseAddress)] = surface
                lent.append(surface)
            }
        }
        try page.lendSurfaces(lent)
    }

    /// Lays out the layers of the page's last draw at `scale` device pixels per point, in the caller's transaction.
    func update(page: StitchScriptPage, bounds: CGRect, scale: CGFloat) throws {
        bytesCopied = 0
        redrawn = [:]
        let count = try unsafe page.hostLayers(into: &layers)
        if stage.frame != bounds { stage.frame = bounds }
        var seen: [Key] = []
        for index in unsafe 0..<min(count, layers.count) {
            let layer = unsafe layers[index]
            let (key, content, delta, port, tileRows, alpha) = unsafe (
                Key(area: layer.area, sticky: layer.sticky), layer.content, layer.delta, layer.port, Int(layer.tile_rows), layer.mask
            )
            seen.append(key)
            let kept = self.kept[key] ?? make(key)
            let frame = CGRect(
                x: CGFloat(port.0) / scale, y: CGFloat(port.1) / scale, width: CGFloat(port.2 - port.0) / scale, height: CGFloat(port.3 - port.1) / scale
            )
            if kept.clip.frame != frame { kept.clip.frame = frame }
            let origin = CGPoint(x: CGFloat(content.0 - delta.0 - port.0) / scale, y: CGFloat(content.1 - delta.1 - port.1) / scale)
            if kept.content.position != origin { kept.content.position = origin }
            unsafe mask(kept, alpha, width: Int(port.2 - port.0), height: Int(port.3 - port.1))
            let tiles = try lay(kept, index, width: Int(content.2 - content.0), height: Int(content.3 - content.1), tileRows: tileRows, page: page, scale: scale)
            // Sticky boxes, small and seldom drawn, stay in the engine's memory.
            if key.sticky == 0 { redrawn[Size(width: Int(content.2 - content.0), height: tileRows), default: 0] += tiles }
        }
        for key in Set(kept.keys).subtracting(seen) {
            guard let gone = kept.removeValue(forKey: key) else { continue }
            retire(gone)
            gone.clip.removeFromSuperlayer()
        }
        if seen != order {
            stage.sublayers = seen.compactMap { kept[$0]?.clip }
            order = seen
        }
    }

    /// Drops every layer and surface, turning the page's host layers off and on so it reads none of them again: its next
    /// draw lists its tiles whole.
    func reset(page: StitchScriptPage) throws {
        try page.setHostLayers(false)
        stage.sublayers = nil
        dropPool()
        (kept, order, retired, redrawn) = ([:], [], [], [:])
        try page.setHostLayers(true)
    }

    /// Gives back the surfaces only a scroll uses: the spares behind each tile and the pool.
    func releaseSpares() {
        for tile in kept.values.flatMap(\.tiles.values) { tile.spares = [] }
        dropPool()
        retired = []
    }

    private func dropPool() {
        for surface in Array(pool.values.joined()) + lending.values { unsafe surface.unlock(options: [], seed: nil) }
        (pool, lending) = ([:], [:])
    }

    /// Pools `surface`, locked, four per size at most.
    private func keep(_ surface: IOSurface, locked: Bool) {
        let size = Size(width: surface.width, height: surface.height)
        if pool[size, default: []].count < 4 {
            if !locked { unsafe surface.lock(options: [], seed: nil) }
            pool[size, default: []].append(surface)
        } else if locked {
            unsafe surface.unlock(options: [], seed: nil)
        }
    }

    private func make(_ key: Key) -> Kept {
        let made = Kept()
        made.clip.anchorPoint = .zero
        made.clip.masksToBounds = true
        made.content.anchorPoint = .zero
        made.clip.addSublayer(made.content)
        kept[key] = made
        return made
    }

    private func retire(_ kept: Kept) {
        for tile in kept.tiles.values { retired += [tile.surface].compactMap { $0 } + tile.spares.map(\.surface) }
    }

    /// The layer's mask, its alpha multiplying the layer over the port, made again only when its bytes change.
    private func mask(_ kept: Kept, _ alpha: UnsafePointer<UInt8>?, width: Int, height: Int) {
        guard let alpha = unsafe alpha else {
            if kept.clip.mask != nil { (kept.clip.mask, kept.mask) = (nil, []) }
            return
        }
        let count = width * height
        let mask = kept.clip.mask ?? CALayer()
        let bounds = CGRect(origin: .zero, size: kept.clip.bounds.size)
        if mask.frame != bounds { mask.frame = bounds }
        let same = kept.mask.count == count && kept.mask.withUnsafeBytes { unsafe memcmp($0.baseAddress, alpha, count) == 0 }
        guard kept.clip.mask == nil || !same else { return }
        kept.mask = unsafe Array(UnsafeBufferPointer(start: alpha, count: count))
        guard let provider = CGDataProvider(data: Data(kept.mask) as CFData), let image = unsafe CGImage(
            width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 8, bytesPerRow: width, space: CGColorSpaceCreateDeviceGray(),
            bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.alphaOnly.rawValue), provider: provider, decode: nil,
            shouldInterpolate: false, intent: .defaultIntent
        ) else { return }
        mask.anchorPoint = .zero
        mask.contents = image
        kept.clip.mask = mask
    }

    /// The kept tiles of `layer`. A tile drawn into a lent surface shows it; of one in the engine's memory, the rows the
    /// engine drew and those the surface written missed are copied into a surface the window server does not read. Either
    /// replaces the tile's surface: a new contents is what makes Core Animation show the change. Returns how many it
    /// replaced.
    private func lay(_ kept: Kept, _ layer: Int, width: Int, height: Int, tileRows: Int, page: StitchScriptPage, scale: CGFloat) throws -> Int {
        let listed = try unsafe page.hostTiles(layer: layer, into: &tiles)
        let size = CGSize(width: CGFloat(width) / scale, height: CGFloat(height) / scale)
        if kept.content.bounds.size != size { kept.content.bounds.size = size }
        var present = Set<UInt32>()
        var replaced = 0
        for listing in unsafe 0..<min(listed, tiles.count) {
            let tile = unsafe tiles[listing]
            let (number, kind, drawnRows, color, pointer) = unsafe (tile.index, tile.kind, tile.drawn, tile.color, tile.pixels)
            present.insert(number)
            let top = Int(number) * tileRows
            let rows = min(tileRows, height - top)
            let held: Tile
            if let tile = kept.tiles[number] {
                held = tile
            } else {
                held = Tile()
                held.layer.anchorPoint = .zero
                held.layer.contentsGravity = .topLeft
                held.layer.contentsScale = scale
                kept.content.addSublayer(held.layer)
                kept.tiles[number] = held
            }
            let frame = CGRect(x: 0, y: CGFloat(top) / scale, width: CGFloat(width) / scale, height: CGFloat(rows) / scale)
            if held.layer.frame != frame { held.layer.frame = frame }
            if kind == STITCH_HOST_TILE_SOLID.rawValue {
                guard held.surface != nil || held.color != color || held.layer.backgroundColor == nil else { continue }
                retired += [held.surface].compactMap { $0 } + held.spares.map(\.surface)
                (held.surface, held.spares, held.address, held.color, held.lent) = (nil, [], 0, color, false)
                held.layer.contents = nil
                held.layer.backgroundColor = Self.color(color)
                continue
            }
            guard let pixels = unsafe pointer else { continue }
            let address = UInt(bitPattern: pixels)
            if let lent = lending.removeValue(forKey: address) {
                unsafe lent.unlock(options: [], seed: nil)
                retired += [held.surface].compactMap { $0 } + held.spares.map(\.surface)
                (held.surface, held.spares, held.address, held.lent) = (lent, [], address, true)
                held.layer.backgroundColor = nil
                held.layer.contents = lent
                // A lent surface is a whole tile tall: the last tile, shorter, shows its top rows only.
                let shown = CGRect(x: 0, y: 0, width: 1, height: CGFloat(rows) / CGFloat(lent.height))
                if held.layer.contentsRect != shown { held.layer.contentsRect = shown }
                replaced += 1
                continue
            }
            if held.lent {
                // A draw writes no surface it was not lent: one still shown is unchanged.
                if held.address == address { continue }
                retired += [held.surface].compactMap { $0 }
                (held.surface, held.lent) = (nil, false)
            }
            let all = (UInt32(0), UInt32(rows))
            // The rows the surface shown misses; all when the pixels moved.
            let drawn = held.address != address || held.surface == nil ? all : drawnRows
            guard drawn.0 < drawn.1 else { continue }
            let union = { (missing: (UInt32, UInt32)) in missing.0 < missing.1 ? (min(missing.0, drawn.0), max(missing.1, drawn.1)) : drawn }
            held.spares = held.spares.map { ($0.surface, union($0.missing)) }
            // A spare the window server no longer reads, else a new one: two at most.
            let spare: (surface: IOSurface, missing: (UInt32, UInt32))
            if let at = held.spares.firstIndex(where: { !$0.surface.isInUse }) {
                spare = held.spares.remove(at: at)
                unsafe spare.surface.lock(options: [], seed: nil)
            } else {
                if held.spares.count >= 2 { retired.append(held.spares.removeFirst().surface) }
                spare = (try take(Size(width: width, height: rows)), all)
            }
            let (from, to) = (Int(spare.missing.0), Int(spare.missing.1))
            let surface = spare.surface
            for row in from..<to {
                unsafe (surface.baseAddress + row * surface.bytesPerRow).copyMemory(from: pixels + row * width * 4, byteCount: width * 4)
            }
            unsafe surface.unlock(options: [], seed: nil)
            bytesCopied += width * (to - from) * 4
            if let old = held.surface { held.spares.append((old, drawn)) }
            (held.surface, held.address) = (surface, address)
            held.layer.backgroundColor = nil
            held.layer.contents = surface
            let whole = CGRect(x: 0, y: 0, width: 1, height: 1)
            if held.layer.contentsRect != whole { held.layer.contentsRect = whole }
            replaced += 1
        }
        for (index, gone) in kept.tiles where !present.contains(index) {
            retired += [gone.surface].compactMap { $0 } + gone.spares.map(\.surface)
            gone.layer.removeFromSuperlayer()
            kept.tiles[index] = nil
        }
        return replaced
    }

    /// A free surface of `size`, locked.
    private func take(_ size: Size) throws -> IOSurface {
        if let at = pool[size]?.firstIndex(where: { !$0.isInUse }), let surface = pool[size]?.remove(at: at) { return surface }
        let surface = try ChromeView.makeSurface(width: size.width, height: size.height)
        unsafe surface.lock(options: [], seed: nil)
        return surface
    }

    /// A premultiplied 0xRRGGBBAA as a color.
    private static func color(_ rgba: UInt32) -> CGColor {
        let alpha = CGFloat(rgba & 0xff)
        guard alpha > 0 else { return CGColor(srgbRed: 0, green: 0, blue: 0, alpha: 0) }
        let channel = { (shift: UInt32) in CGFloat((rgba >> shift) & 0xff) / alpha }
        return CGColor(srgbRed: channel(24), green: channel(16), blue: channel(8), alpha: alpha / 255)
    }
}
