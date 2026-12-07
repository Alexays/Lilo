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

    /// Expected values are `spaceSurfaceHex` in lilo-ui/src/lib/sidebarTheme.ts, which the chrome's swatches and
    /// sidebar show, without and with Increase contrast: the twelve presets (profilesModel.ts PASTEL_COLORS), then custom colors.
    func testTheFrameColorMatchesThePageSidebarForEverySpaceColor() {
        let expected: [(space: String, light: String, dark: String, moreLight: String, moreDark: String)] = [
            ("#92a8ff", "#a9bcff", "#33408d", "#d5dfff", "#2f3b88"),
            ("#b39df4", "#c5b3ff", "#503885", "#dfd7ff", "#4c3380"),
            ("#f1a7a5", "#f6acaa", "#723435", "#ffd1cf", "#6c2f30"),
            ("#f4bb8c", "#f4bb8c", "#6b3b06", "#ffd4b1", "#693a04"),
            ("#e8d98f", "#e8d98f", "#524600", "#efe095", "#4e4200"),
            ("#9bd3b4", "#9bd3b4", "#195137", "#b3eccc", "#184f36"),
            ("#8fd5cf", "#8fd5cf", "#00504c", "#a2e9e3", "#004f4b"),
            ("#9ac7eb", "#9ac7eb", "#204a69", "#c4e4ff", "#1c4664"),
            ("#c3a5ea", "#d0b2f7", "#563a76", "#e9daff", "#523571"),
            ("#f0a8c8", "#f2aaca", "#6f3250", "#ffd5e7", "#6d314f"),
            ("#a7bcc7", "#adc2cd", "#384a53", "#cde3ee", "#34464f"),
            ("#c8ab98", "#d7b9a6", "#5b4232", "#f8d9c6", "#563e2e"),
            ("#1a3a8a", "#9ebeff", "#1a3a8a", "#d2e1ff", "#183787"),
            ("#000000", "#bebebe", "#000000", "#dcdcdc", "#000000"),
            ("#ffffff", "#ffffff", "#484848", "#ffffff", "#3a3a3a"),
            ("#ff0000", "#ffa89a", "#880000", "#ffd6cf", "#880000"),
            ("#0040ff", "#9dbeff", "#002dbe", "#d1e1ff", "#002dbe"),
            ("#aaee11", "#aaee11", "#354f00", "#acf017", "#324a00"),
        ]
        for (space, light, dark, moreLight, moreDark) in expected {
            let color = NSColor(cssHex: space)!
            XCTAssertEqual(color.sidebarBackgroundColor(prefersDark: false, increaseContrast: false).cssHexString, light, "\(space) light")
            XCTAssertEqual(color.sidebarBackgroundColor(prefersDark: true, increaseContrast: false).cssHexString, dark, "\(space) dark")
            XCTAssertEqual(color.sidebarBackgroundColor(prefersDark: false, increaseContrast: true).cssHexString, moreLight, "\(space) light, more contrast")
            XCTAssertEqual(color.sidebarBackgroundColor(prefersDark: true, increaseContrast: true).cssHexString, moreDark, "\(space) dark, more contrast")
        }
    }

    func testTheDefaultFrameColorIsItsOwnSurface() {
        let grey = MainWindowController.defaultSidebarCSSColor
        let derived = NSColor(cssHex: grey)!.sidebarBackgroundColor(prefersDark: MainWindowController.prefersDarkSidebarAppearance(), increaseContrast: false)
        XCTAssertEqual(grey, derived.cssHexString)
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
