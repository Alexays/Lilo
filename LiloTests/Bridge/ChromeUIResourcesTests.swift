import IOSurface
import XCTest
@testable import Lilo

/// The images the host makes for the chrome reach its page through the page's loader and show decoded.
@MainActor
final class ChromeUIResourcesTests: XCTestCase {
    /// A red square as PNG.
    private static let png: Data = {
        let image = NSImage(size: NSSize(width: 16, height: 16), flipped: false) { rect in
            NSColor.red.setFill()
            rect.fill()
            return true
        }
        // swiftlint:disable:next force_unwrapping
        return NSBitmapImageRep(data: image.tiffRepresentation!)!.representation(using: .png, properties: [:])!
    }()

    func testScreenshotCaptureShowsUntilDiscarded() async throws {
        let capture = ChromeUIResources.publishScreenshot(Self.png)
        let shown = try await show(capture.url.absoluteString)
        XCTAssertTrue(shown.loaded)
        XCTAssertTrue(shown.painted, "the capture loaded but painted nothing in its box")
        ChromeUIResources.discardScreenshot(id: capture.id)
        let discarded = try await show(capture.url.absoluteString)
        XCTAssertFalse(discarded.loaded, "a discarded capture still loads")
    }

    func testDownloadFileIconShows() async throws {
        let shown = try await show("lilo-chrome://ui/file-icon/pdf")
        XCTAssertTrue(shown.loaded)
        XCTAssertTrue(shown.painted, "the file icon loaded but painted nothing in its box")
    }

    func testConversationImageShowsFromAnOpenProjectOnly() async throws {
        let project = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        try FileManager.default.createDirectory(at: project, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: project) }
        let file = project.appending(path: "shot.png")
        try Self.png.write(to: file)
        let url = "lilo-chrome://ui/conversation-file/" + (file.path.addingPercentEncoding(withAllowedCharacters: .alphanumerics) ?? "")
        // Conversations other tests opened may hold the temporary folder itself.
        let roots = ChromeUIResources.conversationRoots
        ChromeUIResources.conversationRoots = []
        defer { ChromeUIResources.conversationRoots = roots }
        let outside = try await show(url)
        XCTAssertFalse(outside.loaded, "an image outside every open project loads")

        let root = project.standardizedFileURL.resolvingSymlinksInPath().path
        ChromeUIResources.conversationRoots.insert(root)
        let shown = try await show(url)
        XCTAssertTrue(shown.loaded)
        XCTAssertTrue(shown.painted, "the conversation image loaded but painted nothing in its box")
    }

    func testPasswordManagerLogoShows() async throws {
        let shown = try await show("lilo-chrome://ui/password-managers/nngceckbapebfimnlniiiahkandclblb.png")
        XCTAssertTrue(shown.loaded)
        XCTAssertTrue(shown.painted, "the logo loaded but painted nothing in its box")
        let missing = try await show("lilo-chrome://ui/password-managers/missing.png")
        XCTAssertFalse(missing.loaded)
    }

    /// Boots the chrome bundle, hides all of it, and shows `url` as a 64 px image at its top left: whether the image loaded,
    /// and whether its box then holds painted pixels while a box beside it stays empty.
    private func show(_ url: String) async throws -> (loaded: Bool, painted: Bool) {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let chrome = ChromeView(frame: NSRect(x: 0, y: 0, width: 400, height: 300))
        try XCTUnwrap(window.contentView).addSubview(chrome)
        defer {
            chrome.close()
            window.orderOut(nil)
        }
        var mounted = false
        var loaded: Bool?
        chrome.onMessage = { json in
            guard let message = try? JSONSerialization.jsonObject(with: json) as? [String: Any] else { return }
            let payload = message["payload"] as? [String: Any]
            if message["action"] as? String == "probeImage" { loaded = payload?["loaded"] as? Bool }
            if payload?["event"] as? String == "chromeMounted" { mounted = true }
        }
        let probe = """
            (() => {
              const host = window.__liloHost, receive = host.receive;
              host.receive = (message) => {
                if (message?.event !== "probeImage") return receive(message);
                const style = document.createElement("style");
                style.textContent = "html, body { background: transparent !important } body > :not(.probe) { visibility: hidden !important }";
                document.head.append(style);
                const image = document.createElement("img");
                image.className = "probe";
                image.style.cssText = "position: fixed; left: 0; top: 0; width: 64px; height: 64px";
                const post = (loaded) => webkit.messageHandlers.lilo.postMessage({ action: "probeImage", payload: { loaded } });
                image.onload = () => post(true);
                image.onerror = () => post(false);
                image.src = message.url;
                document.body.append(image);
              };
            })();
            """
        try chrome.load(bootstrap: MainWindowController.buildBootstrapScript(sidebarWidth: 260, windowBackgroundColor: "", tabLayout: .default) + probe)
        window.orderFrontRegardless()
        let booted = await pollUntil { mounted }
        XCTAssertTrue(booted, "the bundle never mounted")
        chrome.deliver("receive", json: try JSONSerialization.data(withJSONObject: ["event": "probeImage", "url": url]))
        let answered = await pollUntil { loaded != nil }
        XCTAssertTrue(answered, "the image neither loaded nor failed")
        guard loaded == true else { return (false, false) }
        let scale = Int(window.backingScaleFactor)
        // Whether any pixel of the 64 px box at `left` is not transparent.
        func drawn(left: Int) -> Bool {
            guard let surface = chrome.layer?.contents as? IOSurface else { return false }
            surface.lock(options: .readOnly, seed: nil)
            defer { surface.unlock(options: .readOnly, seed: nil) }
            let pixels = unsafe surface.baseAddress.assumingMemoryBound(to: UInt8.self)
            return (0..<64 * scale).contains { y in
                (left * scale..<(left + 64) * scale).contains { x in unsafe pixels[y * surface.bytesPerRow + x * 4 + 3] != 0 }
            }
        }
        let painted = await pollUntil { drawn(left: 0) }
        XCTAssertFalse(drawn(left: 200), "the hidden chrome still paints: the image's box proves nothing")
        return (true, painted)
    }
}
