import Foundation

/// Captures open in the screenshot editor, by id, until the editor discards them.
@MainActor
enum ChromeUIResources {
    private static var screenshots: [String: Data] = [:]

    /// Holds `png` until `discardScreenshot(id:)` and returns the URL the editor names it by.
    static func publishScreenshot(_ png: Data) -> (id: String, url: URL) {
        let id = UUID().uuidString
        screenshots[id] = png
        // A fixed scheme and a UUID always parse.
        // swiftlint:disable:next force_unwrapping
        return (id, URL(string: "lilo-chrome://ui/screenshot/\(id).png")!)
    }

    static func screenshot(id: String) -> Data? { screenshots[id] }

    static func discardScreenshot(id: String) { screenshots[id] = nil }
}
