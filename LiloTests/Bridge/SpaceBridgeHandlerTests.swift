import AppKit
import XCTest
@testable import Lilo

@MainActor
final class SpaceBridgeHandlerTests: XCTestCase {
    func testUpdatingAnUnknownSpaceCreatesNoProfile() async throws {
        let browserContext = try await TemporaryBrowserContext()
        defer { browserContext.tearDown() }
        let context = browserContext.context
        let window = MainWindowController(context: context)
        let profileCount = context.profileManager!.profiles.count

        window.receiveSpaceAction("updateSpace", try JSONSerialization.data(withJSONObject: [
            "action": "updateSpace", "payload": ["id": UUID().uuidString, "newProfileName": "Work"]
        ]))

        XCTAssertEqual(context.profileManager!.profiles.count, profileCount)
    }

    /// The space list is what the app store last replied: a change by any path shows as soon as the store answers.
    func testEveryChangeShowsInTheSpaceListOnceTheStoreReplies() async throws {
        let browserContext = try await TemporaryBrowserContext()
        defer { browserContext.tearDown() }
        let context = browserContext.context
        let manager = try XCTUnwrap(context.spaceManager)
        let window = MainWindowController(context: context)
        let source = try context.profileManager!.createProfile(name: "Source").id
        let target = try context.profileManager!.createProfile(name: "Target").id
        let space = try manager.createSpace(name: "Start", profileId: source)

        window.receiveSpaceAction("updateSpace", try JSONSerialization.data(withJSONObject: [
            "action": "updateSpace", "payload": ["id": space.id.uuidString, "name": "From the chrome"]
        ]))
        XCTAssertEqual(manager.space(with: space.id)?.name, "From the chrome")

        try manager.updateSpace(id: space.id) { $0.name = "From Swift" }
        XCTAssertEqual(manager.space(with: space.id)?.name, "From Swift")

        XCTAssertTrue(try window.moveSpaceToProfile(id: space.id, targetProfileId: target))
        XCTAssertEqual(manager.space(with: space.id)?.profileId, target)

        XCTAssertEqual(manager.spaces, try context.appStore!.spaces())
    }

    func testTheColorModeAndMaterialAreSavedAndUnknownOnesIgnored() async throws {
        let browserContext = try await TemporaryBrowserContext()
        defer { browserContext.tearDown() }
        let context = browserContext.context
        let window = MainWindowController(context: context)
        let profileId = try XCTUnwrap(context.profileManager!.profiles.first?.id)
        let space = try context.spaceManager!.createSpace(profileId: profileId)
        XCTAssertEqual(space.colorMode, Space.fixedColorMode)

        for (mode, expected) in [("time", "time"), ("sepia", "time"), ("wallpaper", "wallpaper")] {
            window.receiveSpaceAction("updateSpace", try JSONSerialization.data(withJSONObject: [
                "action": "updateSpace", "payload": ["id": space.id.uuidString, "colorMode": mode]
            ]))
            XCTAssertEqual(context.spaceManager!.space(with: space.id)?.colorMode, expected, mode)
        }
        for (material, expected) in [("glass", "glass"), ("velvet", "glass"), ("grain", "grain")] {
            window.receiveSpaceAction("updateSpace", try JSONSerialization.data(withJSONObject: [
                "action": "updateSpace", "payload": ["id": space.id.uuidString, "material": material]
            ]))
            XCTAssertEqual(context.spaceManager!.space(with: space.id)?.material, expected, material)
        }
        let saved = try XCTUnwrap(context.appStore!.spaces().first { $0.id == space.id })
        XCTAssertEqual(saved.colorMode, "wallpaper")
        XCTAssertEqual(saved.material, "grain")
        XCTAssertEqual(space.bridgeData["colorMode"] as? String, Space.fixedColorMode)
        XCTAssertEqual(space.bridgeData["material"] as? String, Space.solidMaterial)
    }
}
