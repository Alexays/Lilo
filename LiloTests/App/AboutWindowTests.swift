import AppKit
import XCTest
@testable import Lilo

@MainActor
final class AboutWindowTests: XCTestCase {
    private let stitch = AboutWindow.Engine(name: "Stitch", version: "0.1.0", commit: "3f72a1667ba137b7afbec10a69b29074b3f648da")
    private let webKit = AboutWindow.Engine(name: "WebKit", version: "22625.2.8.11.9")

    private func pointSize(_ label: NSTextField) -> CGFloat {
        (label.attributedStringValue.attribute(.font, at: 0, effectiveRange: nil) as? NSFont)?.pointSize ?? 0
    }

    func testTheNumeralsShowTheWholeVersionOnOneLineWithinTheContentWidth() {
        for version in ["0.21.0", "0.21.10", "1.0.0", "10.12.3", "1.0.0-beta.2", "10.12.13-beta.12"] {
            let label = AboutWindow.numerals(version, width: AboutWindow.contentWidth)
            XCTAssertEqual(label.stringValue, version)
            XCTAssertLessThanOrEqual(label.fittingSize.width, AboutWindow.contentWidth, version)
            XCTAssertEqual(label.accessibilityValue() as? String, "Version \(version)")
        }
        XCTAssertEqual(pointSize(AboutWindow.numerals("0.21.0", width: AboutWindow.contentWidth)), 116)
        XCTAssertEqual(pointSize(AboutWindow.numerals("10.12.3", width: AboutWindow.contentWidth)), 116)
    }

    func testALongVersionStepsDownOneSizeAtATime() {
        let version = "10.12.13-beta.12"
        XCTAssertLessThan(pointSize(AboutWindow.numerals(version, width: AboutWindow.contentWidth)), 116)
        let fullWidth = AboutWindow.numerals(version, width: .infinity).fittingSize.width
        XCTAssertGreaterThan(fullWidth, AboutWindow.contentWidth)
        XCTAssertEqual(pointSize(AboutWindow.numerals(version, width: fullWidth - 1)), 104)
    }

    func testTheCardHasOneRowPerEngineInTheBuild() {
        func rows(_ engines: [AboutWindow.Engine]) -> [[String]] {
            AboutWindow(version: "0.21.0", build: "44", engines: engines, copyright: "Copyright", open: { _ in })
                .card.arrangedSubviews.compactMap { $0 as? NSStackView }
                .map { $0.arrangedSubviews.compactMap { ($0 as? NSTextField)?.stringValue } }
        }
        XCTAssertEqual(rows([stitch, webKit]), [["Stitch", "0.1.0", "3f72a16"], ["WebKit", "22625.2.8.11.9"]])
        XCTAssertEqual(rows([stitch]), [["Stitch", "0.1.0", "3f72a16"]])
        XCTAssertEqual(rows([AboutWindow.Engine(name: "WebKit", version: "22625.2.8.11.9", note: "Lilo fork")]),
                       [["WebKit", "Lilo fork", "22625.2.8.11.9"]])
        let single = AboutWindow(version: "0.21.0", build: "44", engines: [stitch], copyright: "", open: { _ in })
        XCTAssertEqual(single.card.arrangedSubviews.count, 1, "no divider under the last row")
    }

    func testTheWindowIsAsTallAsItsRows() {
        let both = AboutWindow(version: "0.21.0", build: "44", engines: [stitch, webKit], copyright: "Copyright", open: { _ in })
        let one = AboutWindow(version: "0.21.0", build: "44", engines: [stitch], copyright: "Copyright", open: { _ in })
        let height = { (window: NSWindow) in window.contentRect(forFrameRect: window.frame).height }
        XCTAssertEqual(height(both), both.contentView?.fittingSize.height ?? 0, accuracy: 0.5, "space left under the rows")
        XCTAssertEqual(height(both) - height(one), both.card.fittingSize.height - one.card.fittingSize.height, accuracy: 0.5,
                       "a row less does not shorten the window by its height")
        XCTAssertLessThan(height(both), 480)
    }

    func testTheBuildDetailsNameEveryVersionTheFullCommitAndTheSystem() {
        let os = ProcessInfo.processInfo.operatingSystemVersion
        let details = AboutWindow.details(version: "0.21.0", build: "44", engines: [stitch, webKit])
        XCTAssertTrue(details.hasPrefix("Lilo 0.21.0 (44), Stitch 0.1.0 (3f72a1667ba137b7afbec10a69b29074b3f648da), WebKit 22625.2.8.11.9, macOS \(os.majorVersion).\(os.minorVersion)"), details)
        XCTAssertTrue(details.hasSuffix(" arm64"), details)
        XCTAssertEqual(AboutWindow.details(version: "1.0.0", build: "60", engines: [stitch]).components(separatedBy: ", ").count, 3)
    }

    func testTheBuildCarriesTheStitchCommit() throws {
        let commit = try XCTUnwrap(Bundle.main.object(forInfoDictionaryKey: "LiloStitchCommit") as? String)
        XCTAssertEqual(commit.count, 40)
        XCTAssertTrue(commit.allSatisfy(\.isHexDigit), commit)
    }

    func testEscapeAndCommandWCloseIt() {
        let window = AboutWindow(version: "0.21.0", build: "44", engines: [stitch], copyright: "", open: { _ in })
        func key(_ characters: String, _ keyCode: UInt16, _ flags: NSEvent.ModifierFlags) -> NSEvent {
            NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0, windowNumber: 0, context: nil,
                             characters: characters, charactersIgnoringModifiers: characters, isARepeat: false, keyCode: keyCode)!
        }
        XCTAssertTrue(window.performKeyEquivalent(with: key("\u{1b}", 53, [])))
        XCTAssertTrue(window.performKeyEquivalent(with: key("w", 13, .command)))
        XCTAssertFalse(window.performKeyEquivalent(with: key("w", 13, [])))
    }
}

