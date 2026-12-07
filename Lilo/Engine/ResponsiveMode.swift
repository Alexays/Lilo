import AppKit

/// A responsive-design preview of one tab: the page lays out at a chosen CSS viewport size, drawn
/// scaled down to fit the window when it is larger, with an optional device pixel ratio and a
/// mobile user agent. Engine-neutral: each engine applies it its own way. Per tab and session only.
struct ResponsiveMode: Equatable {
    /// The CSS viewport the page sees, in points.
    var size: NSSize
    /// The device pixel ratio the page sees; 0 keeps the screen's.
    var deviceScaleFactor: CGFloat = 0
    /// A mobile user agent, so the page serves its phone layout.
    var mobileUserAgent = false

    /// Mirrors `--device-toolbar-room` in DeviceToolbar.svelte: the band the toolbar floats in, over the preview.
    static let toolbarRoom: CGFloat = 52
    static let margin: CGFloat = 12

    /// iPhone Safari freezes the OS token at 18_6; only `Version/` follows the release.
    static let mobileUserAgentString = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_6 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.2 Mobile/15E148 Safari/604.1"

    /// Where the preview sits in `bounds` (under the toolbar, centered across) and the zoom that keeps its CSS
    /// viewport at `size`: the drawn width over the chosen one, at most 1 so the page is never blown up.
    func layout(in bounds: NSRect) -> (frame: NSRect, zoom: CGFloat) {
        let room = NSRect(
            x: bounds.minX + Self.margin, y: bounds.minY + Self.margin,
            width: bounds.width - 2 * Self.margin, height: bounds.height - 2 * Self.margin - Self.toolbarRoom
        )
        guard size.width > 0, size.height > 0, room.width > 0, room.height > 0 else { return (bounds, 1) }
        let scale = min(1, room.width / size.width, room.height / size.height)
        let width = (size.width * scale).rounded(), height = (size.height * scale).rounded()
        let frame = NSRect(x: (room.midX - width / 2).rounded(), y: room.maxY - height, width: width, height: height)
        return (frame, width / size.width)
    }
}
