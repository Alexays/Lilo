import AppKit

/// A responsive-design preview of one tab: the page lays out at a chosen CSS viewport size, drawn
/// scaled down to fit the window when it is larger, with an optional device pixel ratio and a
/// mobile user agent. Per tab and session only: it is a developer tool, not a browsing mode.
struct ResponsiveMode: Equatable {
    /// The CSS viewport the page sees, in points.
    var size: NSSize
    /// The device pixel ratio the page sees; 0 keeps the screen's.
    var deviceScaleFactor: CGFloat = 0
    /// A mobile user agent, so the page serves its phone layout.
    var mobileUserAgent = false

    /// The presets Safari's Responsive Design Mode offers, plus common phones and tablets.
    static let presets: [(name: String, size: NSSize)] = [
        ("iPhone SE", NSSize(width: 375, height: 667)),
        ("iPhone 15", NSSize(width: 393, height: 852)),
        ("iPhone 15 Pro Max", NSSize(width: 430, height: 932)),
        ("iPad Mini", NSSize(width: 744, height: 1133)),
        ("iPad Pro 11\"", NSSize(width: 834, height: 1194)),
        ("iPad Pro 12.9\"", NSSize(width: 1024, height: 1366)),
        ("Laptop", NSSize(width: 1280, height: 800)),
        ("Desktop", NSSize(width: 1440, height: 900))
    ]

    /// The user agent of an iPhone on the current Safari, so a page's phone layout and its
    /// `navigator.userAgent` agree with the engine.
    static let mobileUserAgent = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1"
}
