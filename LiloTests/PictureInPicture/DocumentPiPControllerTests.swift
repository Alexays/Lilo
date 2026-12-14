import AppKit
import WebKit
import XCTest
@testable import Lilo

@MainActor
final class DocumentPiPControllerTests: XCTestCase {
    private var factory: WKEngineFactory!
    private var controller: DocumentPiPController!

    /// A tab wired as the window controller wires it: the factory asks the controller, the tab hands it its popup.
    private func makeTab(origin: String = "https://example.com/", persistent: Bool = true) async -> WKWebViewTab {
        factory = WKEngineFactory()
        controller = DocumentPiPController()
        let tab = factory.createTab(configuration: .init(dataStore: factory.createDataStore(persistent: persistent, identifier: nil)))
        factory.documentPiPHandler = { [unowned self] _, size, activated in
            controller.prepare(tab, size: size, userActivated: activated, automatic: false)
        }
        tab.documentPiPWebViewProvider = { [unowned self] configuration, size in controller.open(configuration: configuration, size: size, opener: tab) }
        tab.wkWebView.loadHTMLString("<p>call</p>", baseURL: URL(string: origin))
        // The URL is set before the document commits: wait for this page's own content, or a commit could follow.
        _ = await pollUntil(timeout: 5) { (try? await tab.wkWebView.evaluateJavaScript("document.body?.textContent === 'call'")) as? Bool == true }
        addTeardownBlock { @MainActor [controller] in
            controller?.close()
            tab.teardown()
        }
        return tab
    }

    /// Asked as from a click: `evaluateJavaScript` runs with a user gesture, which a page needs to open its PiP window.
    private func requestWindow(_ tab: WKWebViewTab, width: Int = 300, height: Int = 356) async throws -> String? {
        _ = try await tab.wkWebView.evaluateJavaScript("""
            window.__state = undefined;
            documentPictureInPicture.requestWindow({ width: \(width), height: \(height) })
              .then(w => { window.__pip = w; window.__state = 'open'; }, e => { window.__state = e.name; });
            true
            """)
        var state: String?
        _ = await pollUntil(timeout: 5) {
            state = (try? await tab.wkWebView.evaluateJavaScript("window.__state")) as? String
            return state != nil
        }
        return state
    }

    func testThePanelJoinsEverySpaceAndFullScreenApps() {
        let opener = WKWebViewTab(configuration: WKWebViewConfiguration())
        let controller = DocumentPiPController()
        defer { controller.close(); opener.teardown() }

        let webView = controller.open(configuration: WKWebViewConfiguration(), size: NSSize(width: 300, height: 300), opener: opener)

        // Read before the run loop turns: the test host makes every window transient on each app update.
        let behavior = webView.window?.collectionBehavior ?? []
        XCTAssertTrue(behavior.contains(.canJoinAllSpaces), "\(behavior.rawValue)")
        XCTAssertTrue(behavior.contains(.fullScreenAuxiliary))
    }

    func testOnlyABlankMainFrameOpenTakesThePendingRequest() async throws {
        let tab = await makeTab()
        XCTAssertTrue(controller.prepare(tab, size: NSSize(width: 300, height: 300), userActivated: true, automatic: false))

        let opened = try await tab.wkWebView.evaluateJavaScript("window.open('https://example.org/ad', '_blank') !== null") as? Bool
        try await Task.sleep(nanoseconds: 300_000_000)

        XCTAssertNil(controller.webView, "a link or another frame's popup never lands in the PiP window")
        XCTAssertEqual(opened, false, "while a PiP request lifts the popup blocker, no other popup gets through")
    }

    func testTheRememberedCornerBelongsToTheDisplayNotItsModelName() throws {
        let screen = try XCTUnwrap(NSScreen.main)
        let number = try XCTUnwrap(screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)
        let uuid = try XCTUnwrap(CGDisplayCreateUUIDFromDisplayID(number.uint32Value)?.takeRetainedValue())
        let identifier = try XCTUnwrap(CFUUIDCreateString(nil, uuid) as String?)

        XCTAssertEqual(DocumentPiPController.frameKey(for: screen), "LiloDocumentPiPFrame." + identifier, "two monitors of one model are two displays")
    }

    // MARK: - Placement and controls

    func testSnapPicksTheNearestCorner() {
        let visible = NSRect(x: 0, y: 0, width: 1440, height: 900)

        let bottomRight = DocumentPiPController.snappedFrame(NSRect(x: 1200, y: 40, width: 200, height: 120), in: visible)
        let topLeft = DocumentPiPController.snappedFrame(NSRect(x: 40, y: 700, width: 200, height: 120), in: visible)

        XCTAssertEqual(bottomRight, NSRect(x: 1224, y: 16, width: 200, height: 120))
        XCTAssertEqual(topLeft, NSRect(x: 16, y: 764, width: 200, height: 120))
    }

    func testSnapKeepsTheFrameInsideTheScreen() {
        let visible = NSRect(x: 0, y: 25, width: 1440, height: 875)

        let snapped = DocumentPiPController.snappedFrame(NSRect(x: 1400, y: 10, width: 300, height: 200), in: visible)

        XCTAssertTrue(visible.contains(snapped), "\(snapped)")
    }

}
