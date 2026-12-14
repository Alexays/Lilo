import AppKit
import Foundation
import MachO
import os
import WebKit
import XCTest
@testable import Lilo

/// Removes test profiles' WebKit stores when the last concurrent run ends: all under make's test host, else only new ones.
/// A run ending while another goes on removes nothing: the other's network process may still have them open.
@objc(LiloTestRunCleanup)
final class TestRunCleanup: NSObject, XCTestObservation {
    private let webKitRoot: URL
    /// One marker per live run, named by its pid, beside the baseline the first run recorded.
    private let runs: URL
    private var baseline: URL { runs.appendingPathComponent("baseline") }
    private let keepsExisting: Bool

    init(webKitRoot: URL, keepsExisting: Bool = true) {
        self.webKitRoot = webKitRoot
        self.keepsExisting = keepsExisting
        runs = webKitRoot.appendingPathComponent("LiloTestRuns", isDirectory: true)
        super.init()
    }

    override convenience init() {
        let host = Bundle.main.bundleIdentifier ?? "fr.arouillard.lilo"
        self.init(webKitRoot: FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/WebKit/\(host)"),
                  keepsExisting: !host.hasSuffix(".tests"))
        XCTestObservationCenter.shared.addTestObserver(self)
        Self.keepBeepsSilent()
        // The windows tests open stay out of sight, the pointer, Mission Control and the window cycle: parallel hosts open
        // hundreds of them. They still lay out, draw and take the events tests send. A release media capture is the
        // exception: it needs its window on screen.
        if ProcessInfo.processInfo.environment["LILO_RELEASE_MEDIA_PLANS"] == nil {
            Self.keepWindowsTransparent()
            Self.keepMenusFromTracking()
            NotificationCenter.default.addObserver(forName: NSApplication.didUpdateNotification, object: nil, queue: .main) { _ in
                MainActor.assumeIsolated {
                    for window in NSApp.windows where !window.collectionBehavior.contains(.transient) || !window.ignoresMouseEvents {
                        window.collectionBehavior.subtract([.managed, .stationary, .canJoinAllSpaces, .moveToActiveSpace])
                        window.collectionBehavior.formUnion([.transient, .ignoresCycle])
                        window.ignoresMouseEvents = true
                    }
                }
            }
        }
        // Login shells in tests skip the user's zsh config: it can take seconds to start and drop typed input.
        let zdotdir = FileManager.default.temporaryDirectory.appendingPathComponent("lilo-tests-zdotdir")
        try? FileManager.default.createDirectory(at: zdotdir, withIntermediateDirectories: true)
        setenv("ZDOTDIR", zdotdir.path, 1)
        // A loaded system can miss an exiting host's WebKit processes, and RunningBoard keeps idle ones suspended, so they
        // never see the host go and live on for hours: end every process this host launched before it exits.
        atexit {
            let host = getpid()
            TestRunCleanup.killProcesses { pid, responsible, _ in pid != host && responsible == host }
        }
        // A host killed outright (SIGKILL, a crash, a timed-out run) never reaches that atexit: thousands of its WebKit
        // processes then pile up and saturate runningboardd. Those of hosts gone end now.
        Self.killProcesses { pid, responsible, path in
            path.contains("/WebKit.framework/") && responsible != pid && kill(responsible, 0) != 0 && errno == ESRCH
        }
        // Each test host's defaults domain (UserDefaults.lilo) and filter list cache (FilterListService's
        // LiloTests-pid folder, tens of MB) outlive it: those of hosts gone go now.
        let preferences = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/Preferences")
        for file in Self.leftByEndedHosts(in: preferences, prefix: UserDefaults.testDomainPrefix, suffix: ".plist") {
            UserDefaults.lilo.removePersistentDomain(forName: String(file.dropLast(".plist".count)))
            try? FileManager.default.removeItem(at: preferences.appendingPathComponent(file))
        }
        let temporary = FileManager.default.temporaryDirectory
        for folder in Self.leftByEndedHosts(in: temporary, prefix: "LiloTests-") {
            try? FileManager.default.removeItem(at: temporary.appendingPathComponent(folder))
        }
    }

