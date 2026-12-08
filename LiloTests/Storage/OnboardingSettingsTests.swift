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
        SettingsStore(directory: URL(filePath: path))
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
        // A folder where the settings log goes cannot be read.
        try FileManager.default.createDirectory(atPath: path + "/settings.log", withIntermediateDirectories: true)
        let store = SettingsStore(directory: URL(filePath: path))
        XCTAssertNotNil(store.initialLoadError)
        store.resolveOnboarding(freshInstall: true)
        XCTAssertFalse(store.shouldShowOnboarding)
    }
}
