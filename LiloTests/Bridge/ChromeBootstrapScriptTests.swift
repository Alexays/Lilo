import XCTest
@testable import Lilo

@MainActor
final class ChromeBootstrapScriptTests: XCTestCase {
    func testBuildBootstrapScript_embedsSidebarWidth() {
        let script = MainWindowController.buildBootstrapScript(sidebarWidth: 320, windowBackgroundColor: "", tabLayout: .default)
        XCTAssertTrue(script.contains("320"), "source should contain sidebar width")
    }

    func testBuildBootstrapScript_embedsBackgroundColor() {
        let script = MainWindowController.buildBootstrapScript(sidebarWidth: 260, windowBackgroundColor: "#aabbcc", tabLayout: .default)
        XCTAssertTrue(script.contains("#aabbcc"), "source should contain background color")
    }

    func testBuildBootstrapScript_embedsInterfaceLocale() {
        let script = MainWindowController.buildBootstrapScript(sidebarWidth: 260, windowBackgroundColor: "", tabLayout: .default)
        XCTAssertTrue(script.contains("root.dataset.locale = '\(Localization.locale)'"))
    }
}
