import AppKit
import XCTest
@testable import Lilo

@MainActor
final class WindowChromeColorTests: XCTestCase {
    private var browserContext: TemporaryBrowserContext!

    override func setUp() async throws {
        try await super.setUp()
        browserContext = try await TemporaryBrowserContext()
    }

    override func tearDown() {
        browserContext.tearDown()
        browserContext = nil
        super.tearDown()
    }

    private func launchedController() -> MainWindowController {
        let controller = MainWindowController(context: browserContext.context)
        // Startup is skipped under XCTest: its first sidebar step runs by hand.
        controller.contentContainerView = NSView()
        controller.window?.contentView?.addSubview(controller.contentContainerView)
        controller.restoreWindowChromeState()
        return controller
    }

    /// Expected values are `--sidebar-bg` from deriveSidebarThemeVariables in lilo-ui/src/lib/sidebarTheme.ts.
    func testTheFrameColorMatchesThePageSidebarForEverySpaceColor() {
        let expected: [(space: String, light: String, dark: String)] = [
            ("#000000", "#eaeaea", "#222222"),
            ("#20242e", "#eaeaec", "#212224"),
            ("#ffffff", "#eaeaea", "#222222"),
            ("#fff4cc", "#eceae6", "#23221c"),
            ("#e2daf1", "#ebeaec", "#222124"),
            ("#44dd77", "#e2eee4", "#132718"),
            ("#aaee11", "#e7ede0", "#1c2511"),
            ("#ff0000", "#f7e6e3", "#321a17"),
            ("#0040ff", "#e4ebf8", "#182134"),
            ("#4a90d9", "#e4ebf4", "#18232e"),
            ("#ff00ff", "#f2e6f1", "#2c1b2b"),
            ("#f0a8c8", "#f0e8eb", "#291e23"),
            ("#c3a5ea", "#ece9f1", "#241f2a"),
            ("#f4bb8c", "#f0e9e4", "#282019"),
            ("#9bd3b4", "#e6ece9", "#1c241f"),
            ("#8fd5cf", "#e5eceb", "#1a2423"),
        ]
        for (space, light, dark) in expected {
            let color = NSColor(cssHex: space)!
            XCTAssertEqual(color.sidebarBackgroundColor(prefersDark: false).cssHexString, light, "\(space) light")
            XCTAssertEqual(color.sidebarBackgroundColor(prefersDark: true).cssHexString, dark, "\(space) dark")
        }
    }

    func testTheDefaultFrameColorIsTheDerivedGrey() {
        let derived = NSColor(cssHex: "#808080")!.sidebarBackgroundColor(prefersDark: MainWindowController.prefersDarkSidebarAppearance())
        XCTAssertEqual(MainWindowController.defaultSidebarCSSColor, derived.cssHexString)
    }

