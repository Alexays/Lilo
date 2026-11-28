import ScreenCaptureKit
import XCTest
@testable import Lilo

final class StitchDisplayMediaTests: XCTestCase {
    private let tab = UUID()
    private func key(_ id: UUID) -> UInt64? { id == tab ? 42 : nil }

    func testThePagesOptionsShapeThePickers() {
        var request = StitchDisplayMedia()
        XCTAssertEqual(request.selfTab, "exclude", "the calling tab is left out by default")
        XCTAssertEqual(request.systemModes, [.singleDisplay, .singleWindow])
        XCTAssertEqual(request.systemStyle, .none)
        XCTAssertFalse(request.offersSystemAudio, "no sound unless asked")

        request.selfBrowser = true
        XCTAssertEqual(request.selfTab, "include")
        request.preferCurrentTab = true
        XCTAssertEqual(request.selfTab, "prefer")

        request.audio = true
        XCTAssertTrue(request.offersSystemAudio)
        request.systemAudio = false
        XCTAssertFalse(request.offersSystemAudio, "systemAudio exclude offers no screen sound")

        request.preferredSurface = .monitor
        XCTAssertEqual(request.systemStyle, .display)
        request.preferredSurface = .window
        XCTAssertEqual(request.systemStyle, .window)

        request.excludesMonitors = true
        request.preferredSurface = .monitor
        XCTAssertEqual(request.systemModes, .singleWindow, "monitorTypeSurfaces exclude offers no screen")
        XCTAssertEqual(request.systemStyle, .none)
    }

    func testThePickBecomesTheSourceTheEngineShares() {
        var request = StitchDisplayMedia(audio: true)
        XCTAssertNil(request.grant(for: .cancel, tabKey: key, picked: nil), "a cancel refuses the page")
        XCTAssertNil(request.grant(for: .system(audio: true), tabKey: key, picked: nil), "a cancelled system picker refuses it")
        XCTAssertNil(request.grant(for: .tab(UUID()), tabKey: key, picked: nil), "a tab with no Stitch view is no source")

        XCTAssertEqual(request.grant(for: .tab(tab), tabKey: key, picked: nil), .init(surface: .browser, key: 42, audio: true))
        XCTAssertEqual(request.grant(for: .system(audio: true), tabKey: key, picked: (.display, 7)), .init(surface: .monitor, key: 7, audio: true))
        XCTAssertEqual(request.grant(for: .system(audio: false), tabKey: key, picked: (.display, 7)), .init(surface: .monitor, key: 7, audio: false))
        XCTAssertEqual(
            request.grant(for: .system(audio: true), tabKey: key, picked: (.window, 9)), .init(surface: .window, key: 9, audio: false),
            "a window shares no sound"
        )

        request.excludesMonitors = true
        XCTAssertNil(request.grant(for: .system(audio: true), tabKey: key, picked: (.display, 7)), "an excluded screen is never shared")
        request.audio = false
        XCTAssertEqual(request.grant(for: .tab(tab), tabKey: key, picked: nil), .init(surface: .browser, key: 42, audio: false))
    }
}
