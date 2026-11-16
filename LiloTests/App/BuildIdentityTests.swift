import WebKit
import XCTest
@testable import Lilo
import Sparkle

final class BuildIdentityTests: XCTestCase {
    /// The identities of the installed Lilo and of the owner's Debug builds: the Stitch trial never takes either.
    private let realIdentifiers = ["fr.arouillard.lilo", "fr.arouillard.lilo.debug"]
    private let realDataFolders = ["Lilo", "Lilo-Debug"]
    private let repository = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()

    @MainActor func testTheTrialKeepsClearOfARealLilosDataKeychainAndHelper() throws {
        let override = ProcessInfo.processInfo.environment["LILO_APP_SUPPORT_DIR"]
        unsetenv("LILO_APP_SUPPORT_DIR")
        defer { if let override { setenv("LILO_APP_SUPPORT_DIR", override, 1) } else { unsetenv("LILO_APP_SUPPORT_DIR") } }

        let identifier = BuildIdentity.appIdentifier
        XCTAssertTrue(identifier.hasPrefix("fr.arouillard.lilo.stitch-trial"), identifier)
        XCTAssertFalse(realIdentifiers.contains(identifier), identifier)
        let host = Bundle.main.bundleIdentifier ?? ""
        XCTAssertTrue(host.hasPrefix("fr.arouillard.lilo.stitch-trial."), host)
        XCTAssertFalse(realIdentifiers.contains(host), host)

        let folder = URL(fileURLWithPath: BuildIdentity.appSupportDirectory).lastPathComponent
        XCTAssertTrue(folder.hasPrefix("Lilo-Stitch-Trial"), folder)
        XCTAssertFalse(realDataFolders.contains(folder), folder)
        XCTAssertEqual(AgentControl.defaultSocketURL.deletingLastPathComponent().lastPathComponent, folder)

        XCTAssertEqual(PowerHelperIdentity.machService, identifier + ".power")
        // Every keychain service is named after the app identifier, so none is a real Lilo's item.
        for (file, service) in [("Extensions/GapAPI/IdentityBridgeHandler.swift", ".identity"), ("Tabs/FolderLock.swift", ".folder-lock"),
                                ("Engine/HTTPAuthKeychain.swift", ".http-auth")] {
            let source = try String(contentsOf: repository.appending(path: "Lilo/\(file)"), encoding: .utf8)
            XCTAssertTrue(source.contains("BuildIdentity.appIdentifier + \"\(service)\""), file)
        }

        setenv("LILO_APP_SUPPORT_DIR", "/tmp/lilo-elsewhere", 1)
        XCTAssertEqual(BuildIdentity.appSupportDirectory, "/tmp/lilo-elsewhere")

        // The app ships only its own launch daemon, the one PowerHelperIdentity registers.
        let daemons = Bundle.main.bundleURL.appending(path: "Contents/Library/LaunchDaemons")
        guard FileManager.default.fileExists(atPath: daemons.path) else { throw XCTSkip("the launch daemons ship only in the Xcode-built app") }
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: daemons.path), [PowerHelperIdentity.plistName])
    }

    /// Release is never built by the tests: its identity is read from the sources that make it.
    func testTheTrialsReleaseAndDebugIdentitiesAreNeverARealLilos() throws {
        let source = try String(contentsOf: repository.appending(path: "Lilo/App/BuildIdentity.swift"), encoding: .utf8)
        let literals = { (name: String) in
            source.split(separator: "\n").filter { $0.contains("static let \(name) = \"") }.map { $0.split(separator: "\"")[1] }.map(String.init)
        }
        XCTAssertEqual(literals("appIdentifier"), ["fr.arouillard.lilo.stitch-trial.debug", "fr.arouillard.lilo.stitch-trial"])
        XCTAssertEqual(literals("dataFolderName"), ["Lilo-Stitch-Trial-Debug", "Lilo-Stitch-Trial"])

        // project.pbxproj is what xcodebuild reads: one suffix per configuration, none of them a real Lilo's.
        let project = try String(contentsOf: repository.appending(path: "Lilo.xcodeproj/project.pbxproj"), encoding: .utf8)
        let suffixes = project.split(separator: "\n").filter { $0.contains("LILO_BUNDLE_ID_SUFFIX = ") }
            .map { $0.split(separator: "=")[1].trimmingCharacters(in: CharacterSet(charactersIn: " ;\"")) }
        XCTAssertEqual(suffixes.sorted(), [".stitch-trial", ".stitch-trial.debug"])
        let names = project.split(separator: "\n").filter { $0.contains("LILO_APP_NAME = ") }
        XCTAssertEqual(names.count, 2)
        XCTAssertTrue(names.allSatisfy { $0.contains("Lilo Stitch Trial") }, "\(names)")
        let daemons = try FileManager.default.contentsOfDirectory(atPath: repository.appending(path: "LiloPowerHelper").path).filter { $0.hasSuffix(".plist") }
        XCTAssertEqual(daemons.sorted(), ["fr.arouillard.lilo.stitch-trial.debug.power.plist", "fr.arouillard.lilo.stitch-trial.power.plist"])
        let makefile = try String(contentsOf: repository.appending(path: "Makefile"), encoding: .utf8)
        XCTAssertTrue(makefile.contains("LILO_BUNDLE_ID_SUFFIX=.stitch-trial.tests "), "make's test host keeps a trial identity")
    }

    /// No other app's link or file goes to the trial: it declares its handlers at rank None.
    func testTheTrialIsNeverChosenToOpenLinksOrFiles() {
        let info = Bundle.main.infoDictionary ?? [:]
        let documents = info["CFBundleDocumentTypes"] as? [[String: Any]] ?? []
        let schemes = info["CFBundleURLTypes"] as? [[String: Any]] ?? []
        XCTAssertFalse(documents.isEmpty || schemes.isEmpty)
        for handler in documents + schemes { XCTAssertEqual(handler["LSHandlerRank"] as? String, "None") }
        XCTAssertTrue((schemes.first?["CFBundleURLName"] as? String)?.hasPrefix("fr.arouillard.lilo.stitch-trial") == true)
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

    /// The Stitch chrome trial build never updates: no published release may replace it.
    func testTheTrialBuildHasNoUpdater() {
        let info = Bundle.main.infoDictionary ?? [:]
        XCTAssertEqual(info["SUEnableAutomaticChecks"] as? Bool, false)
        XCTAssertEqual(info["SUAutomaticallyUpdate"] as? Bool, false)
        XCTAssertEqual(info["SUPublicEDKey"] as? String, "")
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
