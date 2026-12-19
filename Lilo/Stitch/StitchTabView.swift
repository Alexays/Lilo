import AppKit
import CoreImage
import IOSurface
import LiloCore
import OSLog
import QuartzCore
import Stitch

/// A web tab on Stitch: its page runs in a sandboxed helper of its profile's session, Stitch draws it in layers under
/// this view's, on a display link that runs only while the shown page draws, and the view Stitch attaches takes the user's input.
@MainActor
final class StitchTabView: NSView {
    let id: UUID
    /// When the page was made: a tab never shown since counts as active then.
    let createdAt = Date()
    let session: StitchSessionRef
    /// lilo-core reads the loading, history and error the chrome shows from the tab's page.
    private(set) var page: StitchHostedPage? {
        didSet {
            guard page !== oldValue else { return }
            unsafe withTab { unsafe lilo_tab_page_attach($0, page?.handle.raw ?? 0, oldValue?.handle.raw ?? 0) }
        }
    }
    private(set) var url: URL?
    private(set) var title = ""
    /// A request its page made while nothing could answer it (a preload): a dialog, a permission, a download, a clipboard
    /// read, a screen share, a sign-in, a pop-up, a print or its own close, refused or left to the engine's default.
    var missedAsk = false
    /// As lilo-core shows it: a load Lilo asked is under way from the ask, before the engine takes it up.
    var isLoading: Bool { unsafe withTab { unsafe lilo_tab_page_loading($0) } }
    /// The load's progress from 0 to 1, as Chrome estimates it.
    var progress: Double { page.map { Double($0.progress) } ?? 1 }
    var canGoBack: Bool { (page?.history.index ?? 0) > 0 }
    var canGoForward: Bool { page.map { $0.history.index + 1 < $0.history.count } ?? false }
    /// Why the helper stopped or the last navigation failed, empty while it shows a page.
    var failure: String { page?.failure ?? "" }
    /// The helper ended off screen, or again within the restrike window: the error page shows instead of its last frame
    /// until the page loads again.
    private(set) var isPageLost = false
    /// The helper has not answered for 30 s (the engine's wait): the page's hang card offers to wait or reload.
    private(set) var isUnresponsive = false
    /// When the page last loaded again after its helper ended: a second end within the restrike window leaves it lost.
    private var lastEndAt: Date?
    /// The URL, title, loading or history changed.
    var onChange: ((StitchTabView) -> Void)?
    /// The page asked for `url` in another tab or a window, with the user's activation or not: a page made with `request`
    /// opens it, any answer refuses it.
    var onOpen: ((StitchTabView, _ url: URL, _ request: StitchReplyRef, _ inBackground: Bool, _ isUser: Bool) -> Void)?
    /// A document of `origin` reads the clipboard, `plain` for a paste as plain text, `script` for navigator.clipboard
    /// rather than the user's paste: the host answers `request` with its items; without a listener it is refused.
    var onClipboardRead: ((StitchTabView, StitchReplyRef, _ origin: String, _ plain: Bool, _ script: Bool) -> Void)?
    /// A response the page does not show, or a link it saves, for the host to save.
    var onDownload: ((StitchTabView, StitchHostedPage.Download) -> Void)?
    /// The page's script waits on `dialog` until `answerDialog`; without a listener it is answered dismissed.
    var onDialog: ((StitchTabView, StitchHostedPage.Dialog) -> Void)?
    /// The page asks the user for permissions: the host answers each request; without a listener they are
    /// dismissed.
    var onPermissionRequests: ((StitchTabView, [StitchHostedPage.PermissionRequest]) -> Void)?
    /// The page's getDisplayMedia from `origin`, answered with `answerDisplayMedia`.
    var onDisplayMedia: ((StitchTabView, StitchReplyRef, String, StitchDisplayMedia) -> Void)?
    /// The page lets the tab or window it shares, of that key, take the focus.
    var onFocusShared: ((StitchTabView, StitchDisplayMedia.Surface, UInt64) -> Void)?
    /// The page's share ended, from the page, the system or Stop: its indicator goes.
    var onShareEnded: ((StitchTabView) -> Void)?
    /// The last source the user let the page share, until that share ends.
    private(set) var sharing: StitchDisplayMedia.Grant?
    /// The page was made after the tab was shown, once the session had WebKit's cookies: the host shows it again.
    var onLatePage: ((StitchTabView) -> Void)?
    /// A dialog came over the page or the last one went.
    var onModalDialogsChange: ((StitchTabView) -> Void)?
    /// The page asked by `askToLeave` may close.
    var onMayClose: ((StitchTabView) -> Void)?
    /// The page's `print()`: the host shows its print panel for the view.
    var onPrint: ((StitchTabView) -> Void)?
    /// A server asks the page's credentials: the host answers with `session.answerChallenge`.
    var onCredentials: ((StitchTabView, StitchSessionRef.Challenge) -> Void)?
    /// A secondary press the page did not take asks for its context menu.
    var onContextMenu: ((StitchTabView, StitchHostedPage.ContextMenu) -> Void)?
    /// DevTools docked into the tab or left it: the host shows the tab again, natively while DevTools is docked.
    var onDevToolsDock: ((StitchTabView) -> Void)?
    /// The page's icons changed: all of them as the document now declares.
    var onIcons: ((StitchTabView, [StitchHostedPage.Icon]) -> Void)?
    /// A find's result: its query, its number of matches and the active one's ordinal from 1.
    var onFind: ((StitchTabView, _ query: String, _ matches: Int, _ active: Int) -> Void)?
    /// The colors along the top edge of the page's frames, which the bar continues: hex stops joined by commas.
    var onPageColor: ((StitchTabView, String) -> Void)?
    /// The page stopped or started answering again: true when it answers.
    var onResponsive: ((StitchTabView, Bool) -> Void)?
    /// The last find's query, kept past the find bar's closing for Find Next.
    private(set) var findQuery = ""
    private var findsCase = false
    /// The query the page searches for now: a result comes for it.
    private var findingQuery = ""
    /// The alerts, confirms, prompts and sign-ins the page waits on: the first covers the page, the next shows once it
    /// is answered.
    private(set) var modalDialogs: [TabModalDialogView] = []
    /// Chromium's DevTools on the page, while its window is open.
    private(set) var devTools: StitchDevTools?
    /// An agent's session on the page, from its first use of the tab until the page goes.
    var agentSession: AgentStitchSession?
    /// Set while an agent drives the tab: answers each dialog itself, given its note, so none waits on the user.
    var agentDialogHandler: ((String) -> Bool)?
    /// The URL whose own sign-in was last sent: refused, it is not sent again.
    var urlSignInTried: URL?
    /// A page opened the tab: a first navigation that leaves for a download closes it, as in Chrome.
    var isOpenedByPage = false
    /// The address last recorded as a visit, the title it carries and how many more titles it takes, until when.
    var visit: (url: URL, title: String, changesLeft: Int, renamableUntil: ContinuousClock.Instant?)?
    /// The snapshots asked, by tag, answered by the page's STITCH_EVENT_SNAPSHOT.
    private var snapshots: [UInt64: CheckedContinuation<CGImage?, Never>] = [:]
    /// The PDFs asked, by tag, answered by the page's STITCH_EVENT_DONE.
    private var prints: [UInt64: CheckedContinuation<Data?, Never>] = [:]
    private var awaitingFrame: [@MainActor () -> Void] = []
    private var nextTag: UInt64 = 1
    /// The site of the page that showed the last dialog, and the one whose further dialogs the user stopped.
    var lastDialogOrigin: String?
    var suppressedDialogOrigin: String?
    /// The dialog the page's script waits on, answered by `answerDialog`.
    private var dialogRequest: StitchReplyRef?

