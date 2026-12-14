import os
import WebKit
import XCTest
@testable import Lilo

@MainActor
final class WKEngineFactoryPageConfigurationTests: XCTestCase {
    func testTabsKeepFraudulentWebsiteWarningsAndLeaveScreenTimeToLilo() throws {
        let factory = WKEngineFactory()
        let tab = factory.createTab(configuration: .init(dataStore: factory.defaultDataStore()))
        defer { tab.teardown() }
        let features = (WKPreferences.self as AnyObject).perform(NSSelectorFromString("_internalDebugFeatures"))?.takeUnretainedValue() as? [NSObject]
        let screenTime = try XCTUnwrap(features?.first { $0.value(forKey: "key") as? String == "ScreenTimeEnabled" })
        let preferences = tab.wkWebView.configuration.preferences
        let isEnabled = NSSelectorFromString("_isEnabledForFeature:")
        typealias IsEnabled = @convention(c) (NSObject, Selector, AnyObject) -> ObjCBool

        XCTAssertTrue(preferences.isFraudulentWebsiteWarningEnabled, "Safe Browsing warnings are Lilo's only phishing and malware protection")
        XCTAssertFalse(unsafeBitCast(preferences.method(for: isEnabled), to: IsEnabled.self)(preferences, isEnabled, screenTime).boolValue,
                       "WebKit's own Screen Time client would duplicate Lilo's STWebpageController")
    }

    /// A tab built outside its extension's configuration (one restored before the extension loads) is still an extension page.
    func testAPageWithoutANativeConfigurationGetsTheNotificationAndLocationBridges() async throws {
        let factory = WKEngineFactory()
        factory.suppressWarmPool = true
        let tab = factory.createTab(configuration: .init(dataStore: factory.defaultDataStore()))
        defer { tab.teardown() }
        let webView = tab.wkWebView
        webView.loadHTMLString("<p>page</p>", baseURL: URL(string: "https://example.com/"))
        _ = await pollUntil { (try? await webView.evaluateJavaScript("document.readyState")) as? String == "complete" }

        for name in [NotificationBridge.messageHandlerName, GeolocationBridge.messageHandlerName, TabShareBridge.messageHandlerName] {
            let handler = try await webView.evaluateJavaScript(
                "typeof window.webkit?.messageHandlers?.\(name)?.postMessage", in: nil, contentWorld: PageWorld.bridgeWorld
            ) as? String
            XCTAssertEqual(handler, "function", name)
        }
        let notification = try await webView.evaluateJavaScript("typeof Notification.requestPermission") as? String
        XCTAssertEqual(notification, "function", "the page world sees Notification")
    }

    private func rendersNear60FPS(_ factory: WKEngineFactory, profileId: UUID? = nil) throws -> Bool {
        let tab = factory.createTab(configuration: .init(dataStore: factory.defaultDataStore(), profileId: profileId))
        defer { tab.teardown() }
        let features = (WKPreferences.self as AnyObject).perform(NSSelectorFromString("_experimentalFeatures"))?.takeUnretainedValue() as? [NSObject]
        let near60FPS = try XCTUnwrap(features?.first { $0.value(forKey: "key") as? String == WKFeatureFlags.near60FPSKey })
        let preferences = tab.wkWebView.configuration.preferences
        let isEnabled = NSSelectorFromString("_isEnabledForFeature:")
        typealias IsEnabled = @convention(c) (NSObject, Selector, AnyObject) -> ObjCBool
        return unsafeBitCast(preferences.method(for: isEnabled), to: IsEnabled.self)(preferences, isEnabled, near60FPS).boolValue
    }

    func testTabsRenderAtTheDisplaysRateUnlessTheUserTurnsItOff() throws {
        let factory = WKEngineFactory()
        XCTAssertFalse(try rendersNear60FPS(factory), "a page scrolling itself from requestAnimationFrame stutters at 60 fps on a 120 Hz display")

        factory.setFullRefreshRate(false)
        defer { factory.setFullRefreshRate(true) }
        XCTAssertTrue(try rendersNear60FPS(factory))

        factory.setFeatureFlagOverrides([WKFeatureFlags.near60FPSKey: false])
        defer { factory.setFeatureFlagOverrides([:]) }
        XCTAssertFalse(try rendersNear60FPS(factory), "an about:config override wins over the setting")
    }

