import WebKit
import XCTest
@testable import Lilo
import Sparkle

final class BuildIdentityTests: XCTestCase {
    /// The identities of the installed Lilo and of a main checkout's Debug builds.
    private let realIdentifiers = ["fr.arouillard.lilo", "fr.arouillard.lilo.debug"]
    private let realDataFolders = ["Lilo", "Lilo-Debug"]
    private let repository = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()

    private func read(_ path: String) throws -> String {
        try String(contentsOf: repository.appending(path: path), encoding: .utf8)
    }

    /// BuildIdentity's literals in source order: Debug, STITCH_TRIAL, Release.
    private func identityLiterals(_ name: String) throws -> [String] {
        try read("Lilo/App/BuildIdentity.swift").split(separator: "\n").filter { $0.contains("static let \(name) = \"") }
            .map { String($0.split(separator: "\"")[1]) }
    }

    /// The values project.pbxproj (what xcodebuild reads) gives a build setting, one per configuration that sets it.
    private func projectValues(_ setting: String) throws -> [String] {
        try read("Lilo.xcodeproj/project.pbxproj").split(separator: "\n").filter { $0.contains("\(setting) = ") }
            .map { $0.split(separator: "=")[1].trimmingCharacters(in: CharacterSet(charactersIn: " ;\"")) }.sorted()
    }