    func testANewColorReachesEveryPaneOfTheSplit() throws {
        let context = browserContext.context
        let space = try context.spaceManager!.createSpace(name: "S", profileId: try context.profileManager!.createProfile(name: "P").id)
        let window = makeTestWindow(context, showing: space.id)
        window.contentContainerView.wantsLayer = true
        window.didCompleteSessionRestore = true
        let first = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "about:blank")))
        let second = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "about:blank"), activate: false))
        window.splitTab(second.id, at: first.id, vertical: false, before: false)
        XCTAssertEqual(window.displayedTabIds, [first.id, second.id])

        window.applyWindowChromeColors("#841b23")
        // Its persistence would land in the next test's first-frame cache.
        window.pendingWindowBackgroundPersistWork?.cancel()

        let colors = try [first.id, second.id].map { try XCTUnwrap(window.tabManager.engineTab(for: $0)).wkWebView.underPageBackgroundColor }
        XCTAssertEqual(colors[0], colors[1], "the pane out of focus shows the new color under its page too")
    }

    /// The gap between split panes paints the frame's color: the Space color on solid, its glass wash on glass.
    func testSplitDividersTakeTheFrameColorOnGlassAndSolid() throws {
        let context = browserContext.context
        let space = try context.spaceManager!.createSpace(name: "S", profileId: try context.profileManager!.createProfile(name: "P").id)
        let window = makeTestWindow(context, showing: space.id)
        window.didCompleteSessionRestore = true
        let first = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "about:blank")))
        let second = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "about:blank"), activate: false))
        window.splitTab(second.id, at: first.id, vertical: false, before: false)
        window.applyWindowChromeColors("#841b23")
        // Its persistence would land in the next test's first-frame cache.
        window.pendingWindowBackgroundPersistWork?.cancel()

        let divider = try XCTUnwrap(window.splitPanes.dividers.values.first)
        // Sublayer 0 is the gap's fill, 2 the first corner bite; a shape layer paints with fillColor.
        func paintedColor(_ index: Int) -> NSColor? {
            guard let layer = divider.layer?.sublayers?[index] else { return nil }
            return ((layer as? CAShapeLayer)?.fillColor ?? layer.backgroundColor).flatMap(NSColor.init(cgColor:))
        }
        func assertFrameColor(_ expected: NSColor, _ label: String, file: StaticString = #filePath, line: UInt = #line) {
            for index in [0, 2] {
                let color = paintedColor(index)
                XCTAssertEqual(color?.cssHexString, expected.cssHexString, "\(label) layer \(index)", file: file, line: line)
                XCTAssertEqual(color?.alphaComponent ?? -1, expected.alphaComponent, accuracy: 0.001, "\(label) layer \(index)", file: file, line: line)
            }
        }

        let spaceColor = try XCTUnwrap(NSColor(cssHex: "#841b23"))
        assertFrameColor(spaceColor, "solid")
        window.applyWindowMaterial("glass")
        assertFrameColor(spaceColor.withAlphaComponent(0.06), "glass")
        window.applyWindowMaterial("solid")
        assertFrameColor(spaceColor, "solid again")
    }

    func testTheFirstFrameAfterAnAppearanceSwitchKeepsTheNewAppearance() async throws {
        let keys = ["cachedWindowBgColor", "cachedWindowBgColor.light", "cachedWindowBgColor.dark"]
        let saved = keys.map { UserDefaults.lilo.object(forKey: $0) }
        let savedAppearance = NSApp.appearance
        defer {
            for (key, value) in zip(keys, saved) { UserDefaults.lilo.set(value, forKey: key) }
            NSApp.appearance = savedAppearance
        }
        keys.forEach(UserDefaults.lilo.removeObject(forKey:))

        NSApp.appearance = NSAppearance(named: .aqua)
        let lightColor = "#d8e4f0"
        let lightLaunch = launchedController()
        lightLaunch.applyWindowChromeColors(lightColor)
        // The color persists once it settles, half a second later.
        await pollUntil { UserDefaults.lilo.string(forKey: "cachedWindowBgColor.light") == lightColor }
        lightLaunch.window?.close()

        // macOS switched to dark while Lilo was closed.
        NSApp.appearance = NSAppearance(named: .darkAqua)
        let relaunched = launchedController()

        XCTAssertNotEqual(relaunched.window?.backgroundColor.cssHexString, lightColor, "a light sidebar color in dark mode")
        XCTAssertEqual(relaunched.window?.backgroundColor.cssHexString, MainWindowController.defaultSidebarBackgroundColor().cssHexString)
        relaunched.window?.close()

        NSApp.appearance = NSAppearance(named: .aqua)
        XCTAssertEqual(launchedController().window?.backgroundColor.cssHexString, lightColor, "back in light mode, the light color is still cached")
    }

    /// The database keeps the last color of either appearance: a first launch in the other one keeps its default.
    func testTheDatabaseColorOfTheOtherAppearanceNeverPaintsALaunch() async throws {
        let keys = ["cachedWindowBgColor", "cachedWindowBgColor.light", "cachedWindowBgColor.dark"]
        let saved = keys.map { UserDefaults.lilo.object(forKey: $0) }
        let savedAppearance = NSApp.appearance
        defer {
            for (key, value) in zip(keys, saved) { UserDefaults.lilo.set(value, forKey: key) }
            NSApp.appearance = savedAppearance
        }
        keys.forEach(UserDefaults.lilo.removeObject(forKey:))
        browserContext.context.settingsStore!.windowBackgroundColor = "#d8e4f0"

        // Lilo was only ever used in light mode; macOS is dark now.
        NSApp.appearance = NSAppearance(named: .darkAqua)
        let relaunch = BrowserContext(appSupportDirectory: browserContext.context.appSupportDirectory, makeProfileId: { TestProfileIds.next() })
        try await relaunch.bootstrap()
        let controller = MainWindowController(context: relaunch)
        controller.contentContainerView = NSView()
        controller.contentContainerView.wantsLayer = true
        controller.window?.contentView?.addSubview(controller.contentContainerView)
        controller.restoreWindowChromeState()
        await controller.setupDatabase()
        controller.reconcileBootstrapCacheWithDB()

        let dark = MainWindowController.defaultSidebarBackgroundColor()
        XCTAssertEqual(controller.window?.backgroundColor.cssHexString, dark.cssHexString)
        XCTAssertEqual(controller.currentContentSurfaceColor.cssHexString, dark.contentSurfaceColor.cssHexString, "under the first page")
        XCTAssertNil(UserDefaults.lilo.string(forKey: "cachedWindowBgColor.dark"))
    }
}
