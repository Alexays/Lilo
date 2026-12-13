import Foundation
import LiloCore
import Stitch
@testable import Lilo

/// A stand-in chrome page for lilo-core's window `window`: the sidebar events lilo-core posts to it, in order.
@MainActor
final class ChromeEventTap {
    private let page: StitchPageRef
    private var received: [[String: Any]] = []
    private var pixels = [UInt8](repeating: 0, count: 4)

    init(window: Int) throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent("chrome-event-tap")
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        try Data("<!doctype html>".utf8).write(to: directory.appendingPathComponent("tap.html"))
        page = try StitchPageRef(
            context: StitchContextRef.acquire(), source: .file(directory: directory.path, entry: "tap.html"),
            scripts: [("tap.js", "window.__liloHost = { receive(message) { webkit.messageHandlers.tap.postMessage(message); } };")],
            // The process's first language and time zone, as every page's.
            channels: ["tap"], width: 1, height: 1, scale: 1, languages: [Locale.preferredLanguages.first ?? "en-US"],
            timeZone: TimeZone.current.identifier
        )
        try page.startClock()
        lilo_chrome_attach(UInt64(window), page.handle)
    }

    /// Every event received so far.
    var events: [[String: Any]] {
        // The host's calls run at a frame.
        _ = try? unsafe pixels.withUnsafeMutableBufferPointer { pixels in
            let target = unsafe StitchTarget(width: 1, height: 1, format: StitchFormat.bgra8, pixels: pixels.baseAddress, stride: 4, age: 0)
            return try unsafe page.draw(target, time: StitchPageRef.now)
        }
        try? unsafe page.takeMessages { _, json in
            if let event = try? JSONSerialization.jsonObject(with: Data(json)) as? [String: Any] { received.append(event) }
        }
        return received
    }

    /// The `tab` of every `tabUpdated` operation received so far, with its space.
    var tabUpdates: [(spaceId: String?, tab: [String: Any])] {
        events.flatMap { event in
            (event["operations"] as? [[String: Any]] ?? []).compactMap { operation in
                guard operation["kind"] as? String == "tabUpdated", let tab = operation["tab"] as? [String: Any] else { return nil }
                return (operation["spaceId"] as? String, tab)
            }
        }
    }
}
