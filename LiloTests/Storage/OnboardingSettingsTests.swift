import GRDB
import XCTest
@testable import Lilo

@MainActor
final class OnboardingSettingsTests: XCTestCase {
    private var path: String!

    override func setUpWithError() throws {
        path = NSTemporaryDirectory() + UUID().uuidString
        try FileManager.default.createDirectory(atPath: path, withIntermediateDirectories: true)
    }

    override func tearDown() { try? FileManager.default.removeItem(atPath: path) }

    private func makeStore() throws -> SettingsStore {
        let pool = try DatabasePool(path: path + "/global.db")
        try Migrations.migrateGlobal(pool)
        return SettingsStore(directory: URL(filePath: path), legacy: pool)
    }

    func testFreshInstallShowsOnboardingUntilCompleted() throws {
        let store = try makeStore()
        store.resolveOnboarding(freshInstall: true)
        XCTAssertTrue(store.shouldShowOnboarding)
        store.onboardingStep = 3
        store.resolveOnboarding(freshInstall: false)
        XCTAssertTrue(store.shouldShowOnboarding, "a later launch with spaces keeps an unfinished onboarding")
        store.completeOnboarding()
        XCTAssertFalse(store.shouldShowOnboarding)
        XCTAssertEqual(store.onboardingStep, 0)
    }

    func testExistingInstallIsMarkedCompleted() throws {
        let store = try makeStore()
        store.resolveOnboarding(freshInstall: false)
        XCTAssertFalse(store.shouldShowOnboarding)
        XCTAssertEqual(store.get("onboardingCompleted"), "true")
    }

    func testLoadErrorNeverShowsOnboarding() throws {
        // No settings table: moving the old settings in fails, as it does when the database cannot be loaded.
        let store = SettingsStore(directory: URL(filePath: path), legacy: try DatabasePool(path: path + "/global.db"))
        XCTAssertNotNil(store.initialLoadError)
        store.resolveOnboarding(freshInstall: true)
        XCTAssertFalse(store.shouldShowOnboarding)
    }
}
