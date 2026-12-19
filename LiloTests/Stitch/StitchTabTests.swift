import AppKit
import IOSurface
import LiloCore
import PDFKit
import Stitch
import os
import WebKit
import XCTest
@testable import Lilo

/// Web tabs on Stitch: with the setting on, a new tab's page runs in a Stitch helper, never in WebKit, and the window
/// follows it as it follows a WebKit page.
@MainActor
final class StitchTabTests: XCTestCase {
    private var browserContext: TemporaryBrowserContext!
    private var server: TinyHTTPServer!
    /// The paths the server was asked for, in order.
    private let requests = OSAllocatedUnfairLock<[String]>(initialState: [])

    override func setUp() async throws {
        try await super.setUp()
        browserContext = try await TemporaryBrowserContext()
        let requests = requests
        server = try await TinyHTTPServer { request in
            let path = request.split(separator: " ").dropFirst().first.map(String.init) ?? ""
            requests.withLock { $0.append(path) }
            if path == "/file.bin" {
                return ("200 OK", ["Content-Type: application/octet-stream", "Content-Disposition: attachment; filename=\"report.bin\""], Data(repeating: 7, count: 4096))
            }
            if path == "/auth" {
                // user:secret
                guard request.range(of: "Authorization: Basic dXNlcjpzZWNyZXQ=", options: .caseInsensitive) != nil else {
                    return ("401 Unauthorized", ["Content-Type: text/html", "WWW-Authenticate: Basic realm=\"Lab\""], Data("<title>Denied</title>".utf8))
                }
                return ("200 OK", ["Content-Type: text/html"], Data("<title>Signed in</title>".utf8))
            }
            if path.hasPrefix("/echo-cookie") {
                let cookie = request.split(separator: "\r\n").first { $0.lowercased().hasPrefix("cookie:") }?.dropFirst(7)
                    .trimmingCharacters(in: .whitespaces) ?? ""
                // A query names the load, so a test tells it from the last.
                let load = path.split(separator: "?").dropFirst().first.map { " " + $0 } ?? ""
                return ("200 OK", ["Content-Type: text/html"], Data("<title>cookies\(load): \(cookie)</title>".utf8))
            }
            if path == "/uncached" {
                let html = "<title>Uncached</title><script>onpagehide = () => document.cookie = 'left=' + Math.random()</script>"
                    + "<a href='/b' style='display:block;height:100vh'>next</a>"
                return ("200 OK", ["Content-Type: text/html", "Cache-Control: no-store"], Data(html.utf8))
            }
            if path == "/red.png" || path == "/favicon.ico" { return ("200 OK", ["Content-Type: image/png"], Self.redPNG) }
            if path == "/ad.png" || path == "/tracker.png" { return ("200 OK", ["Content-Type: image/png"], Data()) }
            let html = if path == "/dialogs" {
                "<title>Dialogs</title><script>alert('a'); document.title = confirm('b') ? prompt('c', 'd') : 'Dismissed'</script>"
            } else if path == "/notify" {
                "<title>Ask</title><script>Notification.requestPermission().then(answer => document.title = answer)</script>"
            } else if path == "/media" {
                "<title>Media</title><script>navigator.mediaDevices.getUserMedia({video: true, audio: true})"
                    + ".then(() => document.title = 'Stream', error => document.title = error.name)</script>"
            } else if path == "/icon" {
                "<title>Icon</title><link rel=icon href=/red.png sizes=16x16>"
            } else if path == "/scripted-icon" {
                "<title>Scripted</title><script>document.head.append(Object.assign(document.createElement('link'), {rel: 'icon', href: '/red.png'}))</script>"
            } else if path == "/cookie" {
                "<script>document.title = document.cookie || 'none'; document.cookie = 'kept=1; max-age=3600'</script>"
            } else if path == "/session-cookie" {
                "<script>document.title = document.cookie || 'none'; document.cookie = 'session=1'</script>"
            } else if path.hasPrefix("/marker") {
                "<script>document.cookie = 'session=1'; document.cookie = 'marker=' + location.search.slice(1)</script>"
            } else if path == "/storage" {
                "<script>document.title = [localStorage.k || 'none', document.cookie || 'none', Date.now()].join(' ');"
                    + "localStorage.k = '1'; document.cookie = 'kept=1; max-age=3600'</script>"
            } else if path == "/forget-cookie" {
                "<script>document.cookie = 'webkit=; max-age=0'</script>"
            } else if path == "/embeds" {
                "<title>Embeds</title><script>onmessage = event => document.title = 'third: ' + event.data</script>"
                    + "<iframe></iframe><script>document.querySelector('iframe').src = 'http://localhost:' + location.port + '/third'</script>"
            } else if path == "/third" {
                "<script>document.cookie = (parent === window ? 'third' : 'framed') + '=1; SameSite=None; Secure; max-age=3600'; document.title = document.cookie || 'none'"
                    + "; parent.postMessage(document.cookie || 'none', '*')</script>"
            } else if path == "/compose" {
                "<title>Compose</title><input id=field><script>field.focus(); field.oninput = () => document.title = 'marked ' + field.value"
                    + "; field.addEventListener('compositionend', () => document.title = 'value ' + field.value)</script>"
            } else if path.hasPrefix("/fonts") {
                "<span id=t style='font-size:6px'>xx</span><span id=u style='font-size:20px'>xx</span><script>"
                    + "const width = id => document.getElementById(id).getBoundingClientRect().width"
                    + "; const show = () => { document.title = width('t') < width('u') - 0.1 ? 'smaller' : 'same'; requestAnimationFrame(show) }"
                    + "; show()</script>"
            } else if path == "/edge" {
                "<title>Edge</title><body style='margin:0;background:#336699'>"
            } else if path == "/find" {
                "<title>Find</title><p>apple banana apple</p><p>Apple</p>"
            } else if path == "/leave" {
                "<title>Leave</title><script>onbeforeunload = event => event.preventDefault()</script>"
            } else if path == "/opens" {
                "<title>Opens</title><body style='margin:0'><a onclick=\"window.open('/closes')\" style='display:block;height:100vh'>open</a>"
            } else if path == "/download-tab" {
                "<title>Download tab</title><body style='margin:0'><a href='/file.bin' target=_blank style='display:block;height:100vh'>file</a>"
            } else if path == "/spoofs" {
                "<title>Spoofs</title><body style='margin:0'><a onclick=\"window.open('/slow').document.write('<title>Fake</title>')\" style='display:block;height:100vh'>open</a>"
            } else if path == "/slow" {
                { Thread.sleep(forTimeInterval: 3); return "<title>Slow</title>" }()
            } else if path == "/closes" {
                "<title>Closes</title><script>close()</script>"
            } else if path == "/print" {
                "<title>Print</title><script>print()</script>"
            } else if path == "/two-pages" {
                "<title>Two pages</title><style>p + p { break-before: page }</style><p>One<p>Two"
            } else if path == "/extension" {
                "<title>Plain</title><img src='/tracker.png'>"
            } else if path == "/ads" {
                "<title>Ads</title><img src='/ad.png'>"
            } else if path == "/hidden" {
                "<title>Hidden</title><div id=banner>banner</div><main>main</main>"
            } else if path == "/download" {
                "<title>Download</title><body style='margin:0'><a href='/file.bin' style='display:block;height:100vh'>file</a>"
            } else if path == "/pulse" {
                "<title>Pulse</title><style>@keyframes pulse{to{opacity:.2}}div{width:100px;height:100px;background:#f00;animation:pulse 1s infinite alternate}</style><div></div>"
            } else if request.hasPrefix("GET /b ") {
                "<title>Second</title><body style='margin:0;background:rgb(255,0,0)'><script>let n = 0; for (let i = 0; i < 1e6; i++) n += i</script>"
            } else if request.hasPrefix("GET /popup ") {
                "<title>Popup</title><body style='margin:0;background:rgb(255,0,0)'>"
            } else {
                "<title>First</title><body style='margin:0'><a id=next href='/b' style='display:block;height:50vh'>next</a>"
                    + "<a href='/popup' target=_blank style='display:block;height:50vh'>popup</a>"
            }
            return ("200 OK", ["Content-Type: text/html"], Data(html.utf8))
        }
    }

    override func tearDown() {
        browserContext.tearDown()
        browserContext = nil
        server = nil
        super.tearDown()
    }

    private static let redPNG: Data = {
        let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 16, pixelsHigh: 16, bitsPerSample: 8, samplesPerPixel: 4,
                                   hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
        for x in 0..<16 { for y in 0..<16 { rep.setColor(NSColor(deviceRed: 1, green: 0, blue: 0, alpha: 1), atX: x, y: y) } }
        return rep.representation(using: .png, properties: [:])!
    }()

    private func url(_ path: String) -> URL { URL(string: "http://127.0.0.1:\(server.port)\(path)")! }

    private func makeWindow() throws -> MainWindowController {
        XCTAssertTrue(StitchSessionRef.isAvailable, "the build ships the hosted library and its helper")
        let context = browserContext.context
        let profileId = try context.profileManager!.createProfile(name: "P").id
        let space = try context.spaceManager!.createSpace(name: "S", profileId: profileId, isPrivate: false)
        let window = makeTestWindow(context, showing: space.id)
        window.setupBridgeLate()
        return window
    }

    private func click(_ view: StitchTabView, x: Float, y: Float) throws {
        let page = try XCTUnwrap(view.page)
        for kind in [STITCH_INPUT_KIND_POINTER_DOWN, STITCH_INPUT_KIND_POINTER_UP] {
            var input = unsafe StitchInput()
            unsafe (input.kind, input.time_ns, input.x, input.y) = (kind, StitchPageRef.now, x, y)
            unsafe (input.click_count, input.buttons) = (1, kind == STITCH_INPUT_KIND_POINTER_DOWN ? 1 : 0)
            try unsafe page.input(input)
        }
    }

