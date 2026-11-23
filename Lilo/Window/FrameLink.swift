import AppKit
import QuartzCore

/// A view's display link, kept ticking past what silently stops one: a screen change or a wake makes it anew and has
/// its owner read the visibility again, then once more shortly after, as occlusion and the screens settle late; a link
/// that stops ticking while running is made anew by a watchdog, armed only while it runs.
@MainActor
final class FrameLink: NSObject {
    /// The view whose screen the link follows: its owner, or the view showing the owner's frames.
    weak var source: NSView?
    private(set) var link: CADisplayLink?
    private(set) var watchdog: DispatchSourceTimer?
    private var settle: DispatchWorkItem?
    /// The last tick left a wanted frame undrawn and kept the link for one more.
    private var held = false
    private let onTick: (CADisplayLink) -> Bool
    private let refresh: () -> Void
    var isRunning: Bool { link.map { !$0.isPaused } ?? false }

    /// `onTick` draws, answering whether a frame the page wanted is still undrawn; `refresh` reads the visibility again
    /// and schedules the frames the page wants.
    init(source: NSView, onTick: @escaping (CADisplayLink) -> Bool, refresh: @escaping () -> Void) {
        self.source = source
        self.onTick = onTick
        self.refresh = refresh
        super.init()
        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(screensChanged), name: NSWindow.didChangeScreenNotification, object: nil)
        center.addObserver(self, selector: #selector(screensChanged), name: NSApplication.didChangeScreenParametersNotification, object: nil)
        let workspace = NSWorkspace.shared.notificationCenter
        workspace.addObserver(self, selector: #selector(screensChanged), name: NSWorkspace.screensDidWakeNotification, object: nil)
        workspace.addObserver(self, selector: #selector(screensChanged), name: NSWorkspace.didWakeNotification, object: nil)
    }

    /// Whether the link was not running.
    @discardableResult func start() -> Bool {
        if let link {
            guard link.isPaused else { return false }
            link.isPaused = false
        } else {
            guard let source else { return false }
            let link = source.displayLink(target: self, selector: #selector(tick))
            link.add(to: .main, forMode: .common)
            self.link = link
        }
        armWatchdog()
        return true
    }

    /// Whether the link was running.
    @discardableResult func stop() -> Bool {
        watchdog?.cancel()
        watchdog = nil
        guard let link, !link.isPaused else { return false }
        link.isPaused = true
        return true
    }

    /// Drops the link, which holds this object: the next `start` makes another.
    func invalidate() {
        stop()
        link?.invalidate()
        link = nil
        held = false
    }

    @objc private func tick(_ link: CADisplayLink) {
        armWatchdog()
        let missed = onTick(link)
        // A frame the page wanted went undrawn (no free surface, nothing presented): one more tick, even if the page
        // stopped asking, so its last frame is not lost.
        if missed, !held, link === self.link, link.isPaused {
            link.isPaused = false
            armWatchdog()
            held = true
        } else {
            held = false
        }
    }

    /// One-shot, moved on by every tick: it fires only when a running link stops ticking.
    private func armWatchdog() {
        if watchdog == nil {
            let timer = DispatchSource.makeTimerSource(queue: .main)
            timer.setEventHandler { [weak self] in
                MainActor.assumeIsolated {
                    guard let self, self.isRunning else { return }
                    self.invalidate()
                    self.refresh()
                }
            }
            timer.resume()
            watchdog = timer
        }
        watchdog?.schedule(deadline: .now() + .milliseconds(100), leeway: .milliseconds(20))
    }

    @objc private func screensChanged(_ note: Notification) {
        if let window = note.object as? NSWindow, unsafe window !== source?.window { return }
        invalidate()
        refresh()
        settle?.cancel()
        let settle = DispatchWorkItem { [weak self] in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.settle = nil
                self.invalidate()
                self.refresh()
            }
        }
        self.settle = settle
        DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(500), execute: settle)
    }
}
