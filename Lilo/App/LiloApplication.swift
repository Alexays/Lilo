import AppKit

/// LILO_HEADLESS=1 on a Debug build (`make agent-app` sets it): the app never takes the keyboard, the mouse or the
/// Dock from the user. It runs as an accessory app, its windows are transparent, clickless and never key, and
/// nothing activates it. A Release build never reads the variable.
enum Headless {
    #if DEBUG
    static let isOn = ProcessInfo.processInfo.environment["LILO_HEADLESS"] == "1"
    #else
    static let isOn = false
    #endif
}

/// Holds Quit's key until the hold completes, and keeps a headless app from activating.
final class LiloApplication: NSApplication {
    private let holdToQuit = HoldToQuit()

    override func sendEvent(_ event: NSEvent) {
        if holdToQuit.handle(event) { return }
        super.sendEvent(event)
    }

    override func activate() {
        if !Headless.isOn { super.activate() }
    }

    @available(macOS, deprecated: 14.0)
    override func activate(ignoringOtherApps flag: Bool) {
        if !Headless.isOn { super.activate(ignoringOtherApps: flag) }
    }
}
