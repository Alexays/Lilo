import AppKit
import Foundation
import XCTest
@testable import Lilo

final class TestRunCleanupTests: XCTestCase {
    @MainActor
    func testARefusedActionAndAKeyNoResponderTakesStaySilent() {
        let before = TestRunCleanup.beeps.withLock { $0 }
        MainWindowController().showChanges(nil)
        NSResponder().noResponder(for: #selector(NSResponder.keyDown(with:)))
        XCTAssertGreaterThanOrEqual(TestRunCleanup.beeps.withLock { $0 }, before + 2)
    }

    @MainActor
    func testAWindowATestShowsStaysOutOfSightAndMissionControl() async {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 200, height: 100), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        defer { window.close() }
        XCTAssertEqual(window.alphaValue, 0, "transparent before it is ever shown")
        window.alphaValue = 1
        XCTAssertEqual(window.alphaValue, 0)
        window.orderFront(nil)
        let hidden = await pollUntil(timeout: 5) { window.collectionBehavior.isSuperset(of: [.transient, .ignoresCycle]) }
        XCTAssertTrue(hidden, "\(window.collectionBehavior)")
        XCTAssertEqual(window.alphaValue, 0)
        XCTAssertTrue(window.ignoresMouseEvents)
        let onScreen = NSWindow(contentRect: .zero, styleMask: [.titled], backing: .buffered, defer: false, screen: NSScreen.main)
        onScreen.isReleasedWhenClosed = false
        XCTAssertEqual(onScreen.alphaValue, 0, "every initializer makes it transparent")
        XCTAssertTrue(onScreen.ignoresMouseEvents, "clickless from its creation")
    }

    /// A tracked menu would hold the system's mouse and keyboard until it closes.
    @MainActor
    func testAMenuATestPopsUpNeverTakesTheMouseOrTheKeyboard() {
        let menu = NSMenu()
        menu.addItem(withTitle: "Item", action: nil, keyEquivalent: "")
        var tracked: [Notification.Name] = []
        let names = [NSMenu.didBeginTrackingNotification, NSMenu.didEndTrackingNotification]
        let observers = names.map { name in
            NotificationCenter.default.addObserver(forName: name, object: menu, queue: nil) { tracked.append($0.name) }
        }
        defer { observers.forEach(NotificationCenter.default.removeObserver) }
        XCTAssertFalse(menu.popUp(positioning: nil, at: .zero, in: nil), "returns at once, nothing chosen")
        XCTAssertEqual(tracked, names)
    }

    /// A run ending while another goes on must leave the other's stores alone: they are open in its
    /// network process, where every IndexedDB open then fails with "Unable to open database file on disk".
    func testARunEndingKeepsTheStoresOfARunStillGoing() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("test-run-cleanup-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let runs = root.appendingPathComponent("LiloTestRuns", isDirectory: true)
        try FileManager.default.createDirectory(at: runs, withIntermediateDirectories: true)
        // The other run started first: it recorded the baseline and its marker, named by a live pid.
        try "".write(to: runs.appendingPathComponent("baseline"), atomically: true, encoding: .utf8)
        let otherRun = runs.appendingPathComponent("\(getppid())")
        FileManager.default.createFile(atPath: otherRun.path, contents: nil)

        let thisRun = TestRunCleanup(webKitRoot: root)
        thisRun.testBundleWillStart(Bundle(for: Self.self))
        let othersStore = root.appendingPathComponent("WebsiteDataStore/\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: othersStore, withIntermediateDirectories: true)
        thisRun.testBundleDidFinish(Bundle(for: Self.self))
        XCTAssertTrue(FileManager.default.fileExists(atPath: othersStore.path), "removed a store another run still uses")

        // The other run, last to end, removes what both created.
        try FileManager.default.removeItem(at: otherRun)
        TestRunCleanup(webKitRoot: root).testBundleDidFinish(Bundle(for: Self.self))
        XCTAssertFalse(FileManager.default.fileExists(atPath: othersStore.path))
    }

    /// Under the .tests host, a store a run cut short left behind goes with the next run's own.
    func testTheTestHostRemovesWhatAnInterruptedRunLeft() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("test-run-cleanup-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let leftover = root.appendingPathComponent("WebsiteDataStore/\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: leftover, withIntermediateDirectories: true)

        let run = TestRunCleanup(webKitRoot: root, keepsExisting: false)
        run.testBundleWillStart(Bundle(for: Self.self))
        run.testBundleDidFinish(Bundle(for: Self.self))

        XCTAssertFalse(FileManager.default.fileExists(atPath: leftover.path))
    }
}
