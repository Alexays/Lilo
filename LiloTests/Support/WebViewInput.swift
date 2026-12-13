import AppKit
import WebKit

/// A left or middle press and release at `point`, in the web view's own flipped coordinates, as the window would deliver it.
@MainActor
func sendClick(_ webView: WKWebView, at point: CGPoint, middle: Bool = false, modifiers: NSEvent.ModifierFlags = []) {
    let location = webView.convert(point, to: nil)
    for type: NSEvent.EventType in middle ? [.otherMouseDown, .otherMouseUp] : [.leftMouseDown, .leftMouseUp] {
        guard let event = unsafe NSEvent.mouseEvent(
            with: type, location: location, modifierFlags: modifiers, timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: webView.window?.windowNumber ?? 0, context: nil, eventNumber: 0, clickCount: 1,
            pressure: type == .leftMouseDown || type == .otherMouseDown ? 1 : 0
        ) else { continue }
        switch type {
        case .leftMouseDown: webView.mouseDown(with: event)
        case .leftMouseUp: webView.mouseUp(with: event)
        case .otherMouseDown: webView.otherMouseDown(with: event)
        default: webView.otherMouseUp(with: event)
        }
    }
}

/// `text` typed into the focused element, one key press per character.
@MainActor
func sendKeys(_ webView: WKWebView, _ text: String) {
    for character in text {
        let string = String(character)
        for type: NSEvent.EventType in [.keyDown, .keyUp] {
            guard let event = unsafe NSEvent.keyEvent(
                with: type, location: .zero, modifierFlags: character.isUppercase ? [.shift] : [],
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: webView.window?.windowNumber ?? 0, context: nil,
                characters: string, charactersIgnoringModifiers: string.lowercased(), isARepeat: false, keyCode: 0
            ) else { continue }
            type == .keyDown ? webView.keyDown(with: event) : webView.keyUp(with: event)
        }
    }
}
