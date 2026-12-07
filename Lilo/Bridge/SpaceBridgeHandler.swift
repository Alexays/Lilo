import Foundation
import os

/// Handles the chrome's space messages a window acts on; those that change the spaces go to the app store as posted
/// (`MainWindowController.receiveSpaceAction`).
@MainActor
final class SpaceBridgeHandler: BridgeHandler {
    private static let logger = Logger(liloCategory: "space-bridge")

    let handledActions: Set<String> = [
        "switchSpace",
        "prepareSpaceSwitch",
        "moveTabToSpace",
        "moveFolderToSpace"
    ]

    private weak var windowController: MainWindowController?

    init(windowController: MainWindowController) {
        self.windowController = windowController
    }

    func handle(message: BridgeMessage) async -> Any? {
        guard let windowController else { return nil }

        switch message.action {
        case "switchSpace":
            guard let id = message.uuid("id") else { break }
            windowController.requestSpaceSwitch(id: id, transitionId: message.string("transitionId"))

        case "prepareSpaceSwitch":
            windowController.prepareSpaceSwitch(to: message.uuid("id"))

        case "moveTabToSpace":
            guard let tabId = message.uuid("tabId"), let spaceId = message.uuid("spaceId") else { break }
            do { try windowController.moveToSpace(.tab, id: tabId, targetSpaceId: spaceId) } catch {
                Self.logger.error("Failed to move tab \(tabId.uuidString, privacy: .public) to space \(spaceId.uuidString, privacy: .public): \(String(describing: error), privacy: .public)")
            }

        case "moveFolderToSpace":
            guard let folderId = message.uuid("folderId"), let spaceId = message.uuid("spaceId") else { break }
            do { try windowController.moveToSpace(.folder, id: folderId, targetSpaceId: spaceId) } catch {
                Self.logger.error("Failed to move folder \(folderId.uuidString, privacy: .public) to space \(spaceId.uuidString, privacy: .public): \(String(describing: error), privacy: .public)")
            }

        default:
            break
        }

        return nil
    }
}