    /// The test host is never a real Lilo: neither the installed app's nor a main checkout's Debug data, keychain or helper.
    @MainActor func testTheTestHostKeepsClearOfARealLilosDataKeychainAndHelper() throws {
        let override = ProcessInfo.processInfo.environment["LILO_APP_SUPPORT_DIR"]
        unsetenv("LILO_APP_SUPPORT_DIR")
        defer { if let override { setenv("LILO_APP_SUPPORT_DIR", override, 1) } else { unsetenv("LILO_APP_SUPPORT_DIR") } }

        XCTAssertEqual(Bundle.main.bundleIdentifier, "fr.arouillard.lilo.stitch-trial.tests")
        let identifier = BuildIdentity.appIdentifier
        XCTAssertFalse(realIdentifiers.contains(identifier), identifier)
        let folder = URL(fileURLWithPath: BuildIdentity.appSupportDirectory).lastPathComponent
        XCTAssertFalse(realDataFolders.contains(folder), folder)
        XCTAssertEqual(AgentControl.defaultSocketURL.deletingLastPathComponent().lastPathComponent, folder)
        XCTAssertEqual(PowerHelperIdentity.machService, identifier + ".power")
        // Every keychain service is named after the app identifier, so none is a real Lilo's item.
        for (file, service) in [("Extensions/GapAPI/IdentityBridgeHandler.swift", ".identity"), ("Tabs/FolderLock.swift", ".folder-lock"),
                                ("Engine/HTTPAuthKeychain.swift", ".http-auth")] {
            XCTAssertTrue(try read("Lilo/\(file)").contains("BuildIdentity.appIdentifier + \"\(service)\""), file)
        }
        XCTAssertTrue(try read("Makefile").contains("LILO_BUNDLE_ID_SUFFIX=.stitch-trial.tests "), "make's test host")

        setenv("LILO_APP_SUPPORT_DIR", "/tmp/lilo-elsewhere", 1)
        XCTAssertEqual(BuildIdentity.appSupportDirectory, "/tmp/lilo-elsewhere")

        // The app ships only its own launch daemon, the one PowerHelperIdentity registers.
        let daemons = Bundle.main.bundleURL.appending(path: "Contents/Library/LaunchDaemons")
        guard FileManager.default.fileExists(atPath: daemons.path) else { throw XCTSkip("the launch daemons ship only in the Xcode-built app") }
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: daemons.path), [PowerHelperIdentity.plistName])
    }

    /// A Debug build of this branch never shares a main checkout's Debug profile.
    func testDebugBuildsTakeTheirOwnIdentity() throws {
        #if DEBUG
        XCTAssertEqual(BuildIdentity.appIdentifier, "fr.arouillard.lilo.stitch-trial.debug")
        XCTAssertEqual(BuildIdentity.dataFolderName, "Lilo-Stitch-Trial-Debug")
        #endif
        XCTAssertEqual(try identityLiterals("appIdentifier").first, "fr.arouillard.lilo.stitch-trial.debug")
        XCTAssertEqual(try identityLiterals("dataFolderName").first, "Lilo-Stitch-Trial-Debug")
        XCTAssertEqual(try projectValues("LILO_BUNDLE_ID_SUFFIX"), [".stitch-trial.debug"])
        XCTAssertTrue(try projectValues("LILO_APP_NAME").contains("Lilo Stitch Trial Debug"))
        XCTAssertTrue(try projectValues("EXCLUDED_SOURCE_FILE_NAMES")
            .contains("fr.arouillard.lilo.power.plist fr.arouillard.lilo.stitch-trial.power.plist"))
    }

    /// Release is what `make install` on main makes: the installed app's identifier, name, data, daemon, handlers and updates.
    func testReleaseKeepsTheInstalledAppsIdentity() throws {
        XCTAssertEqual(try identityLiterals("appIdentifier").last, "fr.arouillard.lilo")
        XCTAssertEqual(try identityLiterals("dataFolderName").last, "Lilo")
        // Release sets no suffix: only Debug's appears, and a test host's override comes from the command line.
        XCTAssertEqual(try projectValues("LILO_BUNDLE_ID_SUFFIX"), [".stitch-trial.debug"])
        XCTAssertEqual(try projectValues("LILO_APP_NAME"), ["Lilo", "Lilo Stitch Trial Debug"])
        XCTAssertTrue(try projectValues("EXCLUDED_SOURCE_FILE_NAMES")
            .contains("fr.arouillard.lilo.stitch-trial.debug.power.plist fr.arouillard.lilo.stitch-trial.power.plist"))
        let daemon = try read("LiloPowerHelper/fr.arouillard.lilo.power.plist")
        XCTAssertTrue(daemon.contains("<string>fr.arouillard.lilo.power</string>") && daemon.contains("<string>fr.arouillard.lilo</string>"))

        // Only the bundle identifier and the name differ between the test host's Info.plist and Release's.
        let info = Bundle.main.infoDictionary ?? [:]
        let documents = info["CFBundleDocumentTypes"] as? [[String: Any]] ?? []
        let schemes = info["CFBundleURLTypes"] as? [[String: Any]] ?? []
        XCTAssertEqual((documents + schemes).map { $0["LSHandlerRank"] as? String }, ["Default", "Default", "Alternate", "Default"])
        XCTAssertEqual(schemes.first?["CFBundleURLName"] as? String, "fr.arouillard.lilo.web")
        XCTAssertGreaterThanOrEqual((info["SUPublicEDKey"] as? String ?? "").count, 40)
        XCTAssertEqual(info["SUEnableAutomaticChecks"] as? Bool, true)
        XCTAssertEqual(info["SUAutomaticallyUpdate"] as? Bool, true)
    }

    /// `make release STITCH_TRIAL=1` measures beside the installed Lilo without touching it.
    func testTheTrialBuildKeepsClearOfARealLilo() throws {
        XCTAssertEqual(try identityLiterals("appIdentifier"), ["fr.arouillard.lilo.stitch-trial.debug", "fr.arouillard.lilo.stitch-trial", "fr.arouillard.lilo"])
        XCTAssertEqual(try identityLiterals("dataFolderName"), ["Lilo-Stitch-Trial-Debug", "Lilo-Stitch-Trial", "Lilo"])
        let script = try read("scripts/build-app.sh")
        for setting in ["LILO_BUNDLE_ID_SUFFIX=.stitch-trial ", "\"LILO_APP_NAME=Lilo Stitch Trial\"", "SPARKLE_PUBLIC_ED_KEY=\n",
                        "LILO_HANDLER_RANK=None ", "LILO_PDF_HANDLER_RANK=None ", "'SWIFT_ACTIVE_COMPILATION_CONDITIONS=$(inherited) STITCH_TRIAL'",
                        "\"EXCLUDED_SOURCE_FILE_NAMES=fr.arouillard.lilo.power.plist fr.arouillard.lilo.stitch-trial.debug.power.plist\"",
                        "STITCH_TRIAL=1 builds a release that is never installed."] {
            XCTAssertTrue(script.contains(setting), setting)
        }
        XCTAssertTrue(try read("Makefile").contains("@STITCH_TRIAL='$(STITCH_TRIAL)' scripts/build-app.sh release\n"))
        let daemon = try read("LiloPowerHelper/fr.arouillard.lilo.stitch-trial.power.plist")
        XCTAssertTrue(daemon.contains("<string>fr.arouillard.lilo.stitch-trial.power</string>") && daemon.contains("<string>fr.arouillard.lilo.stitch-trial</string>"))
        // Without a key AppDelegate makes no updater; the agent configuration writer has no caller.
        XCTAssertTrue(try read("Lilo/App/AppDelegate.swift").contains("let key = Bundle.main.object(forInfoDictionaryKey: \"SUPublicEDKey\")"))
        XCTAssertTrue(try read("Lilo/App/BrowserContext.swift").contains("#if !STITCH_TRIAL\n            // It reads and may rewrite"))
        XCTAssertTrue(try read("Lilo/Bridge/SettingsBridgeHandler.swift").contains("#if STITCH_TRIAL\n            // The trial build never writes"))
    }

    /// A swallowed exception corrupts the Swift runtime's state: the crash must be at the throw, with its backtrace.
    func testAnUncaughtExceptionCrashesTheAppWhereItIsThrown() {
        XCTAssertTrue(UserDefaults.standard.bool(forKey: "NSApplicationCrashOnExceptions"))
    }

    /// Sparkle's updater refuses to start, so no build would ever check for updates, when a signed feed lacks this pair.
    func testASignedUpdateFeedAlsoVerifiesUpdatesBeforeExtraction() {
        let info = Bundle.main.infoDictionary ?? [:]
        XCTAssertEqual(info["SURequireSignedFeed"] as? Bool, true)
        XCTAssertEqual(info["SUVerifyUpdateBeforeExtraction"] as? Bool, true)
    }

    /// A cached `releases/latest` redirect would hand an update check the previous release's appcast.
    func testEachUpdateCheckAsksForTheFeedAfresh() throws {
        let feed = try XCTUnwrap(Bundle.main.object(forInfoDictionaryKey: "SUFeedURL") as? String)
        let delegate = try XCTUnwrap(NSApp.delegate as? AppDelegate)
        let updater = SPUUpdater(hostBundle: .main, applicationBundle: .main, userDriver: SPUStandardUserDriver(hostBundle: .main, delegate: nil), delegate: nil)
        let url = try XCTUnwrap(delegate.feedURLString(for: updater))
        XCTAssertTrue(url.hasPrefix(feed + "?check="), url)
    }

    /// The sidebar's Restart runs Sparkle's install block; taking it also keeps Sparkle's own alert away.
    @MainActor func testADownloadedUpdateWaitsForTheSidebarsRestart() async throws {
        let delegate = try XCTUnwrap(NSApp.delegate as? AppDelegate)
        defer { delegate.readyUpdate = nil }
        let updater = SPUUpdater(hostBundle: .main, applicationBundle: .main, userDriver: SPUStandardUserDriver(hostBundle: .main, delegate: nil), delegate: nil)
        var installed = false
        let database = try TemporaryProfileDatabase()
        addTeardownBlock { database.tearDown() }
        let settingsStore = SettingsStore(dbPool: database.pool)
        defer { withExtendedLifetime(settingsStore) {} }
        let sitePermissions = SitePermissionStore(dbPool: database.pool)
        let handler = SettingsBridgeHandler(
            settingsStore: settingsStore, sitePermissionStoreProvider: { sitePermissions },
            zoomStoreProvider: { nil }, historyStoreProvider: { nil }, extensionRegistryProvider: { nil },
            dataStoreProvider: { nil }, context: nil, bridgeRouter: BridgeRouter()
        )
        func send(_ action: String) async throws {
            XCTAssertTrue(handler.handledActions.contains(action), "the router only delivers declared actions")
            _ = await handler.handle(message: try XCTUnwrap(BridgeMessage(dictionary: ["action": action, "payload": [:]])))
        }

        XCTAssertTrue(delegate.updater(updater, willInstallUpdateOnQuit: .empty(), immediateInstallationBlock: { installed = true }))
        try await send("installUpdate")
        XCTAssertTrue(installed)

        try await send("dismissUpdate")
        XCTAssertNil(delegate.readyUpdate)
    }
}