    /// Shown by the interface while embedded, else while in a window on screen.
    var isShown: Bool {
        unsafe embedder != nil || !isHiddenOrHasHiddenAncestor && window.map { $0.occlusionState.contains(.visible) } == true
    }
    /// Shown for `embedder` before it shows the page, which `embed` ends.
    private(set) var isPreparingEmbed = false
    /// The interface showing this page in one of its elements: it sizes the page, sets its lifecycle, routes its input
    /// and attaches the page to a view of its own.
    private(set) weak var embedder: ChromeView?
    var pasteboard = NSPasteboard.general
    private static let logger = Logger(liloCategory: "stitch-tab")
    /// The app's first Stitch page loaded: the launch timeline (StartupMetrics) has its marks.
    private static var firstLoadMarked = false

    init(id: UUID, session: StitchSessionRef, frame: NSRect = NSRect(x: 0, y: 0, width: 800, height: 600)) {
        self.id = id
        self.session = session
        super.init(frame: frame)
        wantsLayer = true
        layerContentsRedrawPolicy = .never
        layer?.backgroundColor = NSColor.textBackgroundColor.cgColor
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { true }

    private var scale: CGFloat { unsafe window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2 }

    // MARK: Navigation

    /// The URL a page is made for once the session is ready (`whenReady`), and the history it is made from; nil when
    /// none waits or the tab closed.
    private var pending: (url: URL, history: Data?)?
    /// When Lilo last asked the tab for a page, on the uptime clock, until a navigation starts after it.
    private var askedAt: UInt64 = 0
    /// When Lilo asked for the navigation that started at `start`: what the person waited from.
    private(set) var asked = (at: UInt64(0), start: UInt64(0))
    /// A navigation asked and not yet committed: the engine's URL when it was asked, and whether a page asked it. Its address
    /// shows until the engine's URL changes or its load ends, as Chrome's pending entry: one Lilo asked outlives its failure.
    private var pendingAsk: (from: String, byPage: Bool)?

    private var initialExtensionTab: StitchExtensionTab? {
        guard session.isPrivate else { return nil }
        return StitchExtensionTab(
            window: 0, index: 0, opener: -1, group: -1, split_view: -1, flags: UInt32(STITCH_EXTENSION_TAB_INCOGNITO)
        )
    }

    /// Navigates the page to `url`, which keeps its frame until the new document paints; a tab without a page gets one,
    /// made from `history` (as `saveHistory` gave it) when given.
    func load(_ url: URL, history: Data? = nil) {
        askedAt = StitchPageRef.now
        StartupMetrics.markOnce("stitchPageAsked")
        if page != nil { dismissModalDialogs() }
        let from = page?.url
        // lilo-core marks the ask as it navigates: a tab whose page is still to be made shows loading too.
        var text = url.absoluteString
        if unsafe withTab({ tab in text.withUTF8 { unsafe lilo_tab_load(tab, $0.baseAddress, $0.count) } }), let from {
            pendingAsk = (from, false)
            self.url = url
            onChange?(self)
            return
        }
        pending = (url, history)
        var waited = false
        StartupMetrics.markOnce("firstContentLoadRequested")
        session.whenReady { [weak self] in
            guard let self, let next = pending else { return }
            pending = nil
            pendingAsk = ("about:blank", false)
            adopt {
                try StitchHostedPage(
                    session: session, url: next.url.absoluteString, history: next.history,
                    initialTab: initialExtensionTab,
                    width: Int(bounds.width), height: Int(bounds.height),
                    scale: scale, visibility: pageVisibility()
                )
            }
            // A page made or refused after the ask changes what the tab shows.
            if waited {
                onChange?(self)
                onLatePage?(self)
            }
        }
        waited = true
        self.url = url
        onChange?(self)
    }

    /// Opens `url` as the new-page `request` of another page asks, with the asking document's request.
    func open(_ request: StitchReplyRef, url: URL) {
        askedAt = StitchPageRef.now
        adopt {
            try StitchHostedPage(
                session: session, url: url.absoluteString, opening: request,
                initialTab: initialExtensionTab,
                width: Int(bounds.width), height: Int(bounds.height), scale: scale,
                visibility: pageVisibility()
            )
        }
        // The new page loads `url` itself: lilo-core only marks the ask.
        if page != nil { unsafe withTab { _ = unsafe lilo_tab_load($0, nil, 0) } }
        pendingAsk = ("about:blank", true)
        self.url = url
        onChange?(self)
    }

    private func adopt(_ make: () throws -> StitchHostedPage) {
        dismissModalDialogs()
        devTools?.close()
        endAgentSession()
        dialogRequest = nil
        do {
            page = try make()
            StartupMetrics.markOnce("stitchPageCreated")
            isPageLost = false
            page?.tab = self
            unsafe page?.onUpdate = { [weak self] update in unsafe self?.pageDidUpdate(update) }
        } catch {
            page = nil
            isPageLost = true
            Self.logger.error("stitch tab could not load: \(String(describing: error), privacy: .public)")
            runAwaitingFrame()
            return
        }
        session.extensionTabsChanged()
        attachPage()
        // The tab's zoom goes on with its new page.
        if zoom != nil { setZoom(zoom) }
        // An agent's session opens with the page, before its first request: the network log has the document's own.
        if agentDialogHandler != nil { _ = try? AgentStitch.session(self) }
    }

    /// The page's own zoom, nil to follow the session's default.
    private(set) var zoom: Double?

    func setZoom(_ zoom: Double?) {
        let previous = self.zoom ?? 1.0
        self.zoom = zoom
        let next = zoom ?? 1.0
        run { try page?.setZoom(percent: zoom.map { min(max(Int(($0 * 100).rounded()), 25), 500) } ?? 0) }
        if abs(previous - next) > 0.0001, let tabId = page?.extensionTabId {
            session.publishExtensionDataEvent(
                "tabs.onZoomChange",
                args: [[
                    "tabId": tabId,
                    "oldZoomFactor": previous,
                    "newZoomFactor": next,
                    "zoomSettings": ["mode": "automatic", "scope": "per-origin"]
                ]],
                isPrivateSource: session.isPrivate
            )
        }
    }

    // A hosted page holds the commands sent while its script waits on a dialog: the dialog goes first.
    func goBack() {
        dismissModalDialogs()
        run { try page?.go(-1) }
    }

    func goForward() {
        dismissModalDialogs()
        run { try page?.go(1) }
    }

    /// A hung page never answers a reload: it ends, and a new page loads its URL.
    func reload() {
        dismissModalDialogs()
        if isUnresponsive { endHungPage() }
        // A page whose asked navigation never committed reloads its first document: the ask goes again.
        guard let page, pendingAsk == nil else { return url.map { load($0) } ?? () }
        run { try page.reload() }
    }

    /// Ends the page whose helper stopped answering, and its helper with it: the tab shows as lost until it loads again.
    private func endHungPage() {
        endAgentSession()
        page = nil
        devTools?.close()
        isUnresponsive = false
        isPageLost = true
        onResponsive?(self, true)
        onChange?(self)
    }

    /// Also ends Lilo's ask, which the engine leaves unanswered when the page stays (its beforeunload) or nothing differs.
    func stopLoading() {
        dismissModalDialogs()
        run { try page?.stopLoading() }
        unsafe withTab { unsafe lilo_tab_page_updated($0, UInt32(STITCH_CHANGED_LOADING)) }
        onChange?(self)
    }

    /// Closes the page once its beforeunload handlers let it: false when there is no page to ask, else `onMayClose`
    /// hears when it may.
    func askToLeave() -> Bool {
        dismissModalDialogs()
        guard let page, !page.hasEnded else { return false }
        let paint = page.paint
        guard paint.firstByte != 0 || paint.domReady != 0 || paint.first != 0 else { return false }
        var asked = false
        run {
            try page.close()
            asked = true
        }
        return asked
    }

    // MARK: Find

    /// Finds `query`, ignoring case unless `caseSensitive`; the same query again moves to the next match.
    func find(_ query: String, caseSensitive: Bool, backward: Bool = false) {
        (findQuery, findsCase) = (query, caseSensitive)
        findingQuery = query
        var options: StitchViewRef.FindOptions = []
        if caseSensitive { options.insert(.matchCase) }
        if backward { options.insert(.backward) }
        run { try page?.find(query, options: options) }
    }

    func findAgain(backward: Bool) {
        guard !findQuery.isEmpty else { return }
        find(findQuery, caseSensitive: findsCase, backward: backward)
    }

    /// Ends the find like the find bar's closing: the active match stays selected, the query stays for Find Next.
    func stopFind() {
        guard !findingQuery.isEmpty else { return }
        findingQuery = ""
        run { try page?.stopFind() }
    }

    // MARK: Dialogs

    /// Covers the page with `dialog`, over this tab only; the next waits until it is answered.
    func presentModalDialog(_ dialog: TabModalDialogView) {
        dialog.onFinish = { [weak self, weak dialog] in
            guard let self else { return }
            modalDialogs.removeAll { $0 === dialog }
            if let next = modalDialogs.first { next.show(in: self) }
            if modalDialogs.isEmpty { onModalDialogsChange?(self) }
        }
        modalDialogs.append(dialog)
        guard modalDialogs.count == 1 else { return }
        onModalDialogsChange?(self)
        dialog.show(in: self)
    }

    /// Answers every dialog the page waits on as dismissed: the tab closes or the page goes.
    func dismissModalDialogs() {
        guard !modalDialogs.isEmpty else { return }
        let dialogs = modalDialogs
        modalDialogs = []
        for dialog in dialogs {
            dialog.onFinish = nil
            dialog.dismiss()
        }
        onModalDialogsChange?(self)
    }

    private static func surface(_ value: UInt32) -> StitchDisplayMedia.Surface? {
        switch value {
        case UInt32(STITCH_SURFACE_MONITOR): .monitor
        case UInt32(STITCH_SURFACE_WINDOW): .window
        case UInt32(STITCH_SURFACE_BROWSER): .browser
        default: nil
        }
    }

    /// Shares `grant` with the page, or refuses it (NotAllowedError) for nil.
    func answerDisplayMedia(_ request: StitchReplyRef, _ grant: StitchDisplayMedia.Grant?) {
        guard let reply = request.take() else { return }
        var answer = unsafe StitchAnswer()
        unsafe answer.decision = grant == nil ? UInt32(STITCH_DECISION_DENY) : UInt32(STITCH_DECISION_ALLOW)
        if let grant {
            let surface = switch grant.surface {
            case .monitor: UInt32(STITCH_SURFACE_MONITOR)
            case .window: UInt32(STITCH_SURFACE_WINDOW)
            case .browser: UInt32(STITCH_SURFACE_BROWSER)
            }
            unsafe (answer.key, answer.status) = (grant.key, surface | (grant.audio ? UInt32(STITCH_SURFACE_AUDIO) : 0))
            sharing = grant
        }
        _ = unsafe stitch_reply(reply, &answer)
    }

    /// Ends every share of the page: the sharing indicator's Stop.
    func stopSharing() {
        sharing = nil
        if let page { _ = stitch_view_stop_sharing(page.handle) }
    }

    func answerDialog(accepted: Bool, text: String?) {
        dialogRequest?.answer(accepted ? .allow : .deny, text: text ?? "")
        dialogRequest = nil
    }

    func close(windowClosing: Bool = false) {
        pending = nil
        dismissModalDialogs()
        endAgentSession()
        if windowClosing { page?.windowClosing = true }
        // Its page never made, nothing detaches below: the ask it left in lilo-core goes here.
        if page == nil { unsafe withTab { unsafe lilo_tab_page_attach($0, 0, 0) } }
        page = nil
        // After the page goes, so that a docked DevTools leaves the closed tab without showing it again.
        devTools?.close()
    }

    private static let notRestoredNames: [(bit: Int32, name: String)] = [
        (STITCH_NOT_RESTORED_UNLOAD, "unload"), (STITCH_NOT_RESTORED_WORKER, "worker"),
        (STITCH_NOT_RESTORED_NETWORK_REQUEST, "networkRequest"), (STITCH_NOT_RESTORED_NOT_GET, "notGet"),
        (STITCH_NOT_RESTORED_MEDIA, "media"), (STITCH_NOT_RESTORED_EXTENSIONS, "extensions"),
        (STITCH_NOT_RESTORED_NOT_LOADED, "notLoaded"), (STITCH_NOT_RESTORED_CACHE_LIMIT, "cacheLimit"),
        (STITCH_NOT_RESTORED_TIMEOUT, "timeout"), (STITCH_NOT_RESTORED_COOKIES_CHANGED, "cookiesChanged"),
        (STITCH_NOT_RESTORED_HELPER_GONE, "helperGone"), (STITCH_NOT_RESTORED_TIMEOUT_PUTTING_IN_CACHE, "timeoutPuttingInCache"),
        (STITCH_NOT_RESTORED_MEMORY_PRESSURE, "memoryPressure")
    ]

    /// Why a traversal loaded its page again instead of restoring it from the back/forward cache, a bit the names miss
    /// as its number. Never the page's URL.
    private func logNotRestored(_ bits: UInt32) {
        var rest = bits
        var names: [String] = []
        for (bit, name) in Self.notRestoredNames where bits & UInt32(bit) != 0 {
            names.append(name)
            rest &= ~UInt32(bit)
        }
        if rest != 0 { names.append(String(rest)) }
        Self.logger.info("bfcache miss reason=\(names.joined(separator: ","), privacy: .public)")
    }

    /// The helper ended: a page on screen loads again once, as a WebKit tab's does when its content process ends; off
    /// screen, or a second time within the restrike window, it is lost.
    private func pageDidEnd(_ page: StitchHostedPage, reason: Int32) {
        dismissModalDialogs()
        let name = switch reason {
        case STITCH_PROCESS_ERROR_REFUSED: "refused"
        case STITCH_PROCESS_ERROR_OUT_OF_MEMORY: "outOfMemory"
        case STITCH_PROCESS_ERROR_CRASHED: "crashed"
        default: "\(reason)"
        }
        // The engine's message names the check a refused helper failed, with what the page sent in it: private, as the host.
        Self.logger.error(
            "helper ended reason=\(name, privacy: .public) message=\(page.failure, privacy: .private) host=\(URL(string: page.url)?.host ?? "nil", privacy: .private)"
        )
        let now = Date()
        // Off screen it waits to be shown: respawning helpers the system killed under memory pressure would keep that pressure up.
        if unsafe embedder == nil && window == nil
            || lastEndAt.map({ now.timeIntervalSince($0) < WKWebViewTab.contentTerminationRestrikeWindow }) == true {
            isPageLost = true
            return
        }
        lastEndAt = now
        reload()
    }

    /// Loads a page lost off screen again as it is shown, unless its helper just ended on screen.
    func reloadIfLost() {
        guard isPageLost, lastEndAt.map({ Date().timeIntervalSince($0) >= WKWebViewTab.contentTerminationRestrikeWindow }) ?? true else { return }
        lastEndAt = Date()
        reload()
    }

    /// Takes what the page's update told: its state, then the requests and notices it brings, then arms a frame if the
    /// page wants one.
    private func pageDidUpdate(_ pointer: UnsafePointer<StitchUpdate>) {
        let update = unsafe pointer.pointee
        guard let page else { return }
        // Before anything reads the tab's loading: this update may answer Lilo's ask.
        unsafe withTab { unsafe lilo_tab_page_updated($0, update.changed) }
        // One read: its texts stay valid only until the next one, which any page getter or callback below may make.
        let state = unsafe (try? page.pageState()) ?? StitchPageState()
        let hasEnded = unsafe state.error.domain == UInt32(STITCH_ERROR_DOMAIN_PROCESS)
        let paint = unsafe (
            start: state.navigation_start_ns, firstByte: state.response_start_ns, first: state.first_paint_ns,
            contentful: state.first_contentful_paint_ns, load: state.load_event_ns
        )
        let shown = unsafe String(state.url)
        let failed = unsafe state.error.domain == UInt32(STITCH_ERROR_DOMAIN_NONE) ? "" : String(state.error.message)
        if let ask = pendingAsk, unsafe shown != ask.from || !state.loading && (ask.byPage || failed.isEmpty) { pendingAsk = nil }
        let next = unsafe (url: pendingAsk != nil || shown.isEmpty ? url : URL(string: shown) ?? url, title: String(state.title))
        let shownChanged = unsafe update.changed & (UInt32(STITCH_CHANGED_LOADING) | UInt32(STITCH_CHANGED_HISTORY) | UInt32(STITCH_CHANGED_ERROR)) != 0
        let loading = unsafe state.loading
        let wasLost = isPageLost
        if unsafe update.changed & UInt32(STITCH_CHANGED_ERROR) != 0 {
            if hasEnded { unsafe pageDidEnd(page, reason: state.error.code) } else { isPageLost = false }
            if unsafe state.not_restored != 0, session.identifier.hasPrefix("persistent:") { unsafe logNotRestored(state.not_restored) }
            if unsafe state.unresponsive != isUnresponsive {
                isUnresponsive = unsafe state.unresponsive
                // Off screen nobody can reload it: a page stuck in a loop would burn a core until its tab closes.
                if isUnresponsive, unsafe embedder == nil && window == nil { return endHungPage() }
                onResponsive?(self, !isUnresponsive)
            }
        }
        // An ended page presents nothing more: what waited on its frame goes on with the error page.
        if unsafe update.changed & UInt32(STITCH_CHANGED_PRESENTED) != 0 || hasEnded { runAwaitingFrame() }
        if unsafe update.changed & UInt32(STITCH_CHANGED_TOP_EDGE) != 0, unsafe state.top_edge_count > 0 {
            let stops = unsafe withUnsafeBytes(of: state.top_edge) { unsafe Array($0.bindMemory(to: UInt32.self).prefix(Int(unsafe state.top_edge_count))) }
            // A translucent edge would show the frame through the bar: only an opaque one counts.
            if stops.allSatisfy({ $0 & 0xff == 0xff }) {
                onPageColor?(self, stops.map { unsafe String(format: "#%06x", $0 >> 8) }.joined(separator: ","))
            }
        }
        // An ask that fails before its navigation starts is over too.
        if !failed.isEmpty, paint.start < askedAt { askedAt = 0 }
        if askedAt > 0, paint.start >= askedAt {
            asked = (askedAt, paint.start)
            askedAt = 0
        }
        if (next.url, next.title) != (url, title) || shownChanged || isPageLost != wasLost {
            (url, title) = (next.url, next.title)
            onChange?(self)
            if !loading, failed.isEmpty { StartupMetrics.markOnce("firstContentFinished") }
        }
        if !Self.firstLoadMarked, paint.firstByte > 0 {
            let epoch = { (at: UInt64) in Date().timeIntervalSince1970 * 1000 - Double(StitchPageRef.now &- at) / 1_000_000 }
            StartupMetrics.markOnce("stitchFirstByte", occurredAt: epoch(paint.firstByte))
            for (event, at) in [("firstContentPainted", paint.first), ("firstContentfulPainted", paint.contentful)] where at > 0 {
                StartupMetrics.markOnce(event, occurredAt: epoch(at))
            }
            if paint.load > 0 {
                StartupMetrics.markOnce("stitchPageLoaded", occurredAt: epoch(paint.load))
                Self.firstLoadMarked = true
            }
        }
        if unsafe update.changed & UInt32(STITCH_CHANGED_FIND) != 0, !findingQuery.isEmpty {
            unsafe onFind?(self, findingQuery, Int(state.find_matches), Int(state.find_active))
        }
        if unsafe update.changed & UInt32(STITCH_CHANGED_ICONS) != 0, case let icons = page.icons, !icons.isEmpty { onIcons?(self, icons) }
        var permissions: [StitchHostedPage.PermissionRequest] = []
        for unsafe event in unsafe UnsafeBufferPointer(start: update.events, count: update.event_count) {
            switch unsafe event.kind {
            case UInt32(STITCH_EVENT_NEW_VIEW): unsafe open(event)
            case UInt32(STITCH_EVENT_DIALOG): unsafe dialog(event)
            case UInt32(STITCH_EVENT_PERMISSION):
                permissions.append(unsafe .init(request: StitchReplyRef(event.reply), name: String(event.name), origin: String(event.url)))
            case UInt32(STITCH_EVENT_DOWNLOAD):
                let download = unsafe StitchHostedPage.Download(
                    request: StitchReplyRef(event.reply), id: event.id, url: String(event.url), name: String(event.name),
                    size: event.total, isUser: event.user_gesture
                )
                if let onDownload { onDownload(self, download) } else { missedAsk = true }
            case UInt32(STITCH_EVENT_CONTEXT_MENU):
                let (link, source) = unsafe (String(event.url), String(event.src_url))
                let menu = unsafe StitchHostedPage.ContextMenu(
                    point: CGPoint(x: CGFloat(event.x), y: CGFloat(event.y)), media: event.media, isEditable: event.editable,
                    linkURL: link.isEmpty ? nil : URL(string: link), sourceURL: source.isEmpty ? nil : URL(string: source),
                    selection: String(event.text)
                )
                // The menu tracks the mouse in a loop of its own: never inside the engine's delivery or a frame.
                if let onContextMenu { DispatchQueue.main.async { [weak self] in if let self { onContextMenu(self, menu) } } }
            case UInt32(STITCH_EVENT_CLIPBOARD_READ):
                guard let onClipboardRead else { missedAsk = true; continue }
                unsafe onClipboardRead(self, StitchReplyRef(event.reply), String(event.frame.origin), event.disposition == 1, event.script)
            case UInt32(STITCH_EVENT_CLIPBOARD_WRITE):
                guard unsafe event.user_gesture else {
                    Self.logger.info("refused a page clipboard write without a user gesture")
                    continue
                }
                pasteboard.clearContents()
                pasteboard.setString(unsafe String(event.text), forType: .string)
            case UInt32(STITCH_EVENT_DISPLAY_MEDIA):
                let media = unsafe event.media
                let request = StitchDisplayMedia(
                    preferredSurface: Self.surface((media & UInt32(STITCH_DISPLAY_SURFACE)) >> UInt32(STITCH_DISPLAY_SURFACE_SHIFT)),
                    audio: media & UInt32(STITCH_DISPLAY_AUDIO) != 0, selfBrowser: media & UInt32(STITCH_DISPLAY_SELF_BROWSER) != 0,
                    preferCurrentTab: media & UInt32(STITCH_DISPLAY_PREFER_CURRENT_TAB) != 0,
                    systemAudio: media & UInt32(STITCH_DISPLAY_SYSTEM_AUDIO) != 0, excludesMonitors: media & UInt32(STITCH_DISPLAY_EXCLUDE_MONITORS) != 0
                )
                guard let onDisplayMedia else { missedAsk = true; continue }
                unsafe onDisplayMedia(self, StitchReplyRef(event.reply), String(event.url), request)
            case UInt32(STITCH_EVENT_FOCUS_SHARED):
                if let surface = unsafe Self.surface(event.media) { unsafe onFocusShared?(self, surface, event.id) }
            case UInt32(STITCH_EVENT_SHARE_ENDED):
                guard let shared = sharing, unsafe event.id == shared.key, unsafe Self.surface(event.media) == shared.surface else { continue }
                sharing = nil
                onShareEnded?(self)
            case UInt32(STITCH_EVENT_CLOSE): if let onMayClose { onMayClose(self) } else { missedAsk = true }
            // A script-closable page's `close()` closes it as its tab's close does, its beforeunload asked first.
            case UInt32(STITCH_EVENT_PAGE_ASK) where unsafe event.id == UInt64(STITCH_PAGE_ASK_CLOSE): _ = askToLeave()
            case UInt32(STITCH_EVENT_PAGE_ASK) where unsafe event.id == UInt64(STITCH_PAGE_ASK_PRINT):
                if let onPrint { onPrint(self) } else { missedAsk = true }
            case UInt32(STITCH_EVENT_INSPECTOR):
                let message = unsafe String(event.data)
                if let agentSession, unsafe event.id == agentSession.session { agentSession.received(message) }
                if let devTools, unsafe event.id == devTools.session { devTools.received(message) }
            case UInt32(STITCH_EVENT_SNAPSHOT):
                guard let waiter = unsafe snapshots.removeValue(forKey: event.id) else { continue }
                // The surface is borrowed for the update: its pixels are copied now.
                let image = unsafe event.surface.map { surface in
                    let image = CIImage(ioSurface: unsafe Unmanaged<IOSurface>.fromOpaque(surface).takeUnretainedValue())
                    return CIContext().createCGImage(image, from: image.extent)
                }
                waiter.resume(returning: image ?? nil)
            case UInt32(STITCH_EVENT_DONE):
                guard let waiter = unsafe prints.removeValue(forKey: event.id) else { continue }
                // The PDF is borrowed for the update: its bytes are copied now.
                let failed = unsafe event.error.domain != UInt32(STITCH_ERROR_DOMAIN_NONE)
                waiter.resume(returning: failed ? nil : unsafe event.data.text.map { unsafe Data(bytes: $0, count: event.data.length) })
            // Unanswered, a request gets Chrome's default.
            default: break
            }
        }
        // Unheard, they are dismissed.
        if !permissions.isEmpty { if let onPermissionRequests { onPermissionRequests(self, permissions) } else { missedAsk = true } }
        if let devTools {
            devTools.updateHighlight()
            // Over the frame this view shows, or the one the interface embeds, which stacks it with the page's.
            if let embedder {
                if devTools.highlight.superlayer == nil || devTools.highlight.superlayer === layer { embedder.updateEmbeds() }
            } else if let layer {
                if devTools.highlight.superlayer !== layer {
                    devTools.highlight.isGeometryFlipped = !layer.contentsAreFlipped()
                    layer.addSublayer(devTools.highlight)
                }
                // Docked DevTools resizes the view.
                if devTools.highlight.frame != layer.bounds { devTools.highlight.frame = layer.bounds }
            }
        }
    }

    /// A dialog the page's script waits on, or the confirmation to post a form again on a reload or a move through the
    /// history.
    private func dialog(_ event: StitchEvent) {
        dialogRequest = unsafe StitchReplyRef(event.reply)
        let dialog = unsafe StitchHostedPage.Dialog(kind: event.dialog, message: String(event.text), defaultText: String(event.name))
        if let agentDialogHandler {
            let (note, accepted) = switch dialog.kind {
            case UInt32(STITCH_DIALOG_KIND_ALERT): ("alert(\(dialog.message)) dismissed", true)
            case UInt32(STITCH_DIALOG_KIND_CONFIRM): ("confirm(\(dialog.message)) accepted", true)
            case UInt32(STITCH_DIALOG_KIND_PROMPT): ("prompt(\(dialog.message)) answered with its default", true)
            case UInt32(STITCH_DIALOG_KIND_LEAVE): ("beforeunload: left the page", true)
            default: ("a reload would send the page's form again: cancelled", false)
            }
            if agentDialogHandler(note) { return answerDialog(accepted: accepted, text: dialog.defaultText) }
        }
        if let onDialog { onDialog(self, dialog) } else {
            missedAsk = true
            answerDialog(accepted: false, text: nil)
        }
    }

    /// The whole viewport at `scale` pixels per point, drawn by the engine whether the tab is shown or not; nil without a
    /// page or a frame.
    func snapshot(scale: CGFloat) async -> CGImage? {
        guard let page else { return nil }
        let tag = nextTag
        nextTag += 1
        // Hidden, a page draws no frame: an unshown one is visible and attached nowhere until its snapshots land.
        let unshown = embedder == nil && !isShown
        if unshown {
            run {
                try page.show(width: Int(bounds.width.rounded(.up)), height: Int(bounds.height.rounded(.up)), scale: self.scale)
                try page.attach(to: nil)
            }
        }
        defer { if unshown, snapshots.isEmpty { attachPage() } }
        return await withCheckedContinuation { continuation in
            do {
                try page.snapshot(scale: Float(scale), tag: tag)
                snapshots[tag] = continuation
            } catch {
                continuation.resume(returning: nil)
            }
        }
    }

    /// The page printed by the engine under the `print` media to a PDF on the paper and margins of `info`, at its scale; nil
    /// without a page or when the page could not print (left, ended or not loaded).
    func printPDF(on info: NSPrintInfo) async -> Data? {
        guard let page else { return nil }
        let tag = nextTag
        nextTag += 1
        // CSS pixels are 96 per inch, points 72.
        let css = { (points: CGFloat) in Float(points * 4 / 3) }
        let options = StitchPrintOptions(
            paper_width: css(info.paperSize.width), paper_height: css(info.paperSize.height), margin_top: css(info.topMargin),
            margin_right: css(info.rightMargin), margin_bottom: css(info.bottomMargin), margin_left: css(info.leftMargin),
            scale: Float(min(max(info.scalingFactor, 0.1), 10))
        )
        return await withCheckedContinuation { continuation in
            do {
                try page.printPDF(options, tag: tag)
                prints[tag] = continuation
            } catch {
                continuation.resume(returning: nil)
            }
        }
    }

    /// The closed session stays: the agent's next one on the new page takes over what it set.
    private func endAgentSession() {
        agentSession?.close()
        for waiter in snapshots.values { waiter.resume(returning: nil) }
        snapshots = [:]
        for waiter in prints.values { waiter.resume(returning: nil) }
        prints = [:]
    }

    /// The page's DevTools window, opened on first call.
    func showDevTools() -> StitchDevTools? {
        if let devTools { return devTools }
        guard let page else { return nil }
        do {
            devTools = try StitchDevTools(page: page, view: self, title: url?.absoluteString ?? title)
        } catch {
            Self.logger.error("stitch devtools could not open: \(String(describing: error), privacy: .public)")
            return nil
        }
        devTools?.onClose = { [weak self] in
            guard let self else { return }
            let docked = devTools?.isDocked == true
            devTools = nil
            if docked, self.page != nil { onDevToolsDock?(self) }
        }
        devTools?.onDock = { [weak self] in
            guard let self else { return }
            onDevToolsDock?(self)
        }
        if devTools?.isDocked == true { onDevToolsDock?(self) }
        return devTools
    }

    /// A link or window for another browsing context, opened as a tab where the page asks.
    private func open(_ event: StitchEvent) {
        let request = unsafe StitchReplyRef(event.reply)
        guard let url = unsafe URL(string: String(event.url)) else { return }
        let (disposition, isUser) = unsafe (event.disposition, event.user_gesture)
        let opens = [StitchDisposition.foregroundTab, StitchDisposition.backgroundTab, StitchDisposition.newWindow, StitchDisposition.popup]
        guard opens.contains(where: { $0.rawValue == disposition }) else { return }
        guard let onOpen else { missedAsk = true; return }
        onOpen(self, url, request, disposition == StitchDisposition.backgroundTab.rawValue, isUser)
    }

    // MARK: Visibility and size

    override func viewDidChangeEffectiveAppearance() { layer?.backgroundColor = NSColor.textBackgroundColor.cgColor }

    /// Runs `body` once the page has presented its first frame since it was last shown, or once none can come: whether it
    /// will, false for a tab without a page or one coming.
    func afterNextFrame(_ body: @escaping @MainActor () -> Void) -> Bool {
        guard page.map({ !$0.hasEnded }) ?? (pending != nil) else { return false }
        awaitingFrame.append(body)
        return true
    }

    private func runAwaitingFrame() {
        let awaiting = awaitingFrame
        awaitingFrame = []
        awaiting.forEach { $0() }
    }

    /// Wakes the page before `chrome` shows it, so that it has laid out the moment the interface embeds it. Whether the
    /// page woke.
    func prepareEmbed(in chrome: ChromeView) -> Bool {
        guard embedder == nil, let page, modalDialogs.isEmpty, devTools?.isDocked != true else { return false }
        embedder = chrome
        isPreparingEmbed = true
        StartupMetrics.markOnce("firstContentShown")
        // Attached nowhere, the page is woken by its state, set first so that it never goes hidden between.
        run {
            try page.show(width: Int(bounds.width.rounded(.up)), height: Int(bounds.height.rounded(.up)), scale: scale)
            try page.attach(to: nil)
        }
        return true
    }

    /// Shows the page in the interface's element named `name` instead of this view: whether the interface took it.
    func embed(in chrome: ChromeView, as name: String) -> Bool {
        // A page shows in one window at a time: the interface of another lets it go first.
        if let previous = embedder, previous !== chrome { unembed(from: previous, as: name) }
        guard let page, chrome.embed(name, tab: page) else { return false }
        isPreparingEmbed = false
        embedder = chrome
        return true
    }

    /// Takes the page back from the interface: this view shows it again once it is in a window.
    func unembed(from chrome: ChromeView, as name: String) {
        guard embedder === chrome else { return }
        // A page drawn ahead is in no element of the interface: it only goes hidden again.
        if isPreparingEmbed { run { try page?.setVisibility(StitchViewRef.Visibility.hidden) } } else if let page { chrome.unembed(name, tab: page) }
        isPreparingEmbed = false
        embedder = nil
        attachPage()
        run { try page?.hostChanged() }
    }

    /// Attached to this view, the page follows it, an unshown one hidden as a WebKit tab in no window, which an agent
    /// still drives.
    private func attachPage() {
        guard embedder == nil, let page, page.attachedView !== self else { return }
        // Attached first, so that the hidden state is only kept for the next time the page is attached nowhere.
        run {
            try page.attach(to: self)
            try page.setVisibility(StitchViewRef.Visibility.hidden)
        }
    }

    /// The visibility a page starts with: hidden unless shown, focused while the view or the page's has the key window's
    /// keyboard focus.
    private func pageVisibility() -> StitchViewRef.Visibility {
        guard isShown else { return .hidden }
        return unsafe (window?.firstResponder as? NSView)?.isDescendant(of: self) == true && window?.isKeyWindow == true ? .focused : .visible
    }

    // MARK: Input

    override func becomeFirstResponder() -> Bool {
        run { try page?.hostChanged() }
        return true
    }

    // MARK: Engine

    /// Runs `body` with the 16 bytes of the tab's UUID, as lilo-core's calls take it.
    private func withTab<T>(_ body: (UnsafePointer<UInt8>?) -> T) -> T {
        withUnsafeBytes(of: id.uuid) { unsafe body($0.baseAddress?.assumingMemoryBound(to: UInt8.self)) }
    }

    /// Runs a Stitch call; a failure is logged and the page goes on, as a call on a page whose helper ended fails until
    /// the next load replaces it.
    private func run(_ call: () throws -> Void) {
        do {
            try call()
        } catch {
            Self.logger.error("stitch tab call failed: \(String(describing: error), privacy: .public)")
        }
    }
}

extension NSPasteboard {
    /// What a page's paste or clipboard read gets, by MIME type: the text alone when `plain`. An image the pasteboard
    /// holds as TIFF alone (a copied screenshot) goes as PNG, the one image type the web reads from the clipboard.
    func stitchClipboardItems(plain: Bool) -> [(type: String, data: Data)] {
        var items: [(type: String, data: Data)] = []
        if let text = string(forType: .string) { items.append(("text/plain", Data(text.utf8))) }
        guard !plain else { return items }
        if let html = data(forType: .html) { items.append(("text/html", html)) }
        if let png = data(forType: .png) ?? data(forType: .tiff).flatMap({ NSBitmapImageRep(data: $0)?.representation(using: .png, properties: [:]) }) {
            items.append(("image/png", png))
        }
        return items
    }
}