    /// Every window is transparent from its creation and stays so whatever alpha the tested code gives it: one shown
    /// before the run loop turns never flashes on the user's screen. Nothing in the app reads a window's alpha back.
    private static func keepWindowsTransparent() {
        guard let setAlpha = class_getInstanceMethod(NSWindow.self, #selector(setter: NSWindow.alphaValue)),
              let initialize = class_getInstanceMethod(NSWindow.self, #selector(NSWindow.init(contentRect:styleMask:backing:defer:)))
        else { return }
        typealias SetAlpha = @convention(c) (AnyObject, Selector, CGFloat) -> Void
        let originalSetAlpha = unsafe unsafeBitCast(method_getImplementation(setAlpha), to: SetAlpha.self)
        let transparent: @convention(block) (AnyObject, CGFloat) -> Void = { window, _ in
            originalSetAlpha(window, #selector(setter: NSWindow.alphaValue), 0)
        }
        method_setImplementation(setAlpha, imp_implementationWithBlock(transparent))
        typealias Initialize = @convention(c) (AnyObject, Selector, NSRect, UInt, UInt, Bool) -> AnyObject?
        let originalInitialize = unsafe unsafeBitCast(method_getImplementation(initialize), to: Initialize.self)
        let created: @convention(block) (AnyObject, NSRect, UInt, UInt, Bool) -> AnyObject? = { window, rect, style, backing, deferred in
            let made = originalInitialize(window, #selector(NSWindow.init(contentRect:styleMask:backing:defer:)), rect, style, backing, deferred)
            if let made = made as? NSWindow {
                originalSetAlpha(made, #selector(setter: NSWindow.alphaValue), 0)
                made.ignoresMouseEvents = true
            }
            return made
        }
        method_setImplementation(initialize, imp_implementationWithBlock(created))
    }

    /// A popped-up menu tracks the system's mouse and keyboard until it closes, whichever app is in front: the test host
    /// never tracks one. It enables the items as tracking would and posts the tracking notifications, so a test still gets
    /// the menu it would have shown.
    private static func keepMenusFromTracking() {
        let selector = #selector(NSMenu.popUp(positioning:at:in:))
        guard let popUp = class_getInstanceMethod(NSMenu.self, selector) else { return }
        let untracked: @convention(block) (NSMenu, NSMenuItem?, NSPoint, NSView?) -> Bool = { menu, _, _, _ in
            menu.update()
            NotificationCenter.default.post(name: NSMenu.didBeginTrackingNotification, object: menu)
            NotificationCenter.default.post(name: NSMenu.didEndTrackingNotification, object: menu)
            return false
        }
        method_setImplementation(popUp, imp_implementationWithBlock(untracked))
    }

    /// The beeps a refused action or a key no responder takes would have played: the test host counts them, silent.
    static let beeps = OSAllocatedUnfairLock(initialState: 0)

    /// AppKit beeps in `noResponder(for:)` and in `NSSound.beep()`, which the app calls through its images' GOT: both
    /// go to the counter. Beeps of AppKit's own controls still sound, as no test reaches one.
    private static func keepBeepsSilent() {
        if let noResponder = class_getInstanceMethod(NSResponder.self, #selector(NSResponder.noResponder(for:))) {
            let silent: @convention(block) (NSResponder, Selector) -> Void = { _, eventSelector in
                if eventSelector == #selector(NSResponder.keyDown(with:)) { beeps.withLock { $0 += 1 } }
            }
            method_setImplementation(noResponder, imp_implementationWithBlock(silent))
        }
        guard let beep = dlsym(UnsafeMutableRawPointer(bitPattern: -2), "$sSo7NSSoundC6AppKitE4beepyyFZ") else { return }
        let silent: @convention(c) () -> Void = { TestRunCleanup.beeps.withLock { $0 += 1 } }
        let page = Int(getpagesize())
        for index in 0..<_dyld_image_count() {
            // System images are in the shared cache (MH_DYLIB_IN_CACHE) and bind AppKit directly.
            guard let header = _dyld_get_image_header(index), header.pointee.flags & 0x8000_0000 == 0 else { continue }
            var size: UInt = 0
            guard let got = getsectiondata(UnsafeRawPointer(header).assumingMemoryBound(to: mach_header_64.self), "__DATA_CONST", "__got", &size)
            else { continue }
            let slots = UnsafeMutableRawPointer(got).bindMemory(to: UnsafeMutableRawPointer?.self, capacity: Int(size) / 8)
            for slot in 0..<Int(size) / 8 where slots[slot] == beep {
                let start = UnsafeMutableRawPointer(bitPattern: Int(bitPattern: slots + slot) & ~(page - 1))
                mprotect(start, page, PROT_READ | PROT_WRITE)
                slots[slot] = unsafeBitCast(silent, to: UnsafeMutableRawPointer.self)
                mprotect(start, page, PROT_READ)
            }
        }
    }

    /// Sends SIGKILL to every process `shouldEnd` picks from its pid, its responsible process's pid and its executable path.
    private static func killProcesses(where shouldEnd: (_ pid: pid_t, _ responsible: pid_t, _ path: String) -> Bool) {
        guard let symbol = dlsym(UnsafeMutableRawPointer(bitPattern: -2), "responsibility_get_pid_responsible_for_pid") else { return }
        let responsible = unsafeBitCast(symbol, to: (@convention(c) (pid_t) -> pid_t).self)
        var pids = [pid_t](repeating: 0, count: 16384)
        let count = proc_listallpids(&pids, Int32(pids.count * MemoryLayout<pid_t>.stride))
        var path = [CChar](repeating: 0, count: Int(MAXPATHLEN))
        for pid in pids.prefix(Int(max(count, 0))) where pid > 0 {
            let length = proc_pidpath(pid, &path, UInt32(path.count))
            if shouldEnd(pid, responsible(pid), length > 0 ? String(cString: path) : "") { kill(pid, SIGKILL) }
        }
    }

    /// The names in `directory` made of `prefix`, the pid of a process that ended, and `suffix`.
    private static func leftByEndedHosts(in directory: URL, prefix: String, suffix: String = "") -> [String] {
        ((try? FileManager.default.contentsOfDirectory(atPath: directory.path)) ?? []).filter { name in
            guard name.hasPrefix(prefix), name.hasSuffix(suffix), let pid = pid_t(name.dropFirst(prefix.count).dropLast(suffix.count)) else { return false }
            // EPERM: the process lives but belongs to another user.
            return kill(pid, 0) != 0 && errno != EPERM
        }
    }

    private func entries() -> Set<String> {
        Set(["WebsiteDataStore", "WebExtensions"].flatMap { folder in
            ((try? FileManager.default.contentsOfDirectory(atPath: webKitRoot.appendingPathComponent(folder).path)) ?? []).map { "\(folder)/\($0)" }
        })
    }

    /// Runs `body` holding the lock every test run shares, telling it whether another run still goes.
    private func withRunLock(_ body: (_ othersLive: Bool) -> Void) {
        try? FileManager.default.createDirectory(at: runs, withIntermediateDirectories: true)
        let lock = open(runs.appendingPathComponent("lock").path, O_CREAT | O_RDWR, 0o644)
        flock(lock, LOCK_EX)
        defer { close(lock) }
        var othersLive = false
        for name in (try? FileManager.default.contentsOfDirectory(atPath: runs.path)) ?? [] {
            guard let pid = pid_t(name), pid != getpid() else { continue }
            // EPERM: the process lives but belongs to another user.
            if kill(pid, 0) == 0 || errno == EPERM {
                othersLive = true
            } else {
                try? FileManager.default.removeItem(at: runs.appendingPathComponent(name))
            }
        }
        body(othersLive)
    }

    func testCaseDidFinish(_ testCase: XCTestCase) {
        MainActor.assumeIsolated { TestProfileIds.recycle() }
    }

    func testBundleWillStart(_ testBundle: Bundle) {
        var leftovers: Set<String> = []
        withRunLock { othersLive in
            // A test host of its own holds nothing but test stores: alone, whatever is there was left by
            // a run killed before it could clean, and recording it in the baseline would keep it for ever.
            if !othersLive, !keepsExisting {
                leftovers = entries()
            }
            if !othersLive || !FileManager.default.fileExists(atPath: baseline.path) {
                try? (keepsExisting ? entries().subtracting(leftovers) : []).sorted().joined(separator: "\n")
                    .write(to: baseline, atomically: true, encoding: .utf8)
            }
            FileManager.default.createFile(atPath: runs.appendingPathComponent("\(getpid())").path, contents: nil)
        }
        remove(leftovers)
    }

    func testBundleDidFinish(_ testBundle: Bundle) {
        var created: Set<String> = []
        withRunLock { othersLive in
            try? FileManager.default.removeItem(at: runs.appendingPathComponent("\(getpid())"))
            guard !othersLive, let recorded = try? String(contentsOf: baseline, encoding: .utf8) else { return }
            created = entries().subtracting(recorded.split(separator: "\n").map(String.init))
            try? FileManager.default.removeItem(at: baseline)
        }
        remove(created)
    }

    private func remove(_ entries: Set<String>) {
        // `make ext-e2e-passwords` relaunches on the stores a first run left: the next run alone removes them.
        guard ProcessInfo.processInfo.environment["LILO_KEEP_TEST_STORES"] == nil else { return }
        let dataStores = entries.compactMap { $0.hasPrefix("WebsiteDataStore/") ? UUID(uuidString: String($0.dropFirst(17))) : nil }
        // XCTest calls observers on the main thread.
        MainActor.assumeIsolated {
            var pending = dataStores.count
            for identifier in dataStores {
                // WebKit's own removal also ends the processes still holding the store.
                WKWebsiteDataStore.remove(forIdentifier: identifier) { _ in pending -= 1 }
            }
            let deadline = Date().addingTimeInterval(20)
            while pending > 0, Date() < deadline { RunLoop.main.run(until: Date().addingTimeInterval(0.05)) }
        }
        for entry in entries {
            try? FileManager.default.removeItem(at: webKitRoot.appendingPathComponent(entry))
        }
    }
}
