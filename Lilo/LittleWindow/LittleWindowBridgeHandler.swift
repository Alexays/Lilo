import Foundation

/// What a Little window's chrome asks of its window: its command bar's navigations, the strip's buttons and
/// the few settings the bar reads. Every other action the chrome might send is ignored.
@MainActor
final class LittleWindowBridgeHandler: BridgeHandler {
    let handledActions: Set<String> = [
        "littleReady", "littleOpenInSpace", "littleCopyLink", "littleClose",
        "navigate", "createTab", "focusPage", "startWindowDrag", "getSettings"
    ]
    /// The settings the bar reads: nothing else of the user's leaves the app for its page.
    private static let sharedSettings = ["searchEngine", "searchEngines", "searchSuggestions", "locale"]

    private weak var little: LittleWindowController?

    init(little: LittleWindowController) {
        self.little = little
    }

    func handle(message: BridgeMessage) async -> Any? {
        guard let little else { return nil }
        switch message.action {
        case "littleReady":
            little.chromeDidLoad()
        case "littleOpenInSpace":
            little.openInSpace(message.uuid("spaceId") ?? little.spaceId)
        case "littleCopyLink":
            little.copyCurrentURL(nil)
        case "littleClose":
            little.window.performClose(nil)
        case "navigate":
            if let url = message.url("url") { little.navigate(to: url) }
        case "createTab":
            if let url = message.url("url") { little.openAsTab(url) }
        case "focusPage":
            little.focusPage()
        case "startWindowDrag":
            little.startWindowDrag()
        case "getSettings":
            little.sendSharedSettings(Self.sharedSettings)
        default:
            break
        }
        return nil
    }
}