    func testPowerConstrainedTabsRenderNear60FPS() throws {
        let factory = WKEngineFactory()
        factory.suppressWarmPool = true
        XCTAssertTrue(try rendersNear60FPS(factory), "Low Power Mode and thermal pressure halve continuous rendering work")
    }

    func testAgentsProfileTabsRenderNear60FPSWhateverTheSetting() throws {
        let factory = WKEngineFactory()
        let agents = UUID()
        factory.agentsProfileId = agents

        XCTAssertTrue(try rendersNear60FPS(factory, profileId: agents), "nobody watches an agent's page animate")
        XCTAssertFalse(try rendersNear60FPS(factory, profileId: UUID()))
        XCTAssertFalse(try rendersNear60FPS(factory), "a tab with no profile is not the agents'")
    }

    func testTabsUseSafarisCacheModel() throws {
        let pool = try XCTUnwrap(WKEngineFactory.contentProcessPool)
        let symbol = try XCTUnwrap(dlsym(UnsafeMutableRawPointer(bitPattern: -2), "WKContextGetCacheModel"))
        typealias GetCacheModel = @convention(c) (UnsafeRawPointer) -> UInt32
        XCTAssertEqual(unsafeBitCast(symbol, to: GetCacheModel.self)(Unmanaged.passUnretained(pool).toOpaque()), 2,
                       "an app's default cache model caps the HTTP disk cache at 75 MB")
    }

    func testUserAgentAdvertisesTheRunningSafariVersion() throws {
        let factory = WKEngineFactory()
        let tab = factory.createTab(configuration: .init(dataStore: factory.defaultDataStore()))
        defer { tab.teardown() }

        let name = try XCTUnwrap(tab.wkWebView.configuration.applicationNameForUserAgent)
        XCTAssertNotNil(name.wholeMatch(of: /Version\/\d+(\.\d+)+ Safari\/605\.1\.15/), name)
    }

    func testTrackingPreventionIsOffOnEveryStoreByDefault() {
        let factory = WKEngineFactory()
        let stores = [
            factory.createDataStore(persistent: true, identifier: TestProfileIds.next().uuidString),
            factory.createDataStore(persistent: false, identifier: nil),
            factory.defaultDataStore(),
        ]
        for store in stores {
            XCTAssertEqual(store.backingStore.value(forKey: "resourceLoadStatisticsEnabled") as? Bool, false, store.identifier)
        }
    }

    func testTrackingPreventionSettingReachesExistingStores() async {
        let factory = WKEngineFactory()
        let stores = [
            factory.createDataStore(persistent: true, identifier: TestProfileIds.next().uuidString),
            factory.createDataStore(persistent: false, identifier: nil),
            factory.defaultDataStore(),
        ]
        let enabled = { stores.map { $0.backingStore.value(forKey: "resourceLoadStatisticsEnabled") as? Bool } }

        factory.setTrackingPrevention(true)
        XCTAssertEqual(enabled(), [true, true, true])
        XCTAssertEqual(factory.createDataStore(persistent: false, identifier: nil).backingStore.value(forKey: "resourceLoadStatisticsEnabled") as? Bool, true)

        // Off lands once WebKit has cleared its statistics. The network process answers a store's clears
        // in order, so one sent after the factory's comes back once the factory's completion has run.
        factory.setTrackingPrevention(false)
        let clear = NSSelectorFromString("_clearResourceLoadStatistics:")
        for store in stores.map(\.backingStore) where store.responds(to: clear) {
            await withCheckedContinuation { (done: CheckedContinuation<Void, Never>) in
                let cleared: @convention(block) () -> Void = { done.resume() }
                store.perform(clear, with: cleared)
            }
        }
        XCTAssertEqual(enabled(), [false, false, false])
    }
}