    /// A two-finger swipe over the view, right going back, lifted with a flick, then its momentum until `done`.
    private func swipe(_ view: StitchTabView, back: Bool = true, until done: () -> Bool) async throws -> Bool {
        let way: Int32 = back ? 1 : -1
        let window = try XCTUnwrap(view.window)
        // The view Stitch attaches over the tab's takes its wheels.
        let content = try XCTUnwrap(view.subviews.first)
        let center = window.convertPoint(toScreen: view.convert(NSPoint(x: view.bounds.midX, y: view.bounds.midY), to: nil))
        // Phases as CGScrollPhase and CGMomentumScrollPhase number them; a positive delta moves the content right.
        func wheel(phase: Int64 = 0, momentum: Int64 = 0, dx: Int32) {
            guard let event = CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 2, wheel1: 0, wheel2: dx, wheel3: 0) else { return }
            event.location = CGPoint(x: center.x, y: (NSScreen.screens.first?.frame.height ?? 0) - center.y)
            event.setIntegerValueField(.mouseEventWindowUnderMousePointer, value: Int64(window.windowNumber))
            event.setIntegerValueField(.scrollWheelEventIsContinuous, value: 1)
            event.setIntegerValueField(.scrollWheelEventPointDeltaAxis2, value: Int64(dx))
            event.setIntegerValueField(.scrollWheelEventScrollPhase, value: phase)
            event.setIntegerValueField(.scrollWheelEventMomentumPhase, value: momentum)
            if let event = NSEvent(cgEvent: event) { content.scrollWheel(with: event) }
        }
        wheel(phase: 1, dx: 0)
        for _ in 0..<3 { wheel(phase: 2, dx: 40 * way) }
        wheel(phase: 4, dx: 0)
        return await pollUntil {
            wheel(momentum: 2, dx: 2 * way)
            return done()
        }
    }

    /// As on a WebKit tab, a horizontal two-finger swipe the page leaves goes back, then forward, and no further than the
    /// history goes. AppKit reads "Swipe between pages" once per process, so the test follows the Mac's setting.
    func testATrackpadSwipeTheTabsPageLeavesGoesBackAndForward() async throws {
        try XCTSkipUnless(NSEvent.isSwipeTrackingFromScrollEventsEnabled, "Swipe between pages is off on this Mac")
        let window = try makeWindow()
        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/")))
        let view = try XCTUnwrap(window.tabManager.stitchTabs.view(for: tab.id))
        let title = { window.tabManager.tab(for: tab.id)?.title }
        var loaded = await pollUntil { title() == "First" && window.tabManager.stitchTabs.view(for: tab.id)?.isLoading == false }
        XCTAssertTrue(loaded, "the first page loads")
        try click(view, x: 10, y: 10)
        loaded = await pollUntil { title() == "Second" && window.tabManager.stitchTabs.view(for: tab.id)?.isLoading == false }
        XCTAssertTrue(loaded, "the link loads the second page")
        // Wheels reach the view in a window, which is never shown.
        let host = NSWindow(contentRect: view.frame, styleMask: .borderless, backing: .buffered, defer: false)
        host.isReleasedWhenClosed = false
        host.contentView = view
        defer { host.contentView = nil }
        loaded = try await swipe(view) { title() == "First" }
        XCTAssertTrue(loaded, "a swipe the page leaves goes back")
        XCTAssertEqual(window.tabManager.stitchTabs.view(for: tab.id)?.canGoForward, true)
        loaded = try await swipe(view, back: false) { title() == "Second" && window.tabManager.stitchTabs.view(for: tab.id)?.isLoading == false }
        XCTAssertTrue(loaded, "a swipe the other way goes forward")
        XCTAssertEqual(window.tabManager.stitchTabs.view(for: tab.id)?.canGoForward, false)
        let asked = requests.withLock { $0.count }
        // The momentum of a swipe that goes nowhere: polled for a while, it never navigates.
        var momentum = 0
        _ = try await swipe(view, back: false) {
            momentum += 1
            return momentum == 30
        }
        XCTAssertEqual(title(), "Second", "no entry forward: the swipe goes nowhere")
        XCTAssertEqual(requests.withLock { $0.count }, asked)
        XCTAssertEqual(window.tabManager.stitchTabs.view(for: tab.id)?.canGoBack, true)
        XCTAssertEqual(window.tabManager.stitchTabs.view(for: tab.id)?.canGoForward, false)
    }

    func testAStitchTabLoadsNavigatesOpensPopupsAsTabsAndCloses() async throws {
        let window = try makeWindow()
        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/")))
        XCTAssertNil(window.tabManager.engineTab(for: tab.id), "no WebKit page for a Stitch tab")
        let view = try XCTUnwrap(window.tabManager.stitchTabs.view(for: tab.id))

        var loaded = await pollUntil { window.tabManager.tab(for: tab.id)?.title == "First" && window.tabManager.stitchTabs.view(for: tab.id)?.isLoading == false }
        XCTAssertTrue(loaded, "the tab shows the page's title once loaded")
        XCTAssertEqual(window.tabManager.tab(for: tab.id)?.url, url("/"))

        try click(view, x: 10, y: 10)
        loaded = await pollUntil { window.tabManager.tab(for: tab.id)?.title == "Second" }
        XCTAssertTrue(loaded, "a link for the page itself loads in its tab")
        XCTAssertEqual(window.tabManager.tab(for: tab.id)?.url, url("/b"))
        XCTAssertEqual(window.tabManager.stitchTabs.view(for: tab.id)?.canGoBack, true)

        view.goBack()
        loaded = await pollUntil { window.tabManager.tab(for: tab.id)?.title == "First" }
        XCTAssertTrue(loaded, "back returns to the first page")
        XCTAssertEqual(window.tabManager.stitchTabs.view(for: tab.id)?.canGoForward, true)

        let before = Set(window.tabManager.openTabs.map(\.id))
        // The interface's view of the tabs, patch by patch: an active tab without a URL is a blank one, under the command bar.
        let chrome = try ChromeEventTap(window: window.coreWindowNumber)
        var activatedBlank: [String] {
            var shownURLs: [String: String] = [:]
            var activatedBlank: [String] = []
            for message in chrome.events where message["event"] as? String == "browserStatePatch" {
                for operation in message["operations"] as? [[String: Any]] ?? [] {
                    let tabs = operation["upsertTabs"] as? [[String: Any]] ?? (operation["tab"] as? [String: Any]).map { [$0] } ?? []
                    for tab in tabs { if let id = tab["id"] as? String, let url = tab["url"] as? String { shownURLs[id] = url } }
                    if let active = operation["activeTabId"] as? String, let id = UUID(uuidString: active), !before.contains(id),
                       shownURLs[active, default: ""].isEmpty { activatedBlank.append(active) }
                }
            }
            return activatedBlank
        }
        try click(view, x: 10, y: Float(view.bounds.height) * 0.75)
        let opened = await pollUntil { window.tabManager.openTabs.contains { !before.contains($0.id) && $0.title == "Popup" } }
        XCTAssertTrue(opened, "a link for a new window opens a Lilo tab")
        let popup = try XCTUnwrap(window.tabManager.openTabs.first { !before.contains($0.id) })
        XCTAssertEqual(popup.url, url("/popup"))
        XCTAssertEqual(window.tabManager.activeTabId, popup.id, "the opened tab comes to the front")
        XCTAssertFalse(chrome.events.isEmpty, "the chrome heard the popup's tab")
        XCTAssertEqual(activatedBlank, [], "the opened tab is never shown active and blank, which opens the command bar over its page")
        XCTAssertNotNil(window.tabManager.stitchTabs.view(for: popup.id), "the opened page runs on Stitch too")

        window.closeTabStateFirst(id: popup.id, undoable: false, askingPage: false)
        XCTAssertNil(window.tabManager.stitchTabs.view(for: popup.id), "closing the tab ends its page")
    }

    func testAWindowThePageOpensAndWritesIntoNeverShowsTheAddressItAbandoned() async throws {
        let (window, _, opener) = try await twoShownTabs(shownPath: "/spoofs")
        defer { window.window?.orderOut(nil) }
        let view = try XCTUnwrap(window.tabManager.stitchTabs.view(for: opener.id))
        let loaded = await pollUntil { view.title == "Spoofs" && !view.isLoading }
        XCTAssertTrue(loaded)
        var opened: StitchTabView?
        let open = view.onOpen
        view.onOpen = { view, url, request, inBackground, isUser in
            open?(view, url, request, inBackground, isUser)
            opened = window.tabManager.activeTab.flatMap { window.tabManager.stitchTabs.view(for: $0.id) }
        }

        try click(view, x: 10, y: 10)
        let didOpen = await pollUntil { opened != nil }
        XCTAssertTrue(didOpen, "the click opens a tab")
        let popup = try XCTUnwrap(opened)
        // document.open ends the navigation to /slow, which answers after 3 s, as in Chrome.
        let shown = await pollUntil(timeout: 5) { window.tabManager.tab(for: popup.id)?.url == self.url("/slow") }
        XCTAssertFalse(shown, "the written document never shows under the address it left")
    }

    /// A window's active tab with its page loaded, and tabs of `paths` loaded behind it in the same space and in another the
    /// window showed before; the window shows its first space again.
    private func liveTabs(behind paths: [String], elsewhere: [String]) async throws -> (MainWindowController, shown: Tab, behind: [Tab], elsewhere: [Tab], otherSpace: UUID) {
        let window = try makeWindow()
        let context = browserContext.context
        let firstSpace = try XCTUnwrap(window.tabManager.currentSpaceId)
        let profileId = try XCTUnwrap(context.spaceManager?.space(with: firstSpace)?.profileId)
        let otherSpace = try context.spaceManager!.createSpace(name: "Other", profileId: profileId).id
        window.switchToSpace(otherSpace)
        let away = try elsewhere.map { try XCTUnwrap(window.createTabStateFirst(url: url($0))) }
        window.switchToSpace(firstSpace)
        let behind = try paths.map { try XCTUnwrap(window.createTabStateFirst(url: url($0), activate: false)) }
        let shown = try XCTUnwrap(window.createTabStateFirst(url: url("/")))
        let loaded = await pollUntil { (away + behind + [shown]).allSatisfy { context.stitchTabs.view(for: $0.id)?.page?.helperPid ?? 0 > 0 } }
        XCTAssertTrue(loaded, "every page runs")
        return (window, shown, behind, away, otherSpace)
    }

    func testATrimReleasesTheStitchPagesOffScreenPastTheBudgetInEverySpace() async throws {
        let (_, shown, behind, elsewhere, _) = try await liveTabs(behind: ["/b"], elsewhere: ["/popup"])
        let context = browserContext.context

        context.hiddenSpaceLifecycle.forceTrim()

        XCTAssertNotNil(context.stitchTabs.view(for: shown.id), "the shown tab keeps its page")
        for tab in behind + elsewhere { XCTAssertNil(context.stitchTabs.view(for: tab.id), "a tab off screen past the budget is released") }
        XCTAssertEqual(context.browserState.durableTab(for: behind[0].id)?.tab.url, url("/b"), "a released tab stays, with its address")
    }

    func testATabOpenedBehindKeepsItsPageUntilItIdlesPastTheThreshold() async throws {
        let (_, _, behind, _, _) = try await liveTabs(behind: ["/b"], elsewhere: [])
        let context = browserContext.context
        context.lifecycleConfig.discardThreshold = 600

        context.trimStitchPages(policy: .foreground, cap: nil)

        XCTAssertNotNil(context.stitchTabs.view(for: behind[0].id), "a tab never shown is as recent as its page")
    }

    func testATrimKeepsTheStitchPageOfATabInACall() async throws {
        let (_, _, behind, _, _) = try await liveTabs(behind: ["/b"], elsewhere: [])
        let context = browserContext.context
        context.callTabIds.insert(behind[0].id)

        context.hiddenSpaceLifecycle.forceTrim()

        XCTAssertNotNil(context.stitchTabs.view(for: behind[0].id))
    }

    func testCollapsingAFolderKeepsTheStitchPageOfATabInACall() async throws {
        let (window, _, behind, _, _) = try await liveTabs(behind: ["/b"], elsewhere: [])
        let context = browserContext.context
        context.callTabIds.insert(behind[0].id)
        let spaceId = try XCTUnwrap(window.tabManager.currentSpaceId)
        let folder = TabFolder(spaceId: spaceId, name: "Calls")
        window.applyContextMenuStateCommands([
            .createFolder(spaceId: spaceId, folder: folder, section: .unpinned),
            .moveSidebarItem(spaceId: spaceId, kind: .tab, itemId: behind[0].id, parentFolderId: folder.id, section: .unpinned, insert: .index(0))
        ])

        _ = try window.applyBrowserCommand(.setFolderCollapsed(spaceId: spaceId, folderId: folder.id, isCollapsed: true))

        XCTAssertNotNil(context.stitchTabs.view(for: behind[0].id))
    }

    func testDeletingASpaceFromTheSpaceManagerEndsItsStitchPages() async throws {
        let (_, _, _, elsewhere, otherSpace) = try await liveTabs(behind: [], elsewhere: ["/b"])

        try browserContext.context.spaceManager!.deleteSpace(id: otherSpace)

        XCTAssertNil(browserContext.context.stitchTabs.view(for: elsewhere[0].id))
    }

    func testCollapsingAFolderOfASpaceNoWindowShowsReleasesItsTabsStitchPages() async throws {
        let (window, _, _, elsewhere, otherSpace) = try await liveTabs(behind: [], elsewhere: ["/b"])
        let folder = TabFolder(spaceId: otherSpace, name: "Reading")
        window.applyContextMenuStateCommands([
            .createFolder(spaceId: otherSpace, folder: folder, section: .unpinned),
            .moveSidebarItem(spaceId: otherSpace, kind: .tab, itemId: elsewhere[0].id, parentFolderId: folder.id, section: .unpinned, insert: .index(0))
        ])

        _ = try window.applyBrowserCommand(.setFolderCollapsed(spaceId: otherSpace, folderId: folder.id, isCollapsed: true))

        XCTAssertNil(browserContext.context.stitchTabs.view(for: elsewhere[0].id))
    }

    func testCollapsingAFolderReleasesItsTabsStitchPages() async throws {
        let (window, _, behind, _, _) = try await liveTabs(behind: ["/b"], elsewhere: [])
        let spaceId = try XCTUnwrap(window.tabManager.currentSpaceId)
        let folder = TabFolder(spaceId: spaceId, name: "Reading")
        window.applyContextMenuStateCommands([
            .createFolder(spaceId: spaceId, folder: folder, section: .unpinned),
            .moveSidebarItem(spaceId: spaceId, kind: .tab, itemId: behind[0].id, parentFolderId: folder.id, section: .unpinned, insert: .index(0))
        ])

        _ = try window.applyBrowserCommand(.setFolderCollapsed(spaceId: spaceId, folderId: folder.id, isCollapsed: true))

        XCTAssertNil(browserContext.context.stitchTabs.view(for: behind[0].id))
    }

    func testDeletingASpaceEndsItsStitchPages() async throws {
        let (window, _, _, elsewhere, otherSpace) = try await liveTabs(behind: [], elsewhere: ["/b"])

        try window.deleteSpace(id: otherSpace)

        XCTAssertNil(browserContext.context.stitchTabs.view(for: elsewhere[0].id))
    }

    func testArchivingATabOfASpaceNoWindowShowsEndsItsStitchPage() async throws {
        let (window, _, _, elsewhere, otherSpace) = try await liveTabs(behind: [], elsewhere: ["/b"])

        _ = try window.applyBrowserCommand(.archiveTabs(spaceId: otherSpace, tabIds: [elsewhere[0].id], keepsIndex: false))

        XCTAssertNil(browserContext.context.stitchTabs.view(for: elsewhere[0].id))
    }

    func testAReleasedTabComesBackWithItsBackHistory() async throws {
        let (window, _, behind, _, _) = try await liveTabs(behind: ["/b"], elsewhere: [])
        defer { window.window?.orderOut(nil) }
        let context = browserContext.context
        let tab = behind[0]
        let view = try XCTUnwrap(context.stitchTabs.view(for: tab.id))
        view.load(url("/icon"))
        let navigated = await pollUntil { view.title == "Icon" && view.canGoBack }
        XCTAssertTrue(navigated)

        context.releaseStitchPages([tab.id])
        XCTAssertNil(context.stitchTabs.view(for: tab.id), "the tab off screen is released")
        let back = try XCTUnwrap(window.tabManager.ensureStitchView(forTabId: tab.id))
        let restored = await pollUntil { back.title == "Icon" && back.canGoBack && !back.isLoading }
        XCTAssertTrue(restored, "the tab comes back on its page with its back history")

        back.goBack()
        let wentBack = await pollUntil { back.url == self.url("/b") && !back.isLoading }
        XCTAssertTrue(wentBack, "back goes to the page before the release")
    }

    func testATabADownloadOpenedClosesOnlyOnceTheDownloadIsAnswered() async throws {
        let (window, _, opener) = try await twoShownTabs(shownPath: "/download-tab")
        defer { window.window?.orderOut(nil) }
        let view = try XCTUnwrap(window.tabManager.stitchTabs.view(for: opener.id))
        let loaded = await pollUntil { view.title == "Download tab" && !view.isLoading }
        XCTAssertTrue(loaded)
        let downloads = browserContext.context.downloadManager
        var answer: CheckedContinuation<URL?, Never>?
        downloads.chooseDestination = { _, _, _ in await withCheckedContinuation { answer = $0 } }
        defer { downloads.chooseDestination = nil }
        var opened: UUID?
        let open = view.onOpen
        view.onOpen = { view, url, request, inBackground, isUser in
            open?(view, url, request, inBackground, isUser)
            opened = window.tabManager.activeTabId
        }

        try click(view, x: 10, y: 10)
        let asked = await pollUntil { answer != nil }
        XCTAssertTrue(asked, "the download asks where to save")
        let tab = try XCTUnwrap(opened)
        XCTAssertNotEqual(tab, opener.id)
        XCTAssertNotNil(window.tabManager.tab(for: tab), "the tab stays while its save panel is up")

        answer?.resume(returning: nil)
        let closed = await pollUntil { window.tabManager.tab(for: tab) == nil || window.tabManager.tab(for: tab)?.isClosed == true }
        XCTAssertTrue(closed, "the tab closes once the download is answered")
    }

    func testACertificateExceptionStaysInTheSessionThatMadeIt() async throws {
        let secure = try await TinyHTTPServer(tls: true) { _ in ("200 OK", ["Content-Type: text/html"], Data("<title>Secure</title>".utf8)) }
        let address = try XCTUnwrap(URL(string: "https://127.0.0.1:\(secure.port)/"))
        let context = browserContext.context
        let profileId = try context.profileManager!.createProfile(name: "P").id
        let windows = try [true, false].map { isPrivate in
            makeTestWindow(context, showing: try context.spaceManager!.createSpace(name: "S", profileId: profileId, isPrivate: isPrivate).id)
        }
        func failure(in window: MainWindowController) async throws -> (StitchTabView, String) {
            let tab = try XCTUnwrap(window.createTabStateFirst(url: address))
            let view = try XCTUnwrap(window.tabManager.stitchTabs.view(for: tab.id))
            _ = await pollUntil(timeout: 10) { !view.isLoading && (!view.failure.isEmpty || view.title == "Secure") }
            return (view, view.failure)
        }
        let (privateView, privateFailure) = try await failure(in: windows[0])
        XCTAssertFalse(privateFailure.isEmpty, "an untrusted certificate fails the load")

        context.stitchTabs.allowCertificate(of: privateView, host: "127.0.0.1")
        let allowed = await pollUntil(timeout: 10) { privateView.title == "Secure" }
        XCTAssertTrue(allowed, "the private tab goes past the error the user allowed")

        let (_, profileFailure) = try await failure(in: windows[1])
        XCTAssertFalse(profileFailure.isEmpty, "the profile's session never takes the private session's exception")
    }

    func testABuiltProfileLogsNoError() async throws {
        let log = try LogStream(category: "stitch")
        _ = try await log.mark()
        let window = try makeWindow()
        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/")))
        let loaded = await pollUntil { window.tabManager.tab(for: tab.id)?.title == "First" }
        XCTAssertTrue(loaded)
        let logged = try await log.mark()
        XCTAssertFalse(logged.contains("could not be built"), "a profile built without error logs none, got \(logged)")
    }

    /// A traversal that loads its page again logs why the back/forward cache did not keep it, and never the page's URL.
    func testATraversalNotRestoredFromTheBackForwardCacheLogsWhy() async throws {
        let window = try makeWindow()
        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/uncached")))
        let view = try XCTUnwrap(window.tabManager.stitchTabs.view(for: tab.id))
        var loaded = await pollUntil { window.tabManager.tab(for: tab.id)?.title == "Uncached" && window.tabManager.stitchTabs.view(for: tab.id)?.isLoading == false }
        XCTAssertTrue(loaded)
        try click(view, x: 10, y: 10)
        loaded = await pollUntil { window.tabManager.tab(for: tab.id)?.title == "Second" }
        XCTAssertTrue(loaded)
        let log = try LogStream(category: "stitch-tab")
        _ = try await log.mark()

        view.goBack()
        loaded = await pollUntil { window.tabManager.tab(for: tab.id)?.title == "Uncached" }
        XCTAssertTrue(loaded)
        let logged = try await log.mark()
        XCTAssertTrue(logged.contains("bfcache miss reason=cookiesChanged"), "a no-store page whose cookies changed as it left is not kept, got \(logged)")
        XCTAssertFalse(logged.contains("127.0.0.1"), "no URL")
    }

    func testAPerformanceRecordingFollowsTheStitchPagesHelper() async throws {
        let window = try makeWindow()
        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/")))
        let view = try XCTUnwrap(window.tabManager.stitchTabs.view(for: tab.id))
        let started = await pollUntil { view.page?.helperPid ?? 0 > 0 }
        XCTAssertTrue(started, "the page reports its helper")
        let helper = try XCTUnwrap(view.page?.helperPid)
        let followed = window.context.perfProcesses().filter { $0.pid == Int32(helper) }.map(\.role)
        XCTAssertEqual(followed, ["Stitch page"])
    }

    func testAStitchTabShowsItsPagesIconFromTheSharedFaviconStore() async throws {
        let window = try makeWindow()
        for path in ["/icon", "/scripted-icon", "/"] {
            let tab = try XCTUnwrap(window.createTabStateFirst(url: url(path)))
            XCTAssertNotNil(window.tabManager.stitchTabs.view(for: tab.id))
            // The store holds the icon before the tab gets its color.
            let shown = await pollUntil(timeout: 10) {
                let shown = window.tabManager.tab(for: tab.id)
                return shown.flatMap(window.faviconDataURL(of:))?.hasPrefix("data:image/png") == true && shown?.faviconDominantColor != nil
            }
            XCTAssertTrue(shown, "\(path): a declared icon, one a script adds, or the /favicon.ico fallback, and its color")
            let space = try XCTUnwrap(window.tabManager.tab(for: tab.id)?.spaceId.flatMap { browserContext.context.spaceManager?.space(with: $0) })
            let store = try XCTUnwrap(browserContext.context.faviconStore(for: space.dataStoreId))
            XCTAssertFalse(store.core.favicons(of: [url(path).absoluteString], partition: store.partition).isEmpty, "the shared store")
            store.core.removeFavicon(url: url(path).absoluteString, partition: store.partition)
        }
    }

    func testAStitchTabsDialogsCoverItsPageAndAnswerItsScript() async throws {
        let window = try makeWindow()
        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/dialogs")))
        let view = try XCTUnwrap(window.tabManager.stitchTabs.view(for: tab.id))
        for (message, typed) in [("a", nil), ("b", nil), ("c", "typed")] as [(String, String?)] {
            let raised = await pollUntil { view.modalDialogs.first.map { self.texts(in: $0).contains(message) } == true }
            XCTAssertTrue(raised, "the page's \(message) dialog covers its tab")
            let dialog = try XCTUnwrap(view.modalDialogs.first)
            XCTAssertTrue(dialog.superview === view)
            XCTAssertTrue(texts(in: dialog).contains("127.0.0.1:\(server.port) says"), "the dialog names the site asking")
            XCTAssertNotNil(window.tabManager.tab(for: tab.id)?.awaitingInputSince, "the tab waits for the user")
            // The window resizes while the script waits: the page keeps its surface.
            view.setFrameSize(NSSize(width: view.bounds.width - 10, height: view.bounds.height - 10))
            if let typed { try XCTUnwrap(views(in: dialog).compactMap { $0 as? NSTextField }.first(where: \.isEditable)).stringValue = typed }
            try XCTUnwrap(views(in: dialog).compactMap { $0 as? NSButton }.first { $0.tintProminence == .primary }).performClick(nil)
        }
        let answered = await pollUntil { window.tabManager.tab(for: tab.id)?.title == "typed" }
        XCTAssertTrue(answered, "the script goes on with each answer, got \(String(describing: window.tabManager.tab(for: tab.id)?.title))")
        XCTAssertNil(window.tabManager.tab(for: tab.id)?.awaitingInputSince)
    }

    func testAPageScreenTimeBlocksLeavesTheContentAreaToTheBlockAndGetsNoInput() async throws {
        let context = browserContext.context
        let profileId = try XCTUnwrap(context.profileManager).createProfile(name: "P").id
        let space = try XCTUnwrap(context.spaceManager).createSpace(name: "S", profileId: profileId)
        let controller = try await makeInterfaceWindow(showing: space.id)
        let window = try XCTUnwrap(controller.window)
        defer { window.orderOut(nil) }
        let chrome = controller.chromeView
        let tab = try XCTUnwrap(controller.createTabStateFirst(url: url("/")))
        let view = try XCTUnwrap(controller.tabManager.stitchTabs.view(for: tab.id))
        let shown = await pollUntil { view.embedder === chrome && controller.tabManager.tab(for: tab.id)?.title == "First" }
        XCTAssertTrue(shown, "the interface shows the page")

        controller.screenTimeBlockedTabIds = [tab.id]
        XCTAssertNil(view.embedder, "the interface stops showing the blocked page")
        XCTAssertNil(view.window, "the blocked page leaves the window, its content area left to Screen Time's block screen")
        XCTAssertFalse(controller.contentContainerView.subviews.contains { $0 is StitchTabView })
        // A click on the page's first link, and typing, go through the window as the user's would.
        let content = chrome.convert(controller.contentContainerView.bounds, from: controller.contentContainerView)
        let point = chrome.convert(NSPoint(x: content.minX + 20, y: content.minY + 20), to: nil)
        let passed = await pollUntil { chrome.hitTest(chrome.convert(point, from: nil)) !== chrome }
        XCTAssertTrue(passed, "the interface lets the content area's points through to the block screen")
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            window.sendEvent(try XCTUnwrap(NSEvent.mouseEvent(
                with: type, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: type == .leftMouseDown ? 1 : 0
            )))
        }
        XCTAssertFalse((window.firstResponder as? NSView)?.isDescendant(of: view) == true, "the blocked page has no keyboard focus")
        let followed = await pollUntil(timeout: 1) { controller.tabManager.tab(for: tab.id)?.title == "Second" }
        XCTAssertFalse(followed, "the blocked page gets no click")

        controller.screenTimeBlockedTabIds = []
        let back = await pollUntil { view.embedder === chrome }
        XCTAssertTrue(back, "the page shows again once Screen Time lets it")
    }

    func testABlockedPageStaysOutOfTheWindowWhenASplitFormsOrBreaks() async throws {
        let context = browserContext.context
        let profileId = try XCTUnwrap(context.profileManager).createProfile(name: "P").id
        let space = try XCTUnwrap(context.spaceManager).createSpace(name: "S", profileId: profileId)
        let controller = try await makeInterfaceWindow(showing: space.id)
        defer { controller.window?.orderOut(nil) }
        let other = try XCTUnwrap(controller.createTabStateFirst(url: url("/")))
        let tab = try XCTUnwrap(controller.createTabStateFirst(url: url("/")))
        let view = try XCTUnwrap(controller.tabManager.stitchTabs.view(for: tab.id))
        let otherView = try XCTUnwrap(controller.tabManager.stitchTabs.view(for: other.id))
        controller.screenTimeBlockedTabIds = [tab.id]
        XCTAssertNil(view.window)

        controller.splitTab(other.id, at: tab.id, vertical: false, before: false)
        let split = await pollUntil { controller.tabManager.activeSplit != nil && otherView.superview === controller.contentContainerView }
        XCTAssertTrue(split, "the split shows the pane Screen Time lets")
        XCTAssertNil(view.window, "the blocked page stays out of the split")
        controller.activateTabStateFirst(id: tab.id)
        XCTAssertNil(view.window, "focusing the blocked pane does not show its page")

        controller.unsplitTab(other.id)
        let broken = await pollUntil { controller.tabManager.activeSplit == nil }
        XCTAssertTrue(broken)
        XCTAssertNil(view.window, "the blocked page stays out once the split breaks")
        XCTAssertNil(view.embedder)

        controller.screenTimeBlockedTabIds = []
        let back = await pollUntil { view.window != nil }
        XCTAssertTrue(back, "the page shows again once Screen Time lets it")
    }

    func testAStitchTabAsksPermissionsWithLilosPromptAndKeepsTheSitesAnswer() async throws {
        let window = try makeWindow()
        let origin = "http://127.0.0.1:\(server.port)"
        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/notify")))
        var asked = await pollUntil { window.pendingPermissionRequests.contains { $0.tabId == tab.id } }
        XCTAssertTrue(asked, "the page's request shows Lilo's prompt on its tab")
        var request = try XCTUnwrap(window.pendingPermissionRequests.first)
        XCTAssertEqual(request.type, "notifications")
        XCTAssertEqual(request.origin, origin)
        window.resolvePermissionRequest(requestId: request.id, granted: true)
        var answered = await pollUntil { window.tabManager.tab(for: tab.id)?.title == "granted" }
        XCTAssertTrue(answered, "the page hears the user's answer, got \(String(describing: window.tabManager.tab(for: tab.id)?.title))")
        XCTAssertEqual(window.storedPermissionDecision(type: "notifications", origin: origin, tabId: tab.id), true, "the answer is the site's")

        let again = try XCTUnwrap(window.createTabStateFirst(url: url("/notify")))
        answered = await pollUntil { window.tabManager.tab(for: again.id)?.title == "granted" }
        XCTAssertTrue(answered, "another page of the site gets the stored answer")
        XCTAssertTrue(window.pendingPermissionRequests.isEmpty, "without asking again")

        let media = try XCTUnwrap(window.createTabStateFirst(url: url("/media")))
        asked = await pollUntil { window.pendingPermissionRequests.contains { $0.tabId == media.id } }
        XCTAssertTrue(asked)
        request = try XCTUnwrap(window.pendingPermissionRequests.first)
        XCTAssertEqual(window.pendingPermissionRequests.count, 1, "camera and microphone share one prompt")
        XCTAssertEqual(request.type, "camera and microphone")
        window.resolvePermissionRequest(requestId: request.id, granted: false)
        answered = await pollUntil { window.tabManager.tab(for: media.id)?.title == "NotAllowedError" }
        XCTAssertTrue(answered, "a denial reaches the page, got \(String(describing: window.tabManager.tab(for: media.id)?.title))")
        XCTAssertEqual(window.storedPermissionDecision(type: "camera", origin: origin, tabId: media.id), false)
        XCTAssertEqual(window.storedPermissionDecision(type: "microphone", origin: origin, tabId: media.id), false)
    }

    func testAStitchPageSharesAnotherStitchTabFromLilosTabPicker() async throws {
        let window = try makeWindow()
        let shared = try XCTUnwrap(window.createTabStateFirst(url: url("/pulse")))
        let call = try XCTUnwrap(window.createTabStateFirst(url: url("/popup")))
        let view = try XCTUnwrap(window.tabManager.stitchTabs.view(for: call.id))
        let loaded = await pollUntil { window.tabManager.stitchTabs.view(for: shared.id)?.page != nil }
        XCTAssertTrue(loaded)
        let sharedKey = try XCTUnwrap(window.tabManager.stitchTabs.view(for: shared.id)?.page?.handle.raw)
        for (request, choice) in [(StitchDisplayMedia(audio: true), TabSharePickerChoice.tab(shared.id)), (StitchDisplayMedia(), .cancel)] {
            let events = BridgeEventRecorder(window.bridgeRouter)
            let pick = Task { await window.pickStitchDisplaySource(request, origin: "call.example", for: view) }
            let shown = await pollUntil { !window.pendingTabSharePickerRequests.isEmpty }
            XCTAssertTrue(shown)
            let data = try XCTUnwrap(events.data("tabSharePickerRequested").first)
            let tabs = try XCTUnwrap(data["shareableTabIds"] as? [String])
            XCTAssertTrue(tabs.contains(shared.id.uuidString))
            XCTAssertFalse(tabs.contains(call.id.uuidString), "the calling tab is left out unless the page includes it")
            window.resolveTabSharePicker(requestId: try XCTUnwrap(data["requestId"] as? String), choice: choice)
            let grant = await pick.value
            XCTAssertEqual(grant, choice == .cancel ? nil : .init(surface: .browser, key: sharedKey, audio: true))
        }
    }

    func testClosingAStitchTabRunsItsBeforeunloadThenCloses() async throws {
        let window = try makeWindow()
        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/leave")))
        let loaded = await pollUntil { window.tabManager.tab(for: tab.id)?.title == "Leave" && window.tabManager.stitchTabs.view(for: tab.id)?.isLoading == false }
        XCTAssertTrue(loaded)
        window.closeTabStateFirst(id: tab.id)
        XCTAssertNotNil(window.tabManager.stitchTabs.view(for: tab.id), "the page is asked first")
        // Without the user's activation the page's handler asks nothing: it may be left.
        let closed = await pollUntil { window.tabManager.stitchTabs.view(for: tab.id) == nil }
        XCTAssertTrue(closed, "the tab closes once the page lets it")
    }

    func testAStitchPagesPrintAsksForItsTabsPrintPanel() async throws {
        let window = try makeWindow()
        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/print")))
        let view = try XCTUnwrap(window.tabManager.stitchTabs.view(for: tab.id))
        XCTAssertNotNil(view.onPrint, "the window prints the page")
        var printed: [UUID] = []
        view.onPrint = { printed.append($0.id) }
        let asked = await pollUntil { printed == [tab.id] }
        XCTAssertTrue(asked, "print() asks for the print panel once: \(printed)")
    }

    func testAStitchTabPrintsItsPageToAPDFOfItsPages() async throws {
        let window = try makeWindow()
        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/two-pages")))
        let view = try XCTUnwrap(window.tabManager.stitchTabs.view(for: tab.id))
        let loaded = await pollUntil { view.title == "Two pages" && !view.isLoading }
        XCTAssertTrue(loaded)
        let info = NSPrintInfo()
        info.paperSize = NSSize(width: 612, height: 792)
        let printed = await view.printPDF(on: info)
        let data = try XCTUnwrap(printed, "the engine prints the page")
        let pdf = try XCTUnwrap(PDFDocument(data: data))
        XCTAssertEqual(pdf.pageCount, 2, "the page break gives two pages")
        let paper = try XCTUnwrap(pdf.page(at: 0)?.bounds(for: .mediaBox).size)
        XCTAssertEqual(paper.width, info.paperSize.width, accuracy: 0.01, "on the paper asked")
        XCTAssertEqual(paper.height, info.paperSize.height, accuracy: 0.01, "on the paper asked")
        XCTAssertEqual(pdf.page(at: 1)?.string?.trimmingCharacters(in: .whitespacesAndNewlines), "Two", "text stays text")
    }

    func testTheFindBarCountsAndStepsThroughAStitchTabsMatches() async throws {
        let window = try makeWindow()
        var results: [[String: Any]] = []
        window.bridgeRouter.javaScriptSink = { message, _ in
            if message["event"] as? String == "findInPageResult" { results.append(message) }
        }
        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/find")))
        let loaded = await pollUntil { window.tabManager.tab(for: tab.id)?.title == "Find" && window.tabManager.stitchTabs.view(for: tab.id)?.isLoading == false }
        XCTAssertTrue(loaded)
        let handler = TabBridgeHandler(tabManager: window.tabManager, windowController: window, stateCommandHandler: window.applyBrowserCommand)
        let steps: [(String, [String: Any], Int?)] = [
            ("findInPage", ["query": "apple"], 1), ("findNext", [:], 2), ("findNext", [:], 3), ("findNext", [:], 1), ("findPrevious", [:], 3),
            ("findInPage", ["query": "apple", "caseSensitive": true], 1), ("findInPage", ["query": "pear"], nil)
        ]
        for (action, payload, index) in steps {
            results = []
            _ = await handler.handle(message: try XCTUnwrap(BridgeMessage(dictionary: ["action": action, "payload": payload])))
            let count = payload["caseSensitive"] != nil ? 2 : index == nil ? 0 : 3
            let reported = await pollUntil {
                results.last.map { $0["matchCount"] as? Int == count && $0["matchIndex"] as? Int == index && $0["matchFound"] as? Bool == (index != nil) } == true
            }
            XCTAssertTrue(reported, "\(action) \(payload) reports match \(String(describing: index)) of \(count), got \(results)")
        }
        _ = await handler.handle(message: try XCTUnwrap(BridgeMessage(dictionary: ["action": "dismissFind", "payload": [:]])))
    }

    func testAnInputMethodComposesInlineThenCommitsInTheFocusedField() async throws {
        let window = try makeWindow()
        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/compose")))
        let view = try XCTUnwrap(window.tabManager.stitchTabs.view(for: tab.id))
        let loaded = await pollUntil { window.tabManager.tab(for: tab.id)?.title == "Compose" && window.tabManager.stitchTabs.view(for: tab.id)?.isLoading == false }
        XCTAssertTrue(loaded)
        let none = NSRange(location: NSNotFound, length: 0)
        // The view Stitch attaches over the tab's is the input method's client.
        let input = try XCTUnwrap(view.subviews.first as? NSTextInputClient)
        // The page's load ends before the engine tells the view which field has focus, and marked text needs one.
        let focused = await pollUntil { input.selectedRange() == NSRange(location: 0, length: 0) }
        XCTAssertTrue(focused, "the engine reports the focused field, got \(input.selectedRange())")
        input.setMarkedText("にほ", selectedRange: NSRange(location: 2, length: 0), replacementRange: none)
        let marked = await pollUntil { window.tabManager.tab(for: tab.id)?.title == "marked にほ" }
        XCTAssertTrue(marked, "the marked text shows in the field, got \(String(describing: window.tabManager.tab(for: tab.id)?.title))")
        XCTAssertTrue(input.hasMarkedText())
        let reported = await pollUntil { input.markedRange() == NSRange(location: 0, length: 2) }
        XCTAssertTrue(reported, "the page reports the marked range, got \(input.markedRange())")
        XCTAssertEqual(input.attributedSubstring(forProposedRange: NSRange(location: 0, length: 2), actualRange: nil)?.string, "にほ")
        input.insertText("日本", replacementRange: none)
        let committed = await pollUntil { window.tabManager.tab(for: tab.id)?.title == "value 日本" }
        XCTAssertTrue(committed, "the commit replaces the marked text, got \(String(describing: window.tabManager.tab(for: tab.id)?.title))")
        XCTAssertFalse(input.hasMarkedText())
    }

    func testAStitchTabSignsInThroughTheLoginSheet() async throws {
        let window = try makeWindow()
        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/auth")))
        let view = try XCTUnwrap(window.tabManager.stitchTabs.view(for: tab.id))
        let asked = await pollUntil { view.modalDialogs.first.map { self.texts(in: $0).contains("Authentication Required") } == true }
        XCTAssertTrue(asked, "the server's challenge shows the login sheet over the tab")
        let dialog = try XCTUnwrap(view.modalDialogs.first)
        XCTAssertTrue(texts(in: dialog).contains { $0.contains("Lab") }, "the sheet names the realm")
        let fields = views(in: dialog).compactMap { $0 as? NSTextField }.filter(\.isEditable)
        XCTAssertEqual(fields.count, 2)
        fields[0].stringValue = "user"
        fields[1].stringValue = "secret"
        try XCTUnwrap(views(in: dialog).compactMap { $0 as? NSButton }.first { $0.tintProminence == .primary }).performClick(nil)
        let signedIn = await pollUntil { window.tabManager.tab(for: tab.id)?.title == "Signed in" }
        XCTAssertTrue(signedIn, "the request goes again with the credentials, got \(String(describing: window.tabManager.tab(for: tab.id)?.title))")
    }

    func testASecondaryPressOnALinkAsksForItsContextMenu() async throws {
        let window = try makeWindow()
        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/")))
        let view = try XCTUnwrap(window.tabManager.stitchTabs.view(for: tab.id))
        let loaded = await pollUntil { window.tabManager.tab(for: tab.id)?.title == "First" && window.tabManager.stitchTabs.view(for: tab.id)?.isLoading == false }
        XCTAssertTrue(loaded)
        XCTAssertNotNil(view.onContextMenu, "the window shows the page's menu")
        // The window's menu tracks the mouse on screen: the test reads what it would show instead.
        var asked: StitchHostedPage.ContextMenu?
        view.onContextMenu = { _, menu in asked = menu }
        let page = try XCTUnwrap(view.page)
        for kind in [STITCH_INPUT_KIND_POINTER_DOWN, STITCH_INPUT_KIND_POINTER_UP] {
            var input = unsafe StitchInput()
            unsafe (input.kind, input.time_ns, input.x, input.y) = (kind, StitchPageRef.now, 10, 10)
            unsafe (input.button, input.buttons, input.click_count) = (2, kind == STITCH_INPUT_KIND_POINTER_DOWN ? 2 : 0, 1)
            try unsafe page.input(input)
        }
        let shown = await pollUntil { asked != nil }
        XCTAssertTrue(shown, "the press asks for a context menu")
        XCTAssertEqual(asked?.linkURL, url("/b"))
        XCTAssertEqual(asked?.isEditable, false)
        XCTAssertEqual(window.tabManager.tab(for: tab.id)?.title, "First", "the press follows no link")
    }

    func testDevToolsOpenTheTabsInspectorSessionWithTheirWindowAndCloseItWithIt() async throws {
        let window = try makeWindow()
        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/")))
        let view = try XCTUnwrap(window.tabManager.stitchTabs.view(for: tab.id))
        let loaded = await pollUntil { window.tabManager.tab(for: tab.id)?.title == "First" && window.tabManager.stitchTabs.view(for: tab.id)?.isLoading == false }
        XCTAssertTrue(loaded)
        XCTAssertNil(view.devTools)

        window.showWebInspector(nil)
        let devTools = try XCTUnwrap(view.devTools, "Show Web Inspector opens Chromium's DevTools on a Stitch tab")
        let answered = await pollUntil(timeout: 30) { devTools.hasDocument }
        XCTAssertTrue(answered, "the front end loads and gets the page's document through the session")
        window.showWebInspector(nil)
        XCTAssertTrue(view.devTools === devTools, "one per tab")

        let container = try XCTUnwrap(view.superview, "docked DevTools shows the tab natively")
        let slot = container.bounds
        XCTAssertTrue(devTools.isDocked, "docked by default, as Chrome's")
        XCTAssertFalse(devTools.window.isVisible)
        let laidOut = await pollUntil(timeout: 30) { view.frame != slot && slot.contains(view.frame) && !view.frame.isEmpty }
        XCTAssertTrue(laidOut, "the page keeps the part of the tab the front end leaves it")
        let docked = try XCTUnwrap(container.subviews.first { $0 is WKWebView })
        XCTAssertEqual(docked.frame, slot, "the front end covers the tab's frame, under the page")

        devTools.close()
        XCTAssertNil(view.devTools)
        XCTAssertNil(docked.superview)
        XCTAssertEqual(view.frame, slot, "the page gets the tab's frame back")
        let ping = Array(#"{"id":1,"method":"DOM.enable"}"#.utf8)
        XCTAssertEqual(unsafe stitch_inspector_send(devTools.session, ping, ping.count), StitchStatus.gone, "closing DevTools closes its session")

        UserDefaults.lilo.set(["currentDockState": "\"undocked\""], forKey: "StitchDevToolsPreferences")
        defer { UserDefaults.lilo.removeObject(forKey: "StitchDevToolsPreferences") }
        window.showWebInspector(nil)
        let undocked = try XCTUnwrap(view.devTools)
        XCTAssertFalse(undocked.isDocked, "the side the front end last picked")
        let reopened = await pollUntil(timeout: 30) { undocked.hasDocument }
        XCTAssertTrue(reopened, "DevTools opens on the tab again and gets the page's document")
        XCTAssertTrue(undocked.window.contentView is WKWebView)
        undocked.close()
    }

    func testContentBlockerListsBlockOnStitchTabsUntilTheBlockerIsOff() async throws {
        let selection = try XCTUnwrap(browserContext.context.settingsStore).filterListSelection
        let cache = try XCTUnwrap(FilterListService.session.configuration.urlCache)
        for (index, source) in FilterListService.sources(for: selection).enumerated() {
            let response = try XCTUnwrap(HTTPURLResponse(url: source, statusCode: 200, httpVersion: "HTTP/1.1", headerFields: nil))
            let list = index == 0 ? "[Adblock Plus 2.0]\n/ad.png\n" : "! empty\n"
            cache.storeCachedResponse(CachedURLResponse(response: response, data: Data(list.utf8)), for: URLRequest(url: source))
        }
        defer { cache.removeAllCachedResponses() }
        let window = try makeWindow()
        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/ads")))
        let session = try XCTUnwrap(window.tabManager.stitchTabs.view(for: tab.id)).session
        XCTAssertEqual(session.filtersHash, 0, "the lists are read off the main thread, the page waiting for them")
        var loaded = await pollUntil { window.tabManager.tab(for: tab.id)?.title == "Ads" && window.tabManager.stitchTabs.view(for: tab.id)?.isLoading == false }
        XCTAssertTrue(loaded)
        XCTAssertFalse(requests.withLock { $0.contains("/ad.png") }, "the first page of a new session already blocks")

        browserContext.context.settingsStore?.set("contentBlockerEnabled", value: "false")
        window.tabManager.stitchTabs.settingChanged("contentBlockerEnabled")
        try await Task.sleep(for: .milliseconds(200))
        window.tabManager.reloadActiveTab()
        loaded = await pollUntil { self.requests.withLock { $0.contains("/ad.png") } }
        XCTAssertTrue(loaded, "with the blocker off the image loads")
    }

    /// As Safari, a site embedded in another neither reads the cookie it stored as the top site nor stores one, unless the
    /// user turns tracking prevention off.
    func testAnEmbeddedSiteGetsNoCookieOfItsOwnUntilTrackingPreventionIsOff() async throws {
        let window = try makeWindow()
        let tab = try XCTUnwrap(window.createTabStateFirst(url: URL(string: "http://localhost:\(server.port)/third")!))
        var done = await pollUntil(timeout: 10) { window.tabManager.tab(for: tab.id)?.title == "third=1" }
        XCTAssertTrue(done, "the site stores its cookie as the top site")
        window.tabManager.load(url("/embeds"), inTab: tab.id)
        done = await pollUntil(timeout: 10) { window.tabManager.tab(for: tab.id)?.title.hasPrefix("third:") == true }
        XCTAssertTrue(done)
        XCTAssertEqual(window.tabManager.tab(for: tab.id)?.title, "third: none", "the default refuses a third-party cookie")
        window.tabManager.load(URL(string: "http://localhost:\(server.port)/third")!, inTab: tab.id)
        done = await pollUntil(timeout: 10) { window.tabManager.tab(for: tab.id)?.title == "third=1" }
        XCTAssertTrue(done, "the cookie the frame wrote was never stored: \(window.tabManager.tab(for: tab.id)?.title ?? "")")
        window.tabManager.load(url("/embeds"), inTab: tab.id)

        browserContext.context.settingsStore?.set("preventCrossSiteTracking", value: "false")
        done = await pollUntil(timeout: 10) { window.tabManager.tab(for: tab.id)?.title == "third: third=1; framed=1" }
        XCTAssertTrue(done, "with tracking prevention off the embedded site reads its cookies")
    }

    /// The minimum font size setting reaches the session: the next page renders its small text at least at that size.
    func testTheMinimumFontSizeEnlargesSmallText() async throws {
        let window = try makeWindow()
        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/fonts")))
        var done = await pollUntil(timeout: 10) { window.tabManager.tab(for: tab.id)?.title == "smaller" }
        XCTAssertTrue(done, "without a minimum, 6px text renders smaller than 20px text")

        browserContext.context.settingsStore?.set("minimumFontSize", value: "20")
        window.tabManager.load(url("/fonts?again"), inTab: tab.id)
        done = await pollUntil(timeout: 10) { window.tabManager.tab(for: tab.id)?.title == "same" }
        XCTAssertTrue(done, "with a 20px minimum, 6px text renders at 20px: \(window.tabManager.tab(for: tab.id)?.title ?? "")")
    }

    /// A Link Peek, a Little window, a top-hit preload and a page an extension page opens are Stitch pages of the
    /// profile's session: the lists block there as in its tabs.
    func testEveryPageOutsideTheTabsIsAStitchPageThatBlocksAsTabsDo() async throws {
        let selection = try XCTUnwrap(browserContext.context.settingsStore).filterListSelection
        let cache = try XCTUnwrap(FilterListService.session.configuration.urlCache)
        for (index, source) in FilterListService.sources(for: selection).enumerated() {
            let response = try XCTUnwrap(HTTPURLResponse(url: source, statusCode: 200, httpVersion: "HTTP/1.1", headerFields: nil))
            let list = index == 0 ? "[Adblock Plus 2.0]\n/ad.png\n" : "! empty\n"
            cache.storeCachedResponse(CachedURLResponse(response: response, data: Data(list.utf8)), for: URLRequest(url: source))
        }
        defer { cache.removeAllCachedResponses() }
        let window = try makeWindow()
        window.didCompleteSessionRestore = true
        let opener = try XCTUnwrap(window.createTabStateFirst(url: url("/")))
        let session = try XCTUnwrap(window.tabManager.stitchTabs.view(for: opener.id)).session
        let loaded = { (page: StitchTabView) in await pollUntil { page.title == "Ads" && !page.isLoading } }

        let peek = try XCTUnwrap(window.openLinkPeek(url("/ads"), from: opener.id))
        var done = await loaded(peek.page)
        XCTAssertTrue(done, "the peek's page loads")
        XCTAssertTrue(peek.page.session === session)
        let little = try XCTUnwrap(window.openLittleWindow(url: url("/ads")))
        defer { little.window.close() }
        done = await loaded(little.page)
        XCTAssertTrue(done, "the Little window's page loads")
        XCTAssertTrue(little.page.session === session)

        let blank = try XCTUnwrap(window.createTabStateFirst(url: nil))
        window.tabManager.preloadTopHit(url("/ads"))
        let preload = try XCTUnwrap(window.tabManager.topHitPreload?.view)
        done = await loaded(preload)
        XCTAssertTrue(done, "the top hit loads out of sight")
        window.tabManager.load(url("/ads"), inTab: blank.id)
        XCTAssertTrue(window.tabManager.stitchTabs.view(for: blank.id) === preload, "Return swaps the preloaded page in")
        let shown = await pollUntil { window.tabManager.tab(for: blank.id)?.url == self.url("/ads") }
        XCTAssertTrue(shown, "the tab takes the page's state")

        let tabs = window.tabManager.openTabs.count
        XCTAssertNil(window.createPopupWebView(configuration: WKWebViewConfiguration(), requestedURL: url("/ads")), "no WebKit view for a web page")
        XCTAssertEqual(window.tabManager.openTabs.count, tabs, "the opening page's engine makes the tab")

        XCTAssertFalse(requests.withLock { $0.contains("/ad.png") }, "no surface loads what the lists block")
    }

    func testAnElementTheUserHidStaysHiddenOnItsHost() async throws {
        let store = try XCTUnwrap(browserContext.context.settingsStore)
        // Neither a selector nor a host key can carry another rule, and a host-less entry hides nothing.
        store.hiddenElements = ["127.0.0.1": [
            "#banner", "aside\n127.0.0.1##main", "main:remove()", "main:min-text-length(0)", "main[-ext-has-text=\"x\"]", "a[href^=\"x:has-text(\"]",
            #"main.a\"b:style(display:"none")"#, #"main/*"*/:style(display:"none")"#,
        ], "": ["main"], "127.0.0.1##aside\n127.0.0.1": ["main"]]
        defer { store.hiddenElements = [:] }
        let window = try makeWindow()
        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/hidden")))
        let loaded = await pollUntil { window.tabManager.tab(for: tab.id)?.title == "Hidden" && window.tabManager.stitchTabs.view(for: tab.id)?.isLoading == false }
        XCTAssertTrue(loaded)
        let session = try AgentStitch.session(try XCTUnwrap(window.tabManager.stitchTabs.view(for: tab.id)))
        let display = { (id: String) in try? await session.evaluate("getComputedStyle(document.querySelector('\(id)')).display") as? String }
        let hidden = await pollUntil { await display("#banner") == "none" }
        XCTAssertTrue(hidden, "the element hides with the lists the session compiles, none fetched yet")
        let main = await display("main")
        XCTAssertEqual(main, "block")
    }

    func testANewSessionWithNoListFetchedFiltersWithTheBundledSnapshot() async throws {
        let cache = try XCTUnwrap(FilterListService.session.configuration.urlCache)
        cache.removeAllCachedResponses()
        let store = try XCTUnwrap(browserContext.context.settingsStore)
        // With the tracker lists off, the snapshot blocks its ad hosts only.
        store.set("blockerTrackers", value: "false")
        defer { store.set("blockerTrackers", value: "true") }
        let text = try String(contentsOf: try XCTUnwrap(Bundle.appResourceURL("bundled-filters", extension: "txt")), encoding: .utf8)
        let snapshot = try XCTUnwrap(text.components(separatedBy: "\n! Trackers\n").first)
        XCTAssertTrue(snapshot.contains("||doubleclick.net^"))
        XCTAssertTrue(text.contains("||google-analytics.com^") && !snapshot.contains("||google-analytics.com^"))
        let exceptions = (store.blockerAllowlist.domains + BlockerAllowlist.botDefenseDomains).map { "@@||\($0)^" }.joined(separator: "\n")
        let window = try makeWindow()
        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/ads")))
        let session = try XCTUnwrap(window.tabManager.stitchTabs.view(for: tab.id)).session
        var hasher = Hasher()
        hasher.combine([snapshot, exceptions])
        hasher.combine(StitchProfileRef.Consent.refuse)
        let hash = hasher.finalize()
        let filtered = await pollUntil { session.filtersHash == hash }
        XCTAssertTrue(filtered, "the session's first page waits for the snapshot, the only list it has")
    }

    func testADownloadOfAStitchTabLandsInTheDownloadsFolder() async throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("stitch-downloads-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let manager = browserContext.context.downloadManager
        manager.downloadsFolderProvider = { folder }
        let window = try makeWindow()
        let store = try XCTUnwrap(window.downloadStore)
        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/download")))
        let view = try XCTUnwrap(window.tabManager.stitchTabs.view(for: tab.id))
        let loaded = await pollUntil { window.tabManager.tab(for: tab.id)?.title == "Download" && window.tabManager.stitchTabs.view(for: tab.id)?.isLoading == false }
        XCTAssertTrue(loaded)

        try click(view, x: 10, y: 10)
        let saved = await pollUntil { (try? store.fetchAll(limit: 10))?.first?.state == .complete }
        XCTAssertTrue(saved, "the download completes")
        let item = try XCTUnwrap(try store.fetchAll(limit: 10).first)
        XCTAssertEqual(item.filename, "report.bin")
        XCTAssertEqual(try Data(contentsOf: folder.appendingPathComponent("report.bin")), Data(repeating: 7, count: 4096))
        XCTAssertEqual(window.tabManager.tab(for: tab.id)?.title, "Download", "the page stays")
    }

    func testATypedURLNavigatesTheTabsPageInsteadOfCreatingANewOne() async throws {
        let window = try makeWindow()
        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/")))
        let view = try XCTUnwrap(window.tabManager.stitchTabs.view(for: tab.id))
        var loaded = await pollUntil { window.tabManager.tab(for: tab.id)?.title == "First" && window.tabManager.stitchTabs.view(for: tab.id)?.isLoading == false }
        XCTAssertTrue(loaded)
        let page = try XCTUnwrap(view.page)

        view.load(url("/b"))
        XCTAssertTrue(view.page === page, "the page stays, so the engine holds its frame until the new one paints")
        loaded = await pollUntil { window.tabManager.tab(for: tab.id)?.title == "Second" }
        XCTAssertTrue(loaded)
        XCTAssertEqual(window.tabManager.tab(for: tab.id)?.url, url("/b"))
        XCTAssertEqual(window.tabManager.stitchTabs.view(for: tab.id)?.canGoBack, true, "the navigation adds a history entry")
    }

    /// The site drawer's engine card gets a Stitch tab's request, response, DOM ready and load times, and its helper's memory
    /// and CPU time.
    func testTheSiteDrawerGetsAStitchTabsLoadTimesMemoryAndCPU() async throws {
        let window = try makeWindow()
        var metrics: [String: Any]?
        window.bridgeRouter.javaScriptSink = { message, _ in
            if message["event"] as? String == "pageMetricsLoaded" { metrics = message }
        }
        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/")))
        let view = try XCTUnwrap(window.tabManager.stitchTabs.view(for: tab.id))
        let loaded = await pollUntil { (view.page?.paint.load ?? 0) > 0 && (view.page?.helperPid ?? 0) > 0 }
        XCTAssertTrue(loaded)
        window.sendPageMetrics()
        let sent = await pollUntil { metrics != nil }
        XCTAssertTrue(sent)
        for key in ["requestStart", "firstByte", "downloaded", "domReady", "load", "memoryBytes", "cpuMs"] {
            XCTAssertNotNil(metrics?[key] as? Double, key)
        }
        XCTAssertNil(metrics?["redirectStart"], "no redirect")
        XCTAssertLessThanOrEqual(metrics?["domainLookupStart"] as? Double ?? 0, metrics?["requestStart"] as? Double ?? -1)
        XCTAssertLessThanOrEqual(metrics?["requestStart"] as? Double ?? 0, metrics?["firstByte"] as? Double ?? -1)
        XCTAssertLessThanOrEqual(metrics?["firstByte"] as? Double ?? 0, metrics?["downloaded"] as? Double ?? -1)
        XCTAssertLessThanOrEqual(metrics?["downloaded"] as? Double ?? 0, metrics?["load"] as? Double ?? -1)
        XCTAssertLessThanOrEqual(metrics?["domReady"] as? Double ?? 0, metrics?["load"] as? Double ?? -1)
        XCTAssertGreaterThan(metrics?["memoryBytes"] as? Double ?? 0, 1_000_000, "the helper's footprint in bytes")
        let paint = try XCTUnwrap(view.page?.paint)
        XCTAssertGreaterThan(view.asked.at, 0)
        XCTAssertEqual(view.asked.start, paint.start, "the load Lilo asked for is the page's navigation")
        XCTAssertEqual(metrics?["load"] as? Double ?? 0, Double(paint.load - view.asked.at) / 1_000_000, accuracy: 0.001,
                       "the times run from Lilo's ask, not the engine's navigation start")
    }

    /// A helper that dies on screen reloads its page once; dying again within the restrike window, the page is lost and
    /// the error page shows instead of its last frame.
    func testAHelperKilledOnScreenReloadsOnceThenShowsTheLostPage() async throws {
        let context = browserContext.context
        let profileId = try XCTUnwrap(context.profileManager).createProfile(name: "P").id
        let space = try XCTUnwrap(context.spaceManager).createSpace(name: "S", profileId: profileId)
        let controller = try await makeInterfaceWindow(showing: space.id)
        defer { controller.window?.orderOut(nil) }
        let tab = try XCTUnwrap(controller.createTabStateFirst(url: url("/")))
        let view = try XCTUnwrap(context.stitchTabs.view(for: tab.id))
        let chrome = try ChromeEventTap(window: controller.coreWindowNumber)
        // The page's fields, as lilo-core last sent them: the app's patches of other fields come in between.
        let state = { chrome.tabUpdates.map(\.tab).last { $0["id"] as? String == tab.id.uuidString && $0["hasNavigationError"] != nil } }
        var pid = 0
        let loaded = await pollUntil {
            pid = view.page?.helperPid ?? 0
            return pid > 0 && view.page?.paint.load ?? 0 > 0
        }
        XCTAssertTrue(loaded)

        XCTAssertEqual(kill(pid_t(pid), SIGKILL), 0)
        let reloaded = await pollUntil { (view.page?.helperPid ?? 0) > 0 && view.page?.helperPid != pid && view.page?.paint.load ?? 0 > 0 }
        XCTAssertTrue(reloaded, "the page loads again in a new helper")
        XCTAssertFalse(view.isPageLost)
        XCTAssertEqual(state()?["hasNavigationError"] as? Bool, false)

        XCTAssertEqual(kill(pid_t(try XCTUnwrap(view.page?.helperPid)), SIGKILL), 0)
        let lost = await pollUntil { view.isPageLost && state()?["hasNavigationError"] as? Bool == true }
        XCTAssertTrue(lost, "a second end shows the lost page")
        XCTAssertEqual(state()?["navigationErrorCode"] as? Int, NSURLErrorCannotLoadFromNetwork)
        XCTAssertEqual(state()?["navigationErrorURL"] as? String, url("/").absoluteString)

        view.reload()
        let back = await pollUntil { !view.isPageLost && state()?["hasNavigationError"] as? Bool == false && view.page?.paint.load ?? 0 > 0 }
        XCTAssertTrue(back, "Try Again loads the page")
    }

    /// The bar continues the top edge of the page's frames, as it does a WebKit tab's.
    func testAStitchTabsBarTakesItsPagesTopEdgeColor() async throws {
        let context = browserContext.context
        let profileId = try XCTUnwrap(context.profileManager).createProfile(name: "P").id
        let space = try XCTUnwrap(context.spaceManager).createSpace(name: "S", profileId: profileId)
        let controller = try await makeInterfaceWindow(showing: space.id)
        defer { controller.window?.orderOut(nil) }
        let tab = try XCTUnwrap(controller.createTabStateFirst(url: url("/edge")))
        let colored = await pollUntil { controller.tabManager.tab(for: tab.id)?.pageColor == "#336699" }
        XCTAssertTrue(colored, "got \(controller.tabManager.tab(for: tab.id)?.pageColor ?? "nil")")
    }

    /// A helper that answers nothing for the engine's 30 s is unresponsive; Reload ends it and loads the page in a new one.
    func testReloadEndsAnUnresponsiveHelperAndLoadsInANewOne() async throws {
        let context = browserContext.context
        let profileId = try XCTUnwrap(context.profileManager).createProfile(name: "P").id
        let space = try XCTUnwrap(context.spaceManager).createSpace(name: "S", profileId: profileId)
        let controller = try await makeInterfaceWindow(showing: space.id)
        defer { controller.window?.orderOut(nil) }
        let tab = try XCTUnwrap(controller.createTabStateFirst(url: url("/")))
        let view = try XCTUnwrap(context.stitchTabs.view(for: tab.id))
        var pid = 0
        let loaded = await pollUntil {
            pid = view.page?.helperPid ?? 0
            return pid > 0 && view.page?.paint.load ?? 0 > 0
        }
        XCTAssertTrue(loaded)

        XCTAssertEqual(kill(pid_t(pid), SIGSTOP), 0)
        defer { kill(pid_t(pid), SIGCONT) }
        try click(view, x: 10, y: 10)
        let hung = await pollUntil(timeout: 45) { view.isUnresponsive }
        XCTAssertTrue(hung)

        view.reload()
        XCTAssertFalse(view.isUnresponsive)
        let reloaded = await pollUntil { (view.page?.helperPid ?? 0) > 0 && view.page?.helperPid != pid && view.page?.paint.load ?? 0 > 0 }
        XCTAssertTrue(reloaded, "the page loads again in a new helper")
    }

    /// A helper that dies off screen leaves its page lost, and it loads again once its tab is shown.
    func testAHelperKilledOffScreenLoadsItsPageAgainWhenShown() async throws {
        let context = browserContext.context
        let profileId = try XCTUnwrap(context.profileManager).createProfile(name: "P").id
        let space = try XCTUnwrap(context.spaceManager).createSpace(name: "S", profileId: profileId)
        let controller = try await makeInterfaceWindow(showing: space.id)
        defer { controller.window?.orderOut(nil) }
        let tabs = try [url("/"), url("/b")].map { try XCTUnwrap(controller.createTabStateFirst(url: $0)) }
        let view = try XCTUnwrap(context.stitchTabs.view(for: tabs[0].id))
        var pid = 0
        let loaded = await pollUntil {
            pid = view.page?.helperPid ?? 0
            return pid > 0 && view.window == nil && view.embedder == nil
        }
        XCTAssertTrue(loaded)

        XCTAssertEqual(kill(pid_t(pid), SIGKILL), 0)
        let lost = await pollUntil { view.isPageLost }
        XCTAssertTrue(lost)
        XCTAssertEqual(view.page?.helperPid, pid, "no helper starts off screen")

        controller.activateTabStateFirst(id: tabs[0].id)
        let reloaded = await pollUntil { !view.isPageLost && (view.page?.helperPid ?? 0) > 0 && view.page?.helperPid != pid }
        XCTAssertTrue(reloaded, "shown, the page loads again in a new helper")
    }

    func testAFailedLoadShowsTheErrorPageWithTheNetworkError() async throws {
        let window = try makeWindow()
        // A port a server listened on, and nothing since.
        var closed: TinyHTTPServer? = try await TinyHTTPServer(index: "")
        let address = "http://127.0.0.1:\(try XCTUnwrap(closed).port)/"
        closed = nil
        let chrome = try ChromeEventTap(window: window.coreWindowNumber)
        let tab = try XCTUnwrap(window.createTabStateFirst(url: URL(string: address)))
        var failure: [String: Any]? { chrome.tabUpdates.map(\.tab).last { $0["id"] as? String == tab.id.uuidString && $0["hasNavigationError"] as? Bool == true } }
        let failed = await pollUntil { failure != nil }
        XCTAssertTrue(failed)
        XCTAssertEqual(failure?["navigationErrorCode"] as? Int, NSURLErrorCannotConnectToHost)
        XCTAssertEqual(failure?["navigationErrorURL"] as? String, address)
    }

    /// With the interface loaded, the active Stitch tab shows in its page element: the tab is attached to a view over the
    /// content area, rounded as the frame around it, and a click there reaches the tab through the chrome.
    /// A window on screen showing `spaceId`, whose interface embeds its active Stitch tab, with `script` run after its
    /// bootstrap.
    private func makeInterfaceWindow(showing spaceId: UUID, script: String = "") async throws -> MainWindowController {
        let context = browserContext.context
        context.settingsStore?.didPromptDefaultBrowser = true
        let controller = MainWindowController(context: context)
        let window = try XCTUnwrap(controller.window)
        window.setFrame(NSRect(x: 0, y: 0, width: 900, height: 600), display: false)
        controller.setupBridgeEarly()
        controller.setupBridgeLate()
        let chrome = controller.chromeView
        try chrome.load(bootstrap: MainWindowController.buildBootstrapScript(
            sidebarWidth: controller.sidebarExpandedWidth, windowBackgroundColor: "", tabLayout: controller.shownTabLayout
        ) + script)
        controller.setupViews()
        context.windows.add(controller)
        controller.switchToSpace(spaceId)
        let ready = await pollUntil { controller.didReceiveChromeReady }
        XCTAssertTrue(ready, "the bootstrap never posted ready")
        controller.sendInitialState()
        window.level = .statusBar
        window.orderFrontRegardless()
        let revealed = await pollUntil { controller.didChromeVisualReady && chrome.isShown }
        XCTAssertTrue(revealed, "the chrome never revealed itself")
        return controller
    }

    func testTheInterfaceEmbedsTheActiveTabOverTheContentAreaAndRoutesItsClicks() async throws {
        let context = browserContext.context
        let profileId = try XCTUnwrap(context.profileManager).createProfile(name: "P").id
        let space = try XCTUnwrap(context.spaceManager).createSpace(name: "S", profileId: profileId)
        let controller = try await makeInterfaceWindow(showing: space.id)
        let window = try XCTUnwrap(controller.window)
        defer { window.orderOut(nil) }
        let chrome = controller.chromeView

        let tab = try XCTUnwrap(controller.createTabStateFirst(url: url("/")))
        let view = try XCTUnwrap(controller.tabManager.stitchTabs.view(for: tab.id))
        let content = chrome.convert(controller.contentContainerView.bounds, from: controller.contentContainerView)
        var group: NSView?
        let stacked = await pollUntil {
            group = chrome.embedLayers?.stage.subviews.first
            return view.embedder === chrome && controller.tabManager.tab(for: tab.id)?.title == "First" && group.map { abs($0.frame.minX - content.minX) < 1
                && abs($0.frame.minY - content.minY) < 1 && abs($0.frame.width - content.width) < 1 && abs($0.frame.height - content.height) < 1 } == true
                && group?.subviews.first?.subviews.first?.layer?.sublayers?.isEmpty == false
        }
        XCTAssertTrue(stacked, "the tab is attached over the content area \(content), got \(String(describing: group?.frame))")
        XCTAssertNil(view.superview, "the tab's own view leaves the content area")
        XCTAssertEqual(group?.layer?.cornerRadius, WindowFrameView.contentCornerRadius)
        XCTAssertEqual(group?.layer?.masksToBounds, true)

        // The page's first link fills its top half.
        let point = NSPoint(x: content.minX + 20, y: content.minY + 20)
        XCTAssertTrue(chrome.hitTest(chrome.convert(point, to: chrome.superview)) === chrome, "the chrome takes a click over the tab")
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            let event = try XCTUnwrap(NSEvent.mouseEvent(
                with: type, location: chrome.convert(point, to: nil), modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: type == .leftMouseDown ? 1 : 0
            ))
            if type == .leftMouseDown { chrome.mouseDown(with: event) } else { chrome.mouseUp(with: event) }
        }
        let followed = await pollUntil { controller.tabManager.tab(for: tab.id)?.title == "Second" }
        XCTAssertTrue(followed, "the click reaches the tab, which follows its link")

        // Docked DevTools shows the tab in its own view, under the interface, which then lets its points through.
        controller.showWebInspector(nil)
        let devTools = try XCTUnwrap(view.devTools)
        let frame = try XCTUnwrap(window.contentView?.superview)
        let windowPoint = chrome.convert(point, to: nil)
        let reached = await pollUntil { view.superview != nil && frame.hitTest(frame.convert(windowPoint, from: nil))?.isDescendant(of: view) == true }
        XCTAssertTrue(reached, "a click on the page under docked DevTools reaches the tab's view, not the interface")
        devTools.close()
        let embeddedAgain = await pollUntil { view.embedder === chrome && chrome.hitTest(chrome.convert(point, to: chrome.superview)) === chrome }
        XCTAssertTrue(embeddedAgain, "closing DevTools gives the page back to the interface")
    }

    /// An element over the tab, as a tooltip, has the interface draw the tab in its frame until it goes: the tab stays
    /// attached to its view the whole time, its layers kept.
    func testAnElementOverTheTabKeepsItAttachedOnceItGoes() async throws {
        let context = browserContext.context
        let profileId = try XCTUnwrap(context.profileManager).createProfile(name: "P").id
        let space = try XCTUnwrap(context.spaceManager).createSpace(name: "S", profileId: profileId)
        let cover = """
            (() => {
              const host = window.__liloHost, receive = host.receive;
              host.receive = (message) => {
                if (message?.event !== "probeCover") return receive(message);
                const shown = document.querySelector(".probe-cover");
                if (shown) return shown.remove();
                const element = document.createElement("div");
                element.className = "probe-cover";
                element.style.cssText = "position:fixed;inset:0;z-index:2147483647;background:#f00";
                document.body.append(element);
              };
            })();
            """
        let controller = try await makeInterfaceWindow(showing: space.id, script: cover)
        let window = try XCTUnwrap(controller.window)
        defer { window.orderOut(nil) }
        let chrome = controller.chromeView
        let tab = try XCTUnwrap(controller.createTabStateFirst(url: url("/")))
        let view = try XCTUnwrap(controller.tabManager.stitchTabs.view(for: tab.id))
        let group = { chrome.embedLayers?.stage.subviews.first }
        let layers = { view.page?.attachedView?.layer?.sublayers?.map(ObjectIdentifier.init) ?? [] }
        let lifted = await pollUntil { view.embedder === chrome && group()?.frame.isEmpty == false && !layers().isEmpty }
        XCTAssertTrue(lifted, "the tab is stacked over the interface")
        let attached = layers()

        chrome.deliver(Data(#"{"event":"probeCover"}"#.utf8))
        let drawn = await pollUntil { group()?.frame.isEmpty == true }
        XCTAssertTrue(drawn, "the interface draws the tab under an element over it")
        chrome.deliver(Data(#"{"event":"probeCover"}"#.utf8))
        let back = await pollUntil { group()?.frame.isEmpty == false }
        XCTAssertTrue(back, "the tab is stacked again once the element goes")
        let replaced = await pollUntil(timeout: 1) { layers() != attached }
        XCTAssertFalse(replaced, "the tab keeps its view's layers: it is not attached again")
    }

    /// A tab's page shows in one window at a time: moved to another window's Space, it leaves the first window, whose
    /// next draws take nothing from the second, and each window's layers stay its own tab's as the tab navigates.
    func testATabMovedToAnotherWindowShowsInThatWindowOnly() async throws {
        let context = browserContext.context
        let profileId = try XCTUnwrap(context.profileManager).createProfile(name: "P").id
        let spaces = try XCTUnwrap(context.spaceManager)
        let (first, second) = try (spaces.createSpace(name: "A", profileId: profileId), spaces.createSpace(name: "B", profileId: profileId))
        let one = try await makeInterfaceWindow(showing: first.id)
        let two = try await makeInterfaceWindow(showing: second.id)
        defer { one.window?.orderOut(nil); two.window?.orderOut(nil) }
        let moved = try XCTUnwrap(one.createTabStateFirst(url: url("/")))
        let stays = try XCTUnwrap(two.createTabStateFirst(url: url("/pulse")))
        let views = try [moved, stays].map { try XCTUnwrap(context.stitchTabs.view(for: $0.id)) }
        // The tabs whose page draws under a view of `controller`'s window, by id.
        let shown = { (controller: MainWindowController) in
            views.filter { $0.page?.attachedView.map { $0.window != nil && $0.window === controller.window } == true }.map(\.id)
        }
        let drawn = { (view: StitchTabView) in view.page?.attachedView?.layer?.sublayers?.isEmpty == false }
        let apart = await pollUntil { shown(one) == [moved.id] && shown(two) == [stays.id] && views.allSatisfy(drawn) }
        XCTAssertTrue(apart, "each window shows its own tab, got \(shown(one)) and \(shown(two))")

        try one.moveToSpace(.tab, id: moved.id, targetSpaceId: second.id)
        one.chromeView.updateEmbeds()
        XCTAssertEqual(shown(one), [], "the moved tab leaves the window it left")
        two.activateTabStateFirst(id: moved.id)
        let handed = await pollUntil { shown(two) == [moved.id] && drawn(views[0]) }
        XCTAssertTrue(handed, "the window the tab moved to shows it, got \(shown(two))")

        // The first window draws on, the moved tab navigates: neither takes the tab from the window it is in.
        one.chromeView.updateEmbeds()
        views[0].load(url("/b"))
        let navigated = await pollUntil { two.tabManager.tab(for: moved.id)?.title == "Second" }
        XCTAssertTrue(navigated, "the moved tab navigates in its new window")
        one.chromeView.updateEmbeds()
        let kept = await pollUntil(timeout: 1) { shown(two) != [moved.id] || !drawn(views[0]) }
        XCTAssertFalse(kept, "the first window's draws detach nothing from the second")
        XCTAssertEqual(shown(one), [], "the first window holds no tab's layers")
        XCTAssertEqual(shown(two), [moved.id], "the second window holds its active tab's layers only")
    }

    /// A tab switched away from leaves the window's tree whole: its view, and every layer its page drew in, are out of the
    /// window, whose tree holds the active tab's layers only, either way.
    func testATabSwitchedAwayFromLeavesNoLayerInTheWindow() async throws {
        let context = browserContext.context
        let profileId = try XCTUnwrap(context.profileManager).createProfile(name: "P").id
        let space = try XCTUnwrap(context.spaceManager).createSpace(name: "S", profileId: profileId)
        let controller = try await makeInterfaceWindow(showing: space.id)
        let window = try XCTUnwrap(controller.window)
        defer { window.orderOut(nil) }
        let root = try XCTUnwrap(window.contentView?.superview?.layer)
        let tabs = try [url("/"), url("/pulse")].map { try XCTUnwrap(controller.createTabStateFirst(url: $0)) }
        let views = try tabs.map { try XCTUnwrap(context.stitchTabs.view(for: $0.id)) }
        let inWindow = { (layer: CALayer) in sequence(first: layer, next: \.superlayer).contains { $0 === root } }
        var drawn: [[CALayer]] = [[], []]
        for (shown, hidden) in [(1, 0), (0, 1), (1, 0)] {
            controller.activateTabStateFirst(id: tabs[shown].id)
            let switched = await pollUntil {
                guard let host = views[shown].page?.attachedView, host.window === window, let layers = host.layer?.sublayers,
                      !layers.isEmpty else { return false }
                drawn[shown] = layers
                return true
            }
            XCTAssertTrue(switched, "tab \(shown) draws in the window")
            XCTAssertNil(views[hidden].window, "tab \(hidden)'s view is out of the window")
            XCTAssertFalse(views[hidden].page?.attachedView?.window === window, "tab \(hidden)'s page draws under no view of the window")
            XCTAssertFalse(drawn[hidden].contains(where: inWindow), "no layer tab \(hidden) drew in stays in the window")
        }
    }

    /// Every view under `root`, depth first.
    private func views(in root: NSView) -> [NSView] { root.subviews.flatMap { [$0] + views(in: $0) } }

    private func texts(in root: NSView) -> [String] { views(in: root).compactMap { ($0 as? NSTextField)?.stringValue ?? ($0 as? NSTextView)?.string } }

    func testAHostedPageDrawsItsFrame() async throws {
        XCTAssertTrue(StitchSessionRef.isAvailable, "the build ships the hosted library and its helper")
        let session = try StitchSessionRef.shared(identifier: "test-\(UUID().uuidString)", directory: nil)
        let page = try StitchHostedPage(session: session, url: url("/b").absoluteString, width: 64, height: 48, scale: 1)
        try page.setVisibility(StitchViewRef.Visibility.visible)
        var pixel: (UInt8, UInt8, UInt8)?
        unsafe page.onUpdate = { update in
            for unsafe event in unsafe UnsafeBufferPointer(start: update.pointee.events, count: update.pointee.event_count) {
                guard unsafe event.kind == UInt32(STITCH_EVENT_SNAPSHOT), let pointer = unsafe event.surface else { continue }
                let surface = unsafe Unmanaged<IOSurface>.fromOpaque(pointer).takeUnretainedValue()
                unsafe surface.lock(options: .readOnly, seed: nil)
                defer { unsafe surface.unlock(options: .readOnly, seed: nil) }
                let row = unsafe surface.baseAddress.advanced(by: 24 * surface.bytesPerRow).assumingMemoryBound(to: UInt8.self)
                pixel = unsafe (row[32 * 4], row[32 * 4 + 1], row[32 * 4 + 2])
            }
        }
        let drawn = await pollUntil {
            if page.title == "Second" { try? page.snapshot(scale: 1, tag: 1) }
            return pixel.map { $0 == (0, 0, 255) } == true
        }
        XCTAssertTrue(drawn, "the page's red background reaches its snapshot, got \(String(describing: pixel))")
    }

    /// A shown tab's frames go into the layers Stitch adds under its view.
    func testAShownTabDrawsInLayersUnderItsView() async throws {
        XCTAssertTrue(StitchSessionRef.isAvailable, "the build ships the hosted library and its helper")
        let session = try StitchSessionRef.shared(identifier: "test-\(UUID().uuidString)", directory: nil)
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 200, height: 150), styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.alphaValue = 0
        window.ignoresMouseEvents = true
        let view = StitchTabView(id: UUID(), session: session, frame: NSRect(x: 0, y: 0, width: 200, height: 150))
        defer { view.close(); window.orderOut(nil) }
        try XCTUnwrap(window.contentView).addSubview(view)
        window.orderFrontRegardless()
        view.load(url("/pulse"))
        let attached = await pollUntil { view.isShown && view.layer?.sublayers?.isEmpty == false }
        XCTAssertTrue(attached, "the tab's layers never went under its view")
    }

    func testANewSessionConnectsToItsFirstPagesOriginBeforeItsPageIsMade() async throws {
        let tabs = StitchTabHost()
        tabs.settingsStore = browserContext.context.settingsStore
        let dataStore = WKEngineDataStore(backingStore: .nonPersistent(), identifier: "test-\(UUID().uuidString)")
        let id = UUID()
        defer { tabs.forget(id) }
        _ = try XCTUnwrap(tabs.ensureView(for: id, dataStore: dataStore, url: url("/")))
        let connected = await pollUntil(timeout: 3) { self.server.connections > 0 }
        XCTAssertTrue(connected, "the session preconnects to the origin of the page it is made for")
        XCTAssertTrue(requests.withLock { $0.isEmpty }, "a preconnect sends no request")
    }

    /// Settings' clear, its removal of one site's data, chrome.browsingData and clear on quit each clear the profile's Stitch
    /// session too; quit starts none for the profiles that never ran on Stitch.
    func testTheProfilesClearsReachItsStitchSession() async throws {
        let window = try makeWindow()
        let registry = try XCTUnwrap(window.tabManager.extensionRegistry)
        let folder = try makeExtension(["manifest.json": #"{"manifest_version": 3, "name": "Clear", "version": "1.0", "permissions": ["browsingData"]}"#])
        defer { try? FileManager.default.removeItem(at: folder) }
        try await registry.load(from: folder)
        let extensionId = try XCTUnwrap(registry.loadedExtensions.first?.id)
        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/storage")))
        XCTAssertNotNil(window.tabManager.stitchTabs.view(for: tab.id))
        var title = ""
        /// What the page found stored, its local storage then its cookies, once it loaded again.
        func stored(reload: Bool = true) async -> String {
            let previous = title
            if reload { window.tabManager.reloadActiveTab() }
            _ = await pollUntil {
                title = window.tabManager.tab(for: tab.id)?.title ?? ""
                return title != previous && title.split(separator: " ").count == 3
            }
            return title.split(separator: " ").prefix(2).joined(separator: " ")
        }
        func settings(_ action: String, _ payload: [String: Any]) async throws {
            let handler = try XCTUnwrap(window.bridgeRouter.handlers[action])
            _ = await handler.handle(message: try XCTUnwrap(BridgeMessage(dictionary: ["action": action, "payload": payload])))
        }
        let clears: [(String, () async throws -> Void)] = [
            ("Settings' clear", { try await settings("clearBrowsingData", ["kinds": ["siteData"], "range": "hour"]) }),
            ("Settings' removal of the site's data", { try await settings("removeWebsiteData", ["name": "127.0.0.1"]) }),
        ] + [["origins": [url("/").absoluteString]], ["excludeOrigins": ["https://other.example"]]].map { options in
            ("chrome.browsingData with \(options.keys.first ?? "")", {
                let (_, error) = await window.context.engineFactory.gapRouter.route(
                    namespace: "browsingData", method: "remove", params: ["options": options, "dataToRemove": ["localStorage": true, "cookies": true]],
                    extensionId: extensionId, fromWorker: true, registry: registry)
                XCTAssertNil(error)
            })
        } + [("clear on quit", { await window.clearPersistentSiteData() })]
        let first = await stored(reload: false)
        XCTAssertEqual(first, "none none")
        for (name, clear) in clears {
            let kept = await stored()
            XCTAssertEqual(kept, "1 kept=1", "the page stored its data before \(name)")
            try await clear()
            let left = await stored()
            XCTAssertEqual(left, "none none", "\(name) leaves the Stitch session's storage and cookies")
        }
        let profiles = try XCTUnwrap(window.context.profileManager?.profiles).map { "persistent:\($0.id.uuidString)" }
        let running = Set(StitchSessionRef.live.map(\.identifier)).intersection(profiles)
        XCTAssertEqual(running.count, 1, "clear on quit starts no session for a profile that never ran on Stitch, got \(running)")
    }

    /// A profile whose Stitch data cannot be opened has nothing to clear: its clears end, as one that ran does, and no
    /// session opened for them is kept, two at once included.
    func testAClearOfAProfileThatCannotOpenEnds() async throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("stitch-clear-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: folder) }
        let id = UUID().uuidString
        let dataStore = WKEngineDataStore(backingStore: .nonPersistent(), identifier: "persistent:\(id)")
        defer { StitchSessionRef.end(dataStore.identifier) }
        let profile = folder.appendingPathComponent("Profiles").appendingPathComponent(id)
        try FileManager.default.createDirectory(at: profile, withIntermediateDirectories: true)
        // A file where the profile's folder goes: the profile is never built.
        try Data().write(to: profile.appendingPathComponent("Stitch"))
        let tabs = try stitchTabs(in: folder)
        let ended = expectation(description: "the clears of a profile that cannot be built end")
        ended.expectedFulfillmentCount = 2
        for _ in 0..<2 {
            Task {
                await tabs.clear(dataStore, StitchSessionRef.allData)
                ended.fulfill()
            }
        }
        await fulfillment(of: [ended], timeout: 15)
        let gone = await pollUntil { !StitchSessionRef.live.contains { $0.identifier == dataStore.identifier } }
        XCTAssertTrue(gone, "a session opened only to clear is not kept")
    }

    /// A small MV3 extension: a content script that stores a value, reads it back and shows it in the title, and a static
    /// declarativeNetRequest rule that blocks a tracker image.
    private func makeExtension(_ given: [String: String]? = nil) throws -> URL {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("stitch-extension-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let files = given ?? [
            "manifest.json": """
            {"manifest_version": 3, "name": "Probe", "version": "1.0", "permissions": ["storage", "declarativeNetRequest"],
             "host_permissions": ["<all_urls>"],
             "content_scripts": [{"matches": ["http://127.0.0.1/*"], "js": ["content.js"], "run_at": "document_idle"}],
             "declarative_net_request": {"rule_resources": [{"id": "block", "enabled": true, "path": "rules.json"}]}}
            """,
            "content.js": """
            chrome.storage.local.set({probe: 42}).then(() => chrome.storage.local.get('probe'))
                .then(items => { document.title = 'stored:' + items.probe })
            """,
            "rules.json": """
            [{"id": 1, "priority": 1, "action": {"type": "block"}, "condition": {"urlFilter": "/tracker.png", "resourceTypes": ["image"]}}]
            """
        ]
        for (name, text) in files { try text.write(to: folder.appendingPathComponent(name), atomically: true, encoding: .utf8) }
        return folder
    }

    func testAnInstalledExtensionRunsInStitchTabsAndLeavesWithItsUninstall() async throws {
        let window = try makeWindow()
        let registry = try XCTUnwrap(window.tabManager.extensionRegistry)
        let folder = try makeExtension()
        defer { try? FileManager.default.removeItem(at: folder) }
        try await registry.load(from: folder)
        let id = try XCTUnwrap(registry.loadedExtensions.first?.id)

        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/extension")))
        XCTAssertNotNil(window.tabManager.stitchTabs.view(for: tab.id))
        var title: String?
        var ran = await pollUntil {
            title = window.tabManager.tab(for: tab.id)?.title
            return title == "stored:42"
        }
        XCTAssertTrue(ran, "the content script runs and its storage round trip ends, got \(String(describing: title))")
        XCTAssertFalse(requests.withLock { $0.contains("/tracker.png") }, "the extension's static rule blocks the tracker")

        await registry.unload(extensionId: id)
        window.tabManager.reloadActiveTab()
        ran = await pollUntil { self.requests.withLock { $0.contains("/tracker.png") } }
        XCTAssertTrue(ran, "an uninstalled extension blocks nothing in the pages loaded after")
        let plain = await pollUntil { window.tabManager.tab(for: tab.id)?.title == "Plain" }
        XCTAssertTrue(plain, "nor runs its content script")
    }

    /// The extension calls a Stitch tab leaves to Lilo: tabs and windows through Lilo's commands, the action badge and the
    /// context menu items its background sets, and the clicks on them as its events.
    func testAStitchTabsExtensionDrivesLilosTabsToolbarAndContextMenu() async throws {
        let window = try makeWindow()
        let registry = try XCTUnwrap(window.tabManager.extensionRegistry)
        let folder = try makeExtension([
            "manifest.json": """
            {"manifest_version": 3, "name": "Asks", "version": "1.0", "permissions": ["tabs", "contextMenus"],
             "host_permissions": ["<all_urls>"], "action": {}, "background": {"service_worker": "background.js"},
             "content_scripts": [{"matches": ["http://127.0.0.1/*"], "js": ["content.js"]}]}
            """,
            "content.js": """
            if (location.pathname === '/extension') chrome.runtime.sendMessage('go').then(result => { document.title = result })
            """,
            "background.js": """
            chrome.runtime.onMessage.addListener((message, sender, reply) => {
              (async () => {
                const active = await chrome.tabs.query({active: true, windowId: sender.tab.windowId})
                await chrome.action.setBadgeText({text: '7', tabId: sender.tab.id})
                chrome.contextMenus.create({id: 'probe', title: 'Probe item', contexts: ['page']})
                const created = await chrome.tabs.create({url: sender.tab.url.replace('/extension', '/b'), active: false})
                const windows = await chrome.windows.getAll()
                await chrome.tabs.remove(created.id)
                return [active.length, active[0]?.id === sender.tab.id, created.id !== sender.tab.id, windows.length > 0].join(',')
              })().then(reply, error => reply('error:' + error.message))
              return true
            })
            chrome.contextMenus.onClicked.addListener((info, tab) => {
              if (info.menuItemId === 'probe') chrome.tabs.update(tab.id, {url: info.pageUrl.replace('/extension', '/popup')})
            })
            chrome.action.onClicked.addListener(tab => chrome.action.setBadgeText({text: 'hit', tabId: tab.id}))
            """
        ])
        defer { try? FileManager.default.removeItem(at: folder) }
        try await registry.load(from: folder)
        let id = try XCTUnwrap(registry.loadedExtensions.first?.id)

        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/extension")))
        let view = try XCTUnwrap(window.tabManager.stitchTabs.view(for: tab.id))
        var title: String?
        let answered = await pollUntil {
            title = window.tabManager.tab(for: tab.id)?.title
            return title?.contains(",") == true
        }
        XCTAssertTrue(answered, "the background answers, got \(String(describing: title))")
        XCTAssertEqual(title, "1,true,true,true", "only the shown tab is active, a new tab opens as Lilo's, windows list")
        let closed = await pollUntil { window.tabManager.openTabs.count == 1 }
        XCTAssertTrue(closed, "tabs.remove closes the tab it opened")
        let adapter = window.tabManager.tabAdapter(for: tab.id)
        let badge = { registry.extensionBridgePayloads(activeTab: adapter).first { $0["id"] as? String == id }?["badgeText"] as? String }
        XCTAssertEqual(badge(), "7", "the toolbar shows the badge the Stitch background set for the tab")

        let pressed = StitchHostedPage.ContextMenu(point: .zero, media: 0, isEditable: false, linkURL: nil, sourceURL: nil, selection: "")
        let item = try XCTUnwrap(window.tabManager.stitchTabs.extensionMenuItems(for: pressed, of: view).first)
        XCTAssertEqual(item.title, "Probe item")
        NSApp.sendAction(try XCTUnwrap(item.action), to: item.target, from: item)
        let navigated = await pollUntil { window.tabManager.tab(for: tab.id)?.title == "Popup" }
        XCTAssertTrue(navigated, "contextMenus.onClicked reaches the background with the tab, whose tabs.update navigates it")

        XCTAssertTrue(registry.performsActionOnStitch(id, tab: adapter), "an action without a popup clicks in the Stitch background")
        let clicked = await pollUntil { badge() == "hit" }
        XCTAssertTrue(clicked, "action.onClicked runs with the tab, got \(String(describing: badge()))")
    }

    /// (a) On regular profile startup, already-installed extensions resume with `STITCH_EXTENSION_RESUME` so
    /// `runtime.onInstalled` does not re-fire and service workers stay dormant until an event wakes them.
    func testResumingAnInstalledExtensionOnRestartSkipsOnInstalledAndWakesLazily() async throws {
        let profileDir = FileManager.default.temporaryDirectory.appendingPathComponent("stitch-resume-\(UUID().uuidString)")
        let extFolder = try makeExtension([
            "manifest.json": """
            {"manifest_version": 3, "name": "ResumeProbe", "version": "1.0", "permissions": ["storage"],
             "host_permissions": ["<all_urls>"], "background": {"service_worker": "background.js"},
             "content_scripts": [{"matches": ["http://127.0.0.1/*"], "js": ["content.js"], "run_at": "document_idle"}]}
            """,
            "background.js": """
            let write = Promise.resolve();
            chrome.runtime.onInstalled.addListener(() => {
              write = write.then(async () => {
                const cur = await chrome.storage.local.get('installs');
                await chrome.storage.local.set({installs: (cur.installs || 0) + 1});
              });
            });
            chrome.runtime.onMessage.addListener((_msg, _sender, reply) => {
              write.then(() => chrome.storage.local.get('installs')).then(d => reply('installs:' + (d.installs || 0)));
              return true;
            });
            """,
            "content.js": """
            if (location.pathname === '/extension') {
              const poll = () => chrome.runtime.sendMessage('ping').then(res => {
                document.title = res;
                if (res === 'installs:0') setTimeout(poll, 40);
              });
              poll();
            }
            """
        ])
        defer {
            try? FileManager.default.removeItem(at: profileDir)
            try? FileManager.default.removeItem(at: extFolder)
        }

        let profileId = UUID().uuidString
        let dataStore = WKEngineDataStore(backingStore: .nonPersistent(), identifier: "persistent:\(profileId)")
        let tabs = try stitchTabs(in: profileDir)
        let extId = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"

        // First run: fresh install (resume = false) fires runtime.onInstalled once.
        do {
            let session1 = try tabs.session(of: dataStore)
            session1.setExtensions([extId: StitchExtensionLoad(path: extFolder.path, version: "1.0", resume: false)])
            let view1 = StitchTabView(id: UUID(), session: session1)
            view1.load(url("/extension"))
            let firstInstalled = await pollUntil { view1.page?.title == "installs:1" }
            XCTAssertTrue(firstInstalled, "fresh load fires onInstalled once, got \(String(describing: view1.page?.title))")
            view1.close()
        }
        await quit(dataStore)

        // Second run: regular profile restart with STITCH_EXTENSION_RESUME restores listeners without re-firing onInstalled.
        let session2 = try tabs.session(of: dataStore)
        defer { StitchSessionRef.end(dataStore.identifier) }
        session2.setExtensions([extId: StitchExtensionLoad(path: extFolder.path, version: "1.0", resume: true)])
        let view2 = StitchTabView(id: UUID(), session: session2)
        defer { view2.close() }
        view2.load(url("/extension"))
        let resumed = await pollUntil { view2.page?.title == "installs:1" }
        XCTAssertTrue(resumed, "resumed extension keeps installs:1 without re-firing onInstalled, got \(String(describing: view2.page?.title))")

        // Registry startup vs fresh install flag alignment.
        let window = try makeWindow()
        let registry = try XCTUnwrap(window.tabManager.extensionRegistry)
        try await registry.load(from: extFolder, extensionId: extId, as: .startup)
        XCTAssertEqual(registry.stitchExtensions(private: false)[extId]?.resume, true, "startup load resumes in regular sessions")
        XCTAssertNil(registry.stitchExtensions(private: true)[extId], "private session omits extensions without incognito access")
    }

    /// (b) Native Chrome Web Store install confirmation (cancel + approve), CRX unpack/load, and `management.setEnabled` / `uninstall`.
    func testChromeWebStoreInstallCancelCompleteAndManagementSetEnabledUninstall() async throws {
        let window = try makeWindow()
        let registry = try XCTUnwrap(window.tabManager.extensionRegistry)
        let stitchTabs = window.tabManager.stitchTabs
        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/b")))
        let session = try XCTUnwrap(stitchTabs.view(for: tab.id)?.session)

        let extId = "cccccccccccccccccccccccccccccccc"
        let cwsFolder = try makeExtension([
            "manifest.json": """
            {"manifest_version": 3, "name": "StoreWidget", "version": "2.0", "permissions": ["storage"],
             "host_permissions": ["https://example.com/*"]}
            """
        ])
        defer { try? FileManager.default.removeItem(at: cwsFolder) }

        func routeCWS(_ method: String, _ args: String) -> [String: Any]? {
            var caller = "chrome-webstore"
            var m = method
            var a = args
            var out = unsafe LiloBytes(start: nil, length: 0)
            caller.withUTF8 { cb in
                m.withUTF8 { mb in
                    a.withUTF8 { ab in
                        unsafe lilo_ext_handle_event(
                            session.handle.raw, nil, false, 0,
                            cb.baseAddress, cb.count,
                            mb.baseAddress, mb.count,
                            ab.baseAddress, ab.count,
                            -1, &out
                        )
                    }
                }
            }
            defer { unsafe lilo_core_free(out) }
            guard unsafe out.length > 0, let ptr = unsafe out.start else { return nil }
            return (try? JSONSerialization.jsonObject(with: unsafe Data(bytes: ptr, count: out.length))) as? [String: Any]
        }

        // 1x1 transparent PNG base64 for icon verification.
        let pngBase64 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=="
        let beginArgs = """
        [{"id":"\(extId)","manifest":"{\\"manifest_version\\":3,\\"name\\":\\"StoreWidget\\",\\"version\\":\\"2.0\\",\\"permissions\\":[\\"storage\\"],\\"host_permissions\\":[\\"https://example.com/*\\"]}","iconUrl":"data:image/png;base64,\(pngBase64)"}]
        """

        // 1. User cancels install confirmation -> completeInstall is refused.
        var reviewed: ExtensionInstallReview?
        var receivedIcon: NSImage?
        stitchTabs.webstoreConfirmHandler = { review, icon in
            reviewed = review
            receivedIcon = icon
            return false
        }
        let cancelDir = try XCTUnwrap(routeCWS("webstorePrivate.beginInstallWithManifest3", beginArgs))
        XCTAssertEqual(cancelDir["action"] as? String, "webstoreBeginInstall")
        session.onExtensionDirective?(session, cancelDir, nil)
        let sawCancel = await pollUntil { reviewed != nil }
        XCTAssertTrue(sawCancel)
        XCTAssertEqual(reviewed?.name, "StoreWidget")
        XCTAssertEqual(reviewed?.permissions, ["storage"])
        XCTAssertNotNil(receivedIcon, "Web Store icon data URL decodes into NSImage")
        XCTAssertNil(routeCWS("webstorePrivate.completeInstall", "[\"\(extId)\"]"), "unapproved completeInstall is rejected in Rust")

        // 2. User approves -> completeInstall installs into registry and Stitch.
        var approvedPrompted = false
        stitchTabs.webstoreConfirmHandler = { _, _ in
            approvedPrompted = true
            return true
        }
        stitchTabs.webstoreDownloadHandler = { id in
            XCTAssertEqual(id, extId)
            return cwsFolder
        }
        let approveDir = try XCTUnwrap(routeCWS("webstorePrivate.beginInstallWithManifest3", beginArgs))
        session.onExtensionDirective?(session, approveDir, nil)
        let sawApprove = await pollUntil { approvedPrompted }
        XCTAssertTrue(sawApprove)
        // Allow confirmWebStoreInstall task to mark approval before completeInstall.
        var completeDir: [String: Any]?
        let gotComplete = await pollUntil {
            completeDir = routeCWS("webstorePrivate.completeInstall", "[\"\(extId)\"]")
            return completeDir != nil
        }
        XCTAssertTrue(gotComplete, "approved beginInstall unlocks completeInstall")
        session.onExtensionDirective?(session, try XCTUnwrap(completeDir), nil)
        let installed = await pollUntil { registry.loadedExtensions.contains { $0.id == extId } && session.hasExtensions }
        XCTAssertTrue(installed, "completeInstall loads the extension into Lilo and Stitch")

        // 3. management.setEnabled(false) then (true).
        let disableDir = try XCTUnwrap(routeCWS("management.setEnabled", "[\"\(extId)\", false]"))
        session.onExtensionDirective?(session, disableDir, nil)
        let disabled = await pollUntil { !registry.loadedExtensions.contains { $0.id == extId } }
        XCTAssertTrue(disabled, "management.setEnabled(false) disables the extension")

        let enableDir = try XCTUnwrap(routeCWS("management.setEnabled", "[\"\(extId)\", true]"))
        session.onExtensionDirective?(session, enableDir, nil)
        let reenabled = await pollUntil { registry.loadedExtensions.contains { $0.id == extId } }
        XCTAssertTrue(reenabled, "management.setEnabled(true) re-enables the extension")

        // 4. management.uninstall with showConfirmDialog: cancel keeps it, approve removes it.
        var confirmCalls = 0
        stitchTabs.managementConfirmHandler = { _, _ in
            confirmCalls += 1
            return confirmCalls >= 2
        }
        let uninstallDir = try XCTUnwrap(routeCWS("management.uninstall", "[\"\(extId)\", {\"showConfirmDialog\": true}]"))
        session.onExtensionDirective?(session, uninstallDir, nil)
        let firstAsked = await pollUntil { confirmCalls == 1 }
        XCTAssertTrue(firstAsked)
        XCTAssertTrue(registry.loadedExtensions.contains { $0.id == extId }, "cancelled uninstall keeps extension installed")

        session.onExtensionDirective?(session, uninstallDir, nil)
        let uninstalled = await pollUntil { !registry.loadedExtensions.contains { $0.id == extId } && !session.hasExtensions }
        XCTAssertTrue(uninstalled, "confirmed management.uninstall removes extension from Lilo and Stitch")
    }

    /// (c) `action.openPopup` opens a live `STITCH_VIEW_POPUP` view on both regular and private (incognito) Stitch sessions.
    func testActionOpenPopupOpensNativeStitchPopupInNormalAndPrivateWindows() async throws {
        let window = try makeWindow()
        let registry = try XCTUnwrap(window.tabManager.extensionRegistry)
        let stitchTabs = window.tabManager.stitchTabs
        let folder = try makeExtension([
            "manifest.json": """
            {"manifest_version": 3, "name": "PopupProbe", "version": "1.0", "permissions": ["tabs"],
             "action": {"default_popup": "popup.html"},
             "background": {"service_worker": "background.js"}}
            """,
            "background.js": "self.addEventListener('activate', () => {});",
            "popup.html": "<!doctype html><title>popup-ready</title><script src='popup.js'></script>",
            "popup.js": "document.title = 'popup-ran';"
        ])
        defer { try? FileManager.default.removeItem(at: folder) }
        try await registry.load(from: folder)
        let id = try XCTUnwrap(registry.loadedExtensions.first?.id)
        await registry.access.update(id) { $0.allowsPrivateAccess = true }

        // Normal window popup via action click -> Stitch action.openPopup notice -> STITCH_VIEW_POPUP.
        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/b")))
        let view = try XCTUnwrap(stitchTabs.view(for: tab.id))
        let adapter = window.tabManager.tabAdapter(for: tab.id)
        let dispatched = await pollUntil {
            view.page?.extensionTabId != nil && registry.performsActionOnStitch(id, tab: adapter)
        }
        XCTAssertTrue(dispatched, "action.onClicked dispatches once extension finishes loading in Stitch")

        let normalOpened = await pollUntil { stitchTabs.activeExtensionPopup?.page?.title == "popup-ran" }
        XCTAssertTrue(normalOpened, "normal action.openPopup opens a live STITCH_VIEW_POPUP, got \(String(describing: stitchTabs.activeExtensionPopup?.page?.title))")
        XCTAssertEqual(stitchTabs.activeExtensionPopup?.incognito, false)
        XCTAssertEqual(stitchTabs.activeExtensionPopup?.session.isPrivate, false)
        let popupURL = try XCTUnwrap(stitchTabs.activeExtensionPopup?.urlString)
        stitchTabs.activeExtensionPopup?.close()
        XCTAssertNil(stitchTabs.activeExtensionPopup)

        // Private (incognito) window popup opens on the private Stitch session.
        let privateStore = WKEngineDataStore(backingStore: .nonPersistent(), identifier: "ephemeral:\(UUID().uuidString)")
        let privateView = try XCTUnwrap(stitchTabs.makeView(dataStore: privateStore, extensions: registry, url: url("/b")))
        defer { privateView.close() }
        privateView.load(url("/b"))
        let privateReady = await pollUntil { privateView.page?.extensionTabId != nil && privateView.session.hasExtensions }
        XCTAssertTrue(privateReady)
        let privateTabId = try XCTUnwrap(privateView.page?.extensionTabId)

        stitchTabs.openExtensionPopup(
            extensionId: id, urlString: popupURL, windowId: 99, tabId: privateTabId, incognito: true,
            sourceSession: privateView.session, registry: registry
        )
        let privateOpened = await pollUntil { stitchTabs.activeExtensionPopup?.page?.title == "popup-ran" }
        XCTAssertTrue(privateOpened, "private action.openPopup opens a live STITCH_VIEW_POPUP on the private session")
        XCTAssertEqual(stitchTabs.activeExtensionPopup?.incognito, true)
        XCTAssertEqual(stitchTabs.activeExtensionPopup?.session.isPrivate, true)
        stitchTabs.activeExtensionPopup?.close()
    }

    /// (d) Opening DevTools launches hidden `STITCH_VIEW_DEVTOOLS` pages for extensions declaring `devtools_page`,
    /// exposes React-DevTools-style panels created via `chrome.devtools.panels.create`, and destroys them on close.
    func testDevToolsExtensionPanelRegistersAndCleansUpOnDevToolsClose() async throws {
        let window = try makeWindow()
        let registry = try XCTUnwrap(window.tabManager.extensionRegistry)
        let stitchTabs = window.tabManager.stitchTabs
        let folder = try makeExtension([
            "manifest.json": """
            {"manifest_version": 3, "name": "ReactDevToolsProbe", "version": "1.0",
             "devtools_page": "devtools.html"}
            """,
            "devtools.html": "<!doctype html><script src='devtools.js'></script>",
            "devtools.js": "chrome.devtools.panels.create('Components', 'icon.png', 'panel.html', () => {});",
            "panel.html": "<!doctype html><title>components-panel</title><script src='panel.js'></script>",
            "panel.js": "document.title = 'components-live';"
        ])
        defer { try? FileManager.default.removeItem(at: folder) }
        try await registry.load(from: folder)

        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/b")))
        let view = try XCTUnwrap(stitchTabs.view(for: tab.id))
        let ready = await pollUntil { view.page?.extensionTabId != nil && view.session.hasExtensions }
        XCTAssertTrue(ready)
        let tabId = try XCTUnwrap(view.page?.extensionTabId)

        let devTools = try XCTUnwrap(view.showDevTools())
        let registered = await pollUntil { devTools.extensionPanels.contains { $0.title == "Components" } }
        XCTAssertTrue(registered, "devtools_page registers its Components panel via STITCH_VIEW_DEVTOOLS")

        let panel = try XCTUnwrap(devTools.extensionPanels.first { $0.title == "Components" })
        devTools.selectExtensionPanel(id: panel.panelId)
        let panelLoaded = await pollUntil { devTools.activeExtensionPanelPage?.title == "components-live" }
        XCTAssertTrue(panelLoaded, "selected extension DevTools panel renders live in STITCH_VIEW_DEVTOOLS")

        devTools.close()
        XCTAssertTrue(devTools.extensionPanels.isEmpty)
        XCTAssertNil(devTools.activeExtensionPanelPage)
        let stateAfterClose = view.session.devToolsExtensionState(for: tabId)
        let panelsAfterClose = stateAfterClose?["panels"] as? [[String: Any]] ?? []
        XCTAssertTrue(panelsAfterClose.isEmpty, "closing DevTools cleans up all Rust extension DevTools state and views")
    }

    /// (e) Non-private history visits publish `history.onVisited` directly from Rust to regular Stitch extensions,
    /// while private visits stay fail-closed and never publish.
    func testNonPrivateHistoryPublishesToStitchExtensionWhilePrivateVisitsStayFailClosed() async throws {
        let window = try makeWindow()
        let registry = try XCTUnwrap(window.tabManager.extensionRegistry)
        let core = try XCTUnwrap(window.profileContext?.history)
        let folder = try makeExtension([
            "manifest.json": """
            {"manifest_version": 3, "name": "HistoryProbe", "version": "1.0", "permissions": ["history", "storage"],
             "host_permissions": ["<all_urls>"], "background": {"service_worker": "background.js"},
             "content_scripts": [{"matches": ["http://127.0.0.1/*"], "js": ["content.js"], "run_at": "document_idle"}]}
            """,
            "background.js": """
            const seen = [];
            chrome.history.onVisited.addListener(item => {
              if (item && item.url) seen.push(item.url);
            });
            chrome.runtime.onMessage.addListener((msg, _sender, reply) => {
              reply(msg === 'ready' ? 'ready' : seen.join('|'));
              return false;
            });
            """,
            "content.js": """
            if (location.pathname === '/extension') {
              chrome.runtime.sendMessage('ready').then(() => {
                document.title = 'ready';
                const poll = () => chrome.runtime.sendMessage('seen').then(res => {
                  if (res) document.title = 'seen:' + res;
                  setTimeout(poll, 50);
                });
                poll();
              });
            }
            """
        ])
        defer { try? FileManager.default.removeItem(at: folder) }
        try await registry.load(from: folder)

        let tab = try XCTUnwrap(window.createTabStateFirst(url: url("/extension")))
        let view = try XCTUnwrap(window.tabManager.stitchTabs.view(for: tab.id))
        let ready = await pollUntil {
            let title = view.page?.title ?? ""
            return title == "ready" || title.hasPrefix("seen:")
        }
        XCTAssertTrue(ready, "service worker loaded and registered history.onVisited listener")

        // Private source is fail-closed and dropped.
        XCTAssertFalse(
            view.session.publishExtensionDataEvent(
                "history.onVisited",
                args: [["id": "p1", "url": "https://example.com/private-secret", "title": "Secret", "visitCount": 1]],
                isPrivateSource: true
            ),
            "private source events must be dropped fail-closed"
        )

        // Regular LiloCore history visit publishes automatically from Rust to the attached Stitch session.
        try core.recordVisit(url: "https://example.com/public-article", title: "Public Article")
        let sawPublic = await pollUntil {
            view.page?.title.contains("https://example.com/public-article") == true
        }
        XCTAssertTrue(sawPublic, "regular history visit fires history.onVisited in Stitch extension, got \(String(describing: view.page?.title))")
        XCTAssertFalse(
            view.page?.title.contains("private-secret") == true,
            "private visit must never reach history.onVisited"
        )
    }

    /// A profile's Stitch tabs, on a temporary profile whose WebKit store is in memory: `quit` stands in for a quit.
    private func stitchTabs(in folder: URL) throws -> StitchTabHost {
        let tabs = StitchTabHost()
        tabs.settingsStore = try XCTUnwrap(browserContext.context.settingsStore)
        tabs.appSupportDirectory = folder.path
        return tabs
    }

    /// The profile's session ends, and WebKit forgets its session cookies, as its network process does at a quit.
    private func quit(_ dataStore: WKEngineDataStore) async {
        StitchSessionRef.end(dataStore.identifier)
        let ended = await pollUntil { !StitchSessionRef.live.contains { $0.identifier == dataStore.identifier } }
        XCTAssertTrue(ended, "the session ends with the profile's")
        let store = dataStore.backingStore.httpCookieStore
        for cookie in await store.allCookies() where cookie.isSessionOnly { await store.deleteCookie(cookie) }
    }

    /// The cookies a new load of the view sends the test server; nil when it does not load.
    private func sent(by view: StitchTabView) async -> Set<String>? {
        let load = UUID().uuidString
        view.load(url("/echo-cookie?\(load)"))
        var title = ""
        guard await pollUntil({
            title = view.page?.title ?? ""
            return title.hasPrefix("cookies \(load):")
        }) else { return nil }
        return Set(title.dropFirst("cookies \(load):".count).split(separator: ";").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty })
    }

    /// A one-page file in WebKit's `Cookies.binarycookies` layout of host-only cookies of `host`, expiries since 2001.
    private func binaryCookies(_ cookies: [(name: String, expiry: Double)], host: String) -> Data {
        var records = Data()
        var offsets: [UInt32] = []
        for cookie in cookies {
            offsets.append(UInt32(12 + cookies.count * 4 + records.count))
            let strings = [host, cookie.name, "/", "1"]
            var words = [UInt32](repeating: 0, count: 10)
            var at: UInt32 = 56
            for (index, text) in strings.enumerated() {
                words[4 + index] = at
                at += UInt32(text.utf8.count + 1)
            }
            words[0] = at
            for word in words { withUnsafeBytes(of: word.littleEndian) { records.append(contentsOf: $0) } }
            for _ in 0..<2 { withUnsafeBytes(of: cookie.expiry.bitPattern.littleEndian) { records.append(contentsOf: $0) } }
            for text in strings { records.append(contentsOf: Array(text.utf8) + [0]) }
        }
        var page = Data([0, 0, 1, 0])
        for word in [UInt32(cookies.count)] + offsets + [0] { withUnsafeBytes(of: word.littleEndian) { page.append(contentsOf: $0) } }
        page.append(records)
        var file = Data("cook".utf8)
        for word in [UInt32(1), UInt32(page.count)] { withUnsafeBytes(of: word.bigEndian) { file.append(contentsOf: $0) } }
        file.append(page)
        return file
    }

    func testACopyOfLiloImportsItsLastingWebKitCookiesOnce() async throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("stitch-copy-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: folder) }
        let id = UUID().uuidString
        let dataStore = WKEngineDataStore(backingStore: .nonPersistent(), identifier: "persistent:\(id)")
        let profile = folder.appendingPathComponent("Profiles").appendingPathComponent(id)
        try FileManager.default.createDirectory(at: profile, withIntermediateDirectories: true)
        let source = folder.appendingPathComponent("Cookies.binarycookies")
        let now = Date().timeIntervalSinceReferenceDate
        let bytes = binaryCookies([("lilo", now + 3600), ("session", 0), ("expired", now - 3600)], host: try XCTUnwrap(url("/").host))
        try bytes.write(to: source)
        let pending = profile.appendingPathComponent("cookies-from-lilo")
        try Data(source.path(percentEncoded: false).utf8).write(to: pending)

        let tabs = try stitchTabs(in: folder)
        let tabId = UUID()
        defer { tabs.forget(tabId); StitchSessionRef.end(dataStore.identifier) }
        let view = try XCTUnwrap(tabs.ensureView(for: tabId, dataStore: dataStore))
        let inStitch = await sent(by: view)
        XCTAssertEqual(inStitch, ["lilo=1"], "the lasting cookie is in, the session and expired ones are not")
        XCTAssertFalse(FileManager.default.fileExists(atPath: pending.path), "the import runs once")
        XCTAssertEqual(try Data(contentsOf: source), bytes, "the source is only read")
    }

    func testAProfilesSessionOutlivesItsLastTabAndKeepsItsSessionCookies() async throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("stitch-run-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: folder) }
        let settings = try XCTUnwrap(browserContext.context.settingsStore)
        settings.set("emptyWindowOnLaunch", value: "true")
        let dataStore = WKEngineDataStore(backingStore: .nonPersistent(), identifier: "persistent:\(UUID().uuidString)")
        defer { StitchSessionRef.end(dataStore.identifier) }
        let tabs = StitchTabHost()
        tabs.settingsStore = settings
        tabs.appSupportDirectory = folder.path
        var sessions: [ObjectIdentifier] = []
        // The last tab closes, then another opens in the same run.
        for expected in ["none", "session=1"] {
            let id = UUID()
            let view = try XCTUnwrap(tabs.ensureView(for: id, dataStore: dataStore))
            sessions.append(ObjectIdentifier(view.session))
            view.load(url("/session-cookie"))
            let read = await pollUntil { view.page?.title == expected }
            XCTAssertTrue(read, "the tab reads \(expected), got \(String(describing: view.page?.title))")
            view.close()
            tabs.forget(id)
        }
        XCTAssertEqual(Set(sessions).count, 1, "the profile's session is made once")
        XCTAssertTrue(StitchSessionRef.live.contains { $0.identifier == dataStore.identifier }, "the session outlives its last tab")
    }

    func testAProfilesSessionCookiesComeBackOnlyWithItsSession() async throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("stitch-session-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: folder) }
        let settings = try XCTUnwrap(browserContext.context.settingsStore)
        let dataStore = WKEngineDataStore(backingStore: .nonPersistent(), identifier: "persistent:\(UUID().uuidString)")
        // Each pass is a launch, restoring its session or opening on no tab: a new host makes the profile's session.
        for (emptyWindow, expected) in [(false, "none"), (false, "session=1"), (true, "none")] {
            settings.set("emptyWindowOnLaunch", value: emptyWindow ? "true" : "false")
            let tabs = try stitchTabs(in: folder)
            let id = UUID()
            do {
                let view = try XCTUnwrap(tabs.ensureView(for: id, dataStore: dataStore))
                view.load(url("/session-cookie"))
                let read = await pollUntil { view.page?.title == expected }
                XCTAssertTrue(read, "a launch \(emptyWindow ? "on no tab" : "restoring") reads \(expected), got \(String(describing: view.page?.title))")
                view.close()
            }
            tabs.forget(id)
            await quit(dataStore)
        }
    }

    func testAProfileSessionKeepsItsCookiesForTheNextOne() async throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent("stitch-profile-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: directory) }
        for expected in ["none", "kept=1"] {
            let identifier = "test-\(UUID().uuidString)"
            do {
                let session = try StitchSessionRef.shared(identifier: identifier, directory: directory)
                let page = try StitchHostedPage(session: session, url: url("/cookie").absoluteString, width: 64, height: 48, scale: 1)
                let title = await pollUntil { page.title == expected }
                XCTAssertTrue(title, "the page reads \(expected), got \(page.title)")
            }
            StitchSessionRef.end(identifier)
            let ended = await pollUntil { !StitchSessionRef.live.contains { $0.identifier == identifier } }
            XCTAssertTrue(ended, "the session ends with the profile's")
        }
    }

    // MARK: - Closing the shown tab

    /// A window on screen showing two Stitch tabs, `next` then `shown`, both loaded, `shown` in front.
    private func twoShownTabs(shownPath: String = "/b") async throws -> (MainWindowController, next: Tab, shown: Tab) {
        let context = browserContext.context
        let profileId = try XCTUnwrap(context.profileManager).createProfile(name: "P").id
        let space = try XCTUnwrap(context.spaceManager).createSpace(name: "S", profileId: profileId)
        let controller = try await makeInterfaceWindow(showing: space.id)
        let next = try XCTUnwrap(controller.createTabStateFirst(url: url("/")))
        let shown = try XCTUnwrap(controller.createTabStateFirst(url: url(shownPath)))
        let loaded = await pollUntil {
            [next, shown].allSatisfy { context.stitchTabs.view(for: $0.id)?.page?.helperPid ?? 0 > 0 }
                && controller.tabManager.stitchTabs.view(for: next.id)?.isLoading == false
        }
        XCTAssertTrue(loaded)
        XCTAssertEqual(controller.tabManager.activeTabId, shown.id)
        return (controller, next, shown)
    }

    /// The window shows `next` once `shown` closed: its page draws in the interface, nothing of the closed one stays.
    private func assertShowsNext(_ controller: MainWindowController, _ next: Tab, after shown: Tab) async throws {
        let window = try XCTUnwrap(controller.window)
        let closed = await pollUntil { controller.tabManager.tab(for: shown.id) == nil }
        XCTAssertTrue(closed, "the shown tab closes")
        XCTAssertNil(controller.tabManager.stitchTabs.view(for: shown.id))
        let drawn = await pollUntil(timeout: 15) {
            guard let view = controller.tabManager.stitchTabs.view(for: next.id), view.embedder === controller.chromeView,
                  let host = view.page?.attachedView, host.window === window else { return false }
            return host.layer?.sublayers?.isEmpty == false
        }
        XCTAssertEqual(controller.tabManager.activeTabId, next.id)
        XCTAssertTrue(drawn, "the next tab's page draws in the window")
        XCTAssertTrue(controller.contentContainerView.subviews.isEmpty, "nothing covers the embedded page: \(controller.contentContainerView.subviews)")
    }

    func testCommandWOnAStitchTabShowsTheNextOne() async throws {
        let (controller, next, shown) = try await twoShownTabs()
        defer { controller.window?.orderOut(nil) }
        controller.closeCurrentTab(nil)
        try await assertShowsNext(controller, next, after: shown)
    }

    func testAPageAScriptOpenedClosesItselfAndItsOpenerShows() async throws {
        let (controller, _, opener) = try await twoShownTabs(shownPath: "/opens")
        defer { controller.window?.orderOut(nil) }
        let view = try XCTUnwrap(controller.tabManager.stitchTabs.view(for: opener.id))
        let loaded = await pollUntil { view.title == "Opens" && !view.isLoading }
        XCTAssertTrue(loaded)
        var popup: Tab?
        let open = view.onOpen
        view.onOpen = { view, url, request, inBackground, isUser in
            open?(view, url, request, inBackground, isUser)
            popup = controller.tabManager.activeTab
        }
        try click(view, x: 10, y: 10)
        let opened = await pollUntil { popup != nil }
        XCTAssertNotEqual(popup?.id, opener.id, "the click opens the page in a tab in front")
        XCTAssertTrue(opened)
        try await assertShowsNext(controller, opener, after: try XCTUnwrap(popup))
    }

    func testTheCloseButtonOfAStitchTabShowsTheNextOne() async throws {
        let (controller, next, shown) = try await twoShownTabs()
        defer { controller.window?.orderOut(nil) }
        let handler = TabBridgeHandler(tabManager: controller.tabManager, windowController: controller, stateCommandHandler: controller.applyBrowserCommand)
        _ = await handler.handle(message: try XCTUnwrap(BridgeMessage(dictionary: ["action": "closeTab", "payload": ["id": shown.id.uuidString]])))
        try await assertShowsNext(controller, next, after: shown)
    }

    func testClosingTheShownTabShowsANextStitchTabWithoutAPageYet() async throws {
        let (controller, next, shown) = try await twoShownTabs()
        defer { controller.window?.orderOut(nil) }
        controller.tabManager.stitchTabs.forget(next.id)
        controller.closeCurrentTab(nil)
        try await assertShowsNext(controller, next, after: shown)
    }

    func testClosingTheShownTabShowsANextStitchTabWhoseHelperEnded() async throws {
        let (controller, next, shown) = try await twoShownTabs()
        defer { controller.window?.orderOut(nil) }
        let view = try XCTUnwrap(controller.tabManager.stitchTabs.view(for: next.id))
        let pid = try XCTUnwrap(view.page?.helperPid)
        XCTAssertEqual(kill(pid_t(pid), SIGKILL), 0)
        let lost = await pollUntil { view.isPageLost }
        XCTAssertTrue(lost)
        controller.closeCurrentTab(nil)
        try await assertShowsNext(controller, next, after: shown)
        let reloaded = await pollUntil { !view.isPageLost && (view.page?.helperPid ?? 0) > 0 && view.page?.helperPid != pid }
        XCTAssertTrue(reloaded, "shown, the page loads again in a new helper")
    }
}
