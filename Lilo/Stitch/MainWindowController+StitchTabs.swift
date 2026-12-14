import AppKit
import PDFKit
import ScreenCaptureKit
import ScreenTime
import Stitch

/// Web tabs on Stitch in the window: their page shown like any tab's content, their state in the sidebar and the
/// address bar, the pages they open as tabs beside them.
extension MainWindowController {
    func bindStitchView(_ view: StitchTabView) {
        view.onChange = { [weak self] view in self?.stitchViewDidChange(view) }
        view.onPageColor = { [weak self] view, color in self?.setPageColor(color, ofTab: view.id) }
        view.onResponsive = { [weak self] view, responsive in self?.sendPageResponsiveness(tabId: view.id, url: view.url, responsive: responsive) }
        view.onOpen = { [weak self] view, url, request, inBackground, isUser in
            self?.openStitchNavigation(from: view, url: url, request: request, inBackground: inBackground, isUser: isUser)
        }
        view.onDownload = { [weak self] view, download in self?.saveStitchDownload(download, of: view) }
        // As Chrome's clipboard-read permission: the site prompt and its stored decision.
        view.onClipboardRead = { [weak self] view, request, origin, plain, script in
            // The user's own paste reads without asking; script asks the site's clipboard permission, as Chrome does.
            guard script else { return request.answerClipboard(items: view.pasteboard.stitchClipboardItems(plain: plain)) }
            guard let self, let origin = PermissionOriginKey.of(URL(string: origin)) else { return request.answer(.deny) }
            requestSitePermission(type: "clipboard", origin: origin, tabId: view.id) { [weak view] granted in
                guard granted, let view else { return request.answer(.deny) }
                request.answerClipboard(items: view.pasteboard.stitchClipboardItems(plain: plain))
            }
        }
        view.onFind = { [weak self] view, query, matches, active in
            guard let self, focusedStitchView === view else { return }
            var data: [String: Any] = ["query": query, "matchFound": matches > 0, "matchCount": matches]
            if active > 0 { data["matchIndex"] = active }
            bridgeRouter.send(event: "findInPageResult", data: data)
        }
        view.onIcons = { [weak self] view, icons in self?.loadStitchIcons(icons, of: view) }
        view.onContextMenu = { [weak self] view, menu in self?.showStitchContextMenu(menu, of: view) }
        view.onCredentials = { [weak self] view, challenge in self?.askStitchCredentials(challenge, for: view) }
        view.onDialog = { [weak self] view, dialog in self?.runStitchDialog(dialog, of: view) }
        view.onModalDialogsChange = { [weak self] view in self?.stitchDialogsChanged(view) }
        view.onDevToolsDock = { [weak self] view in
            guard let self, let tab = tabManager.activeTab, tab.id == view.id else { return }
            showStitchTabView(view, for: tab)
        }
        view.onLatePage = { [weak self] view in
            guard let self, let tab = tabManager.activeTab, tab.id == view.id else { return }
            showStitchTabView(view, for: tab)
        }
        view.onPermissionRequests = { [weak self] view, requests in self?.askStitchPermissions(requests, of: view) }
        // A screen share and a print show their tab: a page that is not a tab of this window (a peek, a Little window, an
        // extension's) gets neither.
        view.onDisplayMedia = { [weak self] view, request, origin, options in
            guard let self, tabManager.tab(for: view.id) != nil, let host = URL(string: origin)?.host()
            else { return view.answerDisplayMedia(request, nil) }
            Task { [weak self, weak view] in
                guard let self, let view else { return request.answer(.deny) }
                view.answerDisplayMedia(request, await pickStitchDisplaySource(options, origin: host, for: view))
                if view.sharing != nil { context.callTabIds.insert(view.id) }
                context.mediaActivityChanged()
            }
        }
        view.onFocusShared = { [weak self] _, surface, key in self?.focusStitchShare(surface, key: key) }
        view.onShareEnded = { [weak self] view in
            guard let self else { return }
            context.callTabIds.remove(view.id)
            context.mediaActivityChanged()
        }
        view.onMayClose = { [weak self] view in self?.closeTabStateFirst(id: view.id, askingPage: false) }
        view.onPrint = { [weak self] view in if self?.tabManager.tab(for: view.id) != nil { self?.printStitchPage(view) } }
    }

    /// The page as the engine prints it to a PDF on the paper of the print settings, in the print panel, its tab shown.
    func printStitchPage(_ view: StitchTabView) {
        Task { [weak self, weak view] in
            guard let self, let view, let printInfo = NSPrintInfo.shared.copy() as? NSPrintInfo,
                  let pdf = await view.printPDF(on: printInfo).flatMap(PDFDocument.init(data:)), let window, window.attachedSheet == nil
            else { return }
            if tabManager.activeTab?.id != view.id { switchToRecentTab(view.id) }
            // The PDF's pages carry the margins and the scale already.
            (printInfo.topMargin, printInfo.rightMargin, printInfo.bottomMargin, printInfo.leftMargin) = (0, 0, 0, 0)
            printInfo.scalingFactor = 1
            guard let op = pdf.printOperation(for: printInfo, scalingMode: .pageScaleDownToFit, autoRotate: false) else { return }
            op.jobTitle = view.title
            op.showsPrintPanel = true; op.showsProgressPanel = true
            unsafe op.runModal(for: window, delegate: nil, didRun: nil, contextInfo: nil)
        }
    }

    /// The page as the engine prints it to a PDF on the paper of the print settings, saved where the user picks.
    func saveStitchPageAsPDF(_ view: StitchTabView) {
        guard let window else { return }
        let panel = NSSavePanel()
        panel.allowedContentTypes = [.pdf]
        let title = view.title.isEmpty ? view.url?.host() ?? "Page" : view.title
        panel.nameFieldStringValue = title.replacingOccurrences(of: "/", with: "-").replacingOccurrences(of: ":", with: "-")
        panel.beginSheetModal(for: window) { [weak view] response in
            guard response == .OK, let destination = panel.url, let view else { return }
            let source = view.url?.absoluteString
            Task { @MainActor in
                do {
                    guard let pdf = await view.printPDF(on: NSPrintInfo.shared) else { throw CocoaError(.fileWriteUnknown) }
                    try pdf.write(to: destination, options: .atomic)
                    if let source { DownloadQuarantine.stamp(path: destination.path, source: source) }
                } catch {
                    NSAlert(error: error).beginSheetModal(for: window, completionHandler: nil)
                }
            }
        }
    }

    /// The page's alert, confirm or prompt over its tab, as a WebKit tab's; the confirmation to leave it or to send a
    /// form again as a sheet, its tab shown to ask.
    private func runStitchDialog(_ dialog: StitchHostedPage.Dialog, of view: StitchTabView) {
        if dialog.kind == UInt32(STITCH_DIALOG_KIND_LEAVE) || dialog.kind == UInt32(STITCH_DIALOG_KIND_RESUBMIT) {
            let isTab = tabManager.tab(for: view.id) != nil
            if isTab, tabManager.activeTab?.id != view.id { switchToRecentTab(view.id) }
            // A Little window's page asks in its own window; one that became a tab meanwhile stays, as its close changed.
            let sheet = unsafe view.window?.contentView ?? window?.contentView ?? view
            let answer: @MainActor @Sendable (Bool) -> Void = { [weak self, weak view] accepted in
                guard let view else { return }
                view.answerDialog(accepted: accepted && (self?.tabManager.tab(for: view.id) != nil) == isTab, text: nil)
            }
            if dialog.kind == UInt32(STITCH_DIALOG_KIND_LEAVE) {
                JSDialogPresenter.runBeforeUnload(in: sheet, completion: answer)
            } else {
                JSDialogPresenter.runFormResubmission(in: sheet, completion: answer)
            }
            return
        }
        let origin = view.url.map { "\($0.scheme ?? "")://\($0.host() ?? ""):\($0.port ?? 0)" } ?? ""
        guard origin != view.suppressedDialogOrigin else { return view.answerDialog(accepted: false, text: nil) }
        var suppress: (@MainActor @Sendable () -> Void)?
        if origin == view.lastDialogOrigin { suppress = { [weak view] in view?.suppressedDialogOrigin = origin } }
        view.lastDialogOrigin = origin
        let field = dialog.kind == UInt32(STITCH_DIALOG_KIND_PROMPT) ? NSTextField(string: dialog.defaultText) : nil
        field?.setAccessibilityLabel(dialog.message)
        view.presentModalDialog(JSDialogPresenter.pageDialog(
            title: JSDialogPresenter.pageTitle(for: view.url, isEmbedded: false), message: dialog.message, field: field,
            cancelTitle: dialog.kind == UInt32(STITCH_DIALOG_KIND_ALERT) ? nil : "Cancel".localized, suppress: suppress
        ) { [weak view] accepted in view?.answerDialog(accepted: accepted, text: accepted ? field?.stringValue : nil) })
    }

    /// The page's requests through the prompt and the site decisions of WebKit tabs; camera and microphone of one site
    /// share one prompt, as WebKit asks them.
    private func askStitchPermissions(_ requests: [StitchHostedPage.PermissionRequest], of view: StitchTabView) {
        if let agent = view.agentDialogHandler {
            for request in requests {
                let type = request.name == "geolocation" ? "location" : request.name
                _ = agent("\(type) permission for \(request.origin) denied: agent tabs never ask the user")
                request.request.answer(.deny)
            }
            return
        }
        var asks: [(requests: [StitchReplyRef], type: String, origin: String?)] = []
        for request in requests {
            let type = request.name == "geolocation" ? "location" : request.name
            // A permissions.query carries no origin: it reads the page's stored decision and never prompts; with none it
            // is "prompt", as Chrome reports on a first visit, so the page still calls getUserMedia and gets the prompt.
            guard !request.origin.isEmpty else {
                let stored = PermissionOriginKey.of(view.url).flatMap { storedPermissionDecision(type: type, origin: $0, tabId: view.id) }
                request.request.answer(stored.map { $0 ? .allow : .deny } ?? .default)
                continue
            }
            asks.append(([request.request], type, PermissionOriginKey.of(URL(string: request.origin))))
        }
        if let camera = asks.firstIndex(where: { $0.type == "camera" }),
           let microphone = asks.firstIndex(where: { $0.type == "microphone" && $0.origin == asks[camera].origin }) {
            asks[camera] = (asks[camera].requests + asks[microphone].requests, "camera and microphone", asks[camera].origin)
            asks.remove(at: microphone)
        }
        for ask in asks {
            guard let origin = ask.origin else {
                for request in ask.requests { request.answer(.deny) }
                continue
            }
            requestSitePermission(type: ask.type, origin: origin, tabId: view.id) { granted in
                for request in ask.requests { request.answer(granted ? .allow : .deny) }
            }
        }
    }

    /// The source a Stitch page's getDisplayMedia shares: a Stitch tab from Lilo's tab picker, else a screen or window
    /// from the system's, whose pick is the user's consent. Nil when the user cancels either.
    func pickStitchDisplaySource(_ request: StitchDisplayMedia, origin: String, for view: StitchTabView) async -> StitchDisplayMedia.Grant? {
        if tabManager.activeTab?.id != view.id { switchToRecentTab(view.id) }
        let choice = await presentTabSharePicker(origin: origin, requester: view, wantsAudio: request.offersSystemAudio, selfTab: request.selfTab)
        var picked: (style: SCShareableContentStyle, id: UInt64)?
        if case .system = choice, let filter = await context.screenPicker.pick(allowing: request.systemModes, style: request.systemStyle) {
            switch filter.style {
            case .display: picked = filter.includedDisplays.first.map { (.display, UInt64($0.displayID)) }
            case .window: picked = filter.includedWindows.first.map { (.window, UInt64($0.windowID)) }
            default: break
            }
        }
        return request.grant(for: choice, tabKey: { tabManager.stitchTabs.view(for: $0)?.page?.handle.raw }, picked: picked)
    }

    /// Brings forward the tab or window a Stitch page shares, as Chrome does once the page let it take the focus.
    private func focusStitchShare(_ surface: StitchDisplayMedia.Surface, key: UInt64) {
        switch surface {
        case .browser:
            if let tab = tabManager.openTabs.first(where: { tabManager.stitchTabs.view(for: $0.id)?.page?.handle.raw == key }) {
                switchToRecentTab(tab.id)
            }
        case .window:
            let info = CGWindowListCopyWindowInfo(.optionIncludingWindow, CGWindowID(key)) as? [[CFString: Any]]
            if let pid = info?.first?[kCGWindowOwnerPID] as? pid_t { NSRunningApplication(processIdentifier: pid)?.activate() }
        case .monitor:
            break
        }
    }

    /// The page menu of WebKit tabs at the pressed point: the link's, the image's, the selection's or the text field's
    /// items first, then Lilo's, then Inspect Element. Nothing for downloads or translation, which
    /// Stitch tabs lack.
    private func showStitchContextMenu(_ pressed: StitchHostedPage.ContextMenu, of view: StitchTabView) {
        guard view.isShown else { return }
        // A link opens where the page's own would: a Little window's in another, a peek's beside its opener, a page of no
        // space's (an extension's window) nowhere.
        let little = littleWindows[view.id]
        let opener = pagePopups[view.id]?.openerTabId ?? view.id
        let openInNewTab = { [weak self] (url: URL) in
            guard let self else { return }
            if let little { return _ = openLittleWindow(url: url, opener: little) }
            guard tabManager.tab(for: opener) != nil else { return }
            let beside = sidebarItemBeside(opener)
            if let created = createTabStateFirst(
                url: url, activate: false, opener: opener, sidebarParentFolderId: beside?.parentFolderId,
                sidebarSection: beside?.section, sidebarIndex: beside.map { $0.sortOrder + 1 }
            ) { noteBackgroundTab(created.id) }
        }
        let builder = ContextMenuBuilder(
            page: { [weak view] in (view?.url, view?.canGoBack == true, view?.canGoForward == true) },
            onGo: { [weak view] delta in if delta < 0 { view?.goBack() } else if delta > 0 { view?.goForward() } else { view?.reload() } },
            onOpenInNewTab: openInNewTab,
            onOpenInPrivateSpace: { [weak self, weak view] url in
                guard let self, let view, stitchSpaceId(of: view) != nil else { return }
                openLinkInNewPrivateSpace(url)
            },
            onOpenInNewWindow: { [weak self, weak view] url in
                guard let self, let view, let spaceId = stitchSpaceId(of: view) else { return }
                context.openWindow(on: spaceId, opening: .urls([url]))
            },
            // Not offered on Stitch tabs yet.
            onOpenInSplitView: { _ in },
            onOpenInLittleWindow: { _ in },
            onBookmark: { [weak self, weak view] in if let self, view === tabManager.activeStitchView { bookmarkCurrentTab(nil) } },
            onTranslate: nil,
            onDownload: nil,
            onSearchWeb: { [weak self] in
                guard let self, let search = URL(string: SearchQueryBridgeHandler.searchURL(for: pressed.selection, settings: context.settingsStore)) else { return }
                openInNewTab(search)
            },
            onSearchImage: { [weak self] url in
                guard let self else { return }
                let template = SearchQueryBridgeHandler.imageSearchEngine(settings: context.settingsStore).urlTemplate
                if let search = URL(string: SearchQueryBridgeHandler.searchURL(for: url.absoluteString, template: template)) { openInNewTab(search) }
            }
        )
        let menu = NSMenu()
        func add(_ title: String, _ icon: MenuIcon?, _ action: Selector?, target: AnyObject?, _ object: Any? = nil, id: String? = nil) {
            let item = menu.addItem(withTitle: title.localized, action: action, keyEquivalent: "")
            (item.target, item.image, item.representedObject) = (target, icon?.image, object)
            item.identifier = id.map { NSUserInterfaceItemIdentifier($0) }
        }
        let image = pressed.media == UInt32(StitchMedia.image.rawValue) ? pressed.sourceURL : nil
        // The view Stitch attaches over the tab's takes the page's edit commands, focused or not.
        let editor = view.subviews.first { $0.responds(to: #selector(NSText.paste(_:))) }
        if pressed.isEditable {
            add("Cut", nil, #selector(NSText.cut(_:)), target: editor)
            add("Copy", .copy, #selector(NSText.copy(_:)), target: editor)
            add("Paste", .paste, #selector(NSText.paste(_:)), target: editor)
        } else if !pressed.selection.isEmpty {
            add("Copy", .copy, #selector(NSText.copy(_:)), target: editor)
        }
        if !pressed.selection.isEmpty {
            // The builder titles and wires the search item it finds under this identifier.
            add("Search with %@", .find, nil, target: nil, id: "SearchWeb")
        }
        if let image {
            if menu.numberOfItems > 0 { menu.addItem(.separator()) }
            add("Copy Image Address", .copyLink, #selector(copyStitchMenuURL(_:)), target: self, image, id: "CopyImage")
        }
        builder.build(
            menu, linkURL: pressed.linkURL, imageURL: image, offersNewWindow: !prefersSingleWindow, searchEngineName: searchEngineName,
            imageSearchEngineName: imageSearchEngineName, isTextTarget: pressed.isEditable || !pressed.selection.isEmpty
        )
        if let link = pressed.linkURL {
            add("Copy Link Address", .copyLink, #selector(copyStitchMenuURL(_:)), target: self, link)
            menu.showItemImages()
        }
        menu.addItem(.separator())
        let extensionItems = tabManager.stitchTabs.extensionMenuItems(for: pressed, of: view)
        if !extensionItems.isEmpty {
            extensionItems.forEach(menu.addItem)
            menu.addItem(.separator())
        }
        let zoom = view.zoom ?? 1
        add("Inspect Element", .inspectElement, #selector(inspectStitchElement(_:)), target: self,
            [view, NSValue(point: NSPoint(x: pressed.point.x / zoom, y: pressed.point.y / zoom))] as [Any])
        menu.showItemImages()
        let host: NSView = unsafe view.window == nil ? contentContainerView : view
        let point = NSPoint(x: pressed.point.x, y: host.isFlipped ? pressed.point.y : host.bounds.height - pressed.point.y)
        withExtendedLifetime(builder) { _ = menu.popUp(positioning: nil, at: point, in: host) }
    }

    /// Opens DevTools on the element pressed, given in CSS pixels of the page's viewport.
    @objc private func inspectStitchElement(_ sender: NSMenuItem) {
        guard let pressed = sender.representedObject as? [Any], let view = pressed.first as? StitchTabView,
              let point = (pressed.last as? NSValue)?.pointValue else { return }
        view.showDevTools()?.inspect(at: point)
    }

    @objc private func copyStitchMenuURL(_ sender: NSMenuItem) {
        guard let url = sender.representedObject as? URL else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(url.absoluteString, forType: .string)
    }

    /// The login sheet of WebKit tabs over the tab, its saved password used first: in the profile's keychain, never
    /// for a private space.
    private func askStitchCredentials(_ challenge: StitchSessionRef.Challenge, for view: StitchTabView) {
        let session = view.session
        let identifier = session.identifier
        let profile = identifier.hasPrefix("persistent:") ? UUID(uuidString: String(identifier.dropFirst("persistent:".count))) : nil
        let method = NSURLAuthenticationMethodHTTPBasic
        let host = challenge.url.host() ?? ""
        // The request's URL may carry its own sign-in, which goes first, as in Chrome; refused once, the user decides.
        if !challenge.isProxy, view.urlSignInTried != challenge.url, let user = challenge.url.user(percentEncoded: false) {
            view.urlSignInTried = challenge.url
            return session.answerChallenge(challenge, user: user, password: challenge.url.password(percentEncoded: false) ?? "")
        }
        if view.agentDialogHandler?("\(host) asks for a sign-in: open https://user:password@\(host)/ to give it") == true {
            return session.answerChallenge(challenge, user: nil, password: "")
        }
        let port = challenge.url.port ?? (challenge.url.scheme == "https" ? 443 : 80)
        let space = challenge.isProxy
            ? URLProtectionSpace(proxyHost: host, port: port, type: NSURLProtectionSpaceHTTPProxy, realm: challenge.realm, authenticationMethod: method)
            : URLProtectionSpace(host: host, port: port, protocol: challenge.url.scheme, realm: challenge.realm, authenticationMethod: method)
        HTTPAuthChallengeHandler().resolve(
            space, previousFailureCount: challenge.isRetry ? 1 : 0, proposedUser: nil, keychainProfile: profile, present: view.presentModalDialog
        ) { disposition, credential in
            let user = disposition == .useCredential ? credential?.user : nil
            session.answerChallenge(challenge, user: user, password: credential?.password ?? "")
        }
    }

    /// The tab waits for the user while a dialog covers its page. The interface draws nothing over a page it embeds:
    /// the active tab shows natively meanwhile.
    private func stitchDialogsChanged(_ view: StitchTabView) {
        enqueueVisibleTabUpdate(updateRuntimeTab(id: view.id) { $0.awaitingInputSince = view.modalDialogs.isEmpty ? nil : Date() })
        if let tab = tabManager.activeTab, tab.id == view.id { showStitchTabView(view, for: tab) }
    }

    /// Saves the download in the tab's profile, or its private space, as a WebKit tab's.
    private func saveStitchDownload(_ download: StitchHostedPage.Download, of view: StitchTabView) {
        // A page of no space (a closing peek, an extension's window) saves nothing: its store would not be its own.
        guard let spaceId = stitchSpaceId(of: view), let space = context.spaceManager?.space(with: spaceId),
              let store = (try? context.profileContexts.context(for: space.profileId))?.downloads
        else { return download.request.answer(.deny) }
        let privateSpaceId = space.isPrivate ? spaceId : nil
        // A download replaces no document: a tab a page opened whose document never had a response closes, as in Chrome, once
        // the download is answered (its save panel is the tab's).
        let closes = view.isOpenedByPage && (view.page?.paint.firstByte ?? 0) == 0
        Task { [weak self, context] in
            await context.downloadManager.startStitchDownload(download, of: view.session, in: store, privateSpaceId: privateSpaceId, page: view)
            if closes { self?.closeTabStateFirst(id: view.id, undoable: false) }
        }
    }

    /// The engine's failure, "<url>: <net error>", as the error page reads a WebKit one: the URL error codes it knows
    /// for the network errors it explains, Chrome's code otherwise.
    static func stitchNavigationError(_ failure: String) -> (code: Int, name: String, url: String, noCertificate: Bool)? {
        guard let colon = failure.range(of: ": ", options: .backwards) else { return nil }
        let name = String(failure[colon.upperBound...])
        let codes: [String: Int] = [
            "NameNotResolved": NSURLErrorCannotFindHost, "AddressInvalid": NSURLErrorCannotFindHost,
            "TimedOut": NSURLErrorTimedOut, "ConnectionTimedOut": NSURLErrorTimedOut,
            "ConnectionRefused": NSURLErrorCannotConnectToHost, "ConnectionFailed": NSURLErrorCannotConnectToHost,
            "AddressUnreachable": NSURLErrorCannotConnectToHost, "ConnectionClosed": NSURLErrorNetworkConnectionLost,
            "ConnectionReset": NSURLErrorNetworkConnectionLost, "ConnectionAborted": NSURLErrorNetworkConnectionLost,
            "EmptyResponse": NSURLErrorNetworkConnectionLost, "InternetDisconnected": NSURLErrorNotConnectedToInternet,
            "CertDateInvalid": NSURLErrorServerCertificateHasBadDate, "CertAuthorityInvalid": NSURLErrorServerCertificateHasUnknownRoot,
            "CertCommonNameInvalid": NSURLErrorServerCertificateUntrusted, "CertInvalid": NSURLErrorServerCertificateUntrusted,
            "CertRevoked": NSURLErrorServerCertificateUntrusted, "SslProtocolError": NSURLErrorSecureConnectionFailed,
            "SslVersionOrCipherMismatch": NSURLErrorSecureConnectionFailed, "QuicHandshakeFailed": NSURLErrorSecureConnectionFailed
        ]
        let handshake = ["SslProtocolError", "SslVersionOrCipherMismatch", "QuicHandshakeFailed"].contains(name)
        return (codes[name] ?? NSURLErrorUnknown, name, String(failure[..<colon.lowerBound]), handshake)
    }

    /// The active tab's load times in ms from the person's action, or from its navigation start for one the page made,
    /// and its content process's memory and CPU time, read once for the site drawer. A value the engine does not tell is
    /// left out.
    func sendPageMetrics() {
        guard let tab = tabManager.activeTab else { return }
        let tabId = tab.id.uuidString
        if let view = tabManager.stitchTabs.view(for: tab.id) {
            var data: [String: Any] = ["tabId": tabId]
            if let page = view.page {
                // 0 is none yet.
                let (paint, fetch) = (page.paint, page.fetch)
                let start = view.asked.start == paint.start ? view.asked.at : paint.start
                let times = [
                    ("redirectStart", fetch.redirectStart), ("redirectEnd", fetch.redirectEnd), ("domainLookupStart", fetch.lookupStart),
                    ("connectEnd", fetch.connectEnd), ("requestStart", fetch.requestStart), ("firstByte", paint.firstByte),
                    ("downloaded", paint.downloaded), ("firstPaint", paint.first), ("contentfulPaint", paint.contentful),
                    ("domReady", paint.domReady), ("load", paint.load)
                ]
                // The request may go before the navigation starts, once the page it left let it go: from Lilo's ask on.
                for (key, at) in times where paint.start > 0 && at >= start {
                    data[key] = Double(at - start) / 1_000_000
                }
                let pid = page.helperPid > 0 ? page.helperPid : nil
                data["memoryBytes"] = pid.flatMap(ProcessTaskInfoSampler.physicalFootprint(pid:)).map { Double($0) }
                data["cpuMs"] = pid.flatMap(ProcessTaskInfoSampler.taskInfo(pid:)).map { Double(ProcessTaskInfoSampler.cpuNanoseconds($0)) / 1_000_000 }
            }
            return bridgeRouter.send(event: "pageMetricsLoaded", data: data)
        }
        guard let webView = tabManager.engineTab(for: tab.id)?.wkWebView else { return }
        let pid = WebViewPrivateAccessors(webView).pid("_webProcessIdentifier")
        let memory = pid.flatMap(ProcessTaskInfoSampler.physicalFootprint(pid:)).map { Double($0) }
        let cpu = pid.flatMap(ProcessTaskInfoSampler.taskInfo(pid:)).map { Double(ProcessTaskInfoSampler.cpuNanoseconds($0)) / 1_000_000 }
        Task { @MainActor [weak self] in
            // The bridge world reads the page's own timeline without leaving a trace the page can see.
            let times = try? await webView.callAsyncJavaScript(Self.pageTimesScript, contentWorld: PageWorld.bridgeWorld) as? [String: Any]
            var data: [String: Any] = ["tabId": tabId]
            data["memoryBytes"] = memory
            data["cpuMs"] = cpu
            for (key, value) in times ?? [:] { data[key] = value as? Double }
            self?.bridgeRouter.send(event: "pageMetricsLoaded", data: data)
        }
    }

    private static let pageTimesScript = """
        const navigation = performance.getEntriesByType('navigation')[0]
        const paint = name => performance.getEntriesByName(name, 'paint')[0]?.startTime ?? null
        // An event's start is 0 until it fired.
        return {
          redirectStart: navigation?.redirectStart || null, redirectEnd: navigation?.redirectEnd || null,
          domainLookupStart: navigation?.domainLookupStart || null, connectEnd: navigation?.connectEnd || null,
          requestStart: navigation?.requestStart || null,
          firstByte: navigation?.responseStart || null, downloaded: navigation?.responseEnd || null,
          firstPaint: paint('first-paint'), contentfulPaint: paint('first-contentful-paint'),
          domReady: navigation?.domContentLoadedEventStart || null, load: navigation?.loadEventStart || null
        }
        """

    /// Help > Report a Broken Page: Lilo's bug form, filled with the engine and the page's origin only, as a path or
    /// a query can hold tokens and the report is public.
    @objc func reportBrokenPage(_ sender: Any?) {
        guard let page = tabManager.activeTab?.url, let host = page.host() else { return }
        let onStitch = tabManager.activeStitchView != nil
        let os = ProcessInfo.processInfo.operatingSystemVersion
        let commit = Bundle.main.object(forInfoDictionaryKey: "LiloStitchCommit") as? String ?? ""
        let engine = onStitch ? "Stitch \(commit.prefix(9))" : WKEngineFactory.webKitDescription
        var form = URLComponents(string: "https://github.com/Alexays/Lilo/issues/new")
        form?.queryItems = [
            URLQueryItem(name: "template", value: "bug_report.yml"),
            URLQueryItem(name: "title", value: "[Broken page] \(host)"),
            URLQueryItem(name: "labels", value: onStitch ? "stitch" : nil),
            URLQueryItem(name: "lilo-version", value: Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String),
            URLQueryItem(name: "webkit-version", value: engine),
            URLQueryItem(name: "macos-version", value: "\(os.majorVersion).\(os.minorVersion).\(os.patchVersion)"),
            URLQueryItem(name: "actual", value: "URL: \(page.scheme ?? "https")://\(host)\nEngine: \(engine)\n\nWhat looks or works wrong:\n")
        ].filter { $0.value != nil }
        createTabStateFirst(url: form?.url)
    }

    func showStitchTabView(_ view: StitchTabView, for tab: Tab) {
        // The interface shows the page in its own element, but for a split, which lays its panes out natively, and for
        // docked DevTools, which shares the tab's frame with the page.
        let blocked = screenTimeBlockedTabIds.contains(tab.id)
        let embedded = !blocked && tabManager.activeSplit == nil && view.modalDialogs.isEmpty && view.devTools?.isDocked != true
            && view.embed(in: chromeView, as: "page")
        // The interface's page surface, over the content area, would take the pointer from a view shown under it.
        bridgeRouter.send(event: "stitchView", data: ["native": !embedded])
        if blocked {
            view.unembed(from: chromeView, as: "page")
            let retained = splitPanes.retainedViews(forTabId: tab.id)
            processOutgoingContentViews(contentContainerView.subviews.filter { subview in !retained.contains { $0 === subview } })
            layoutSplitContent()
            focusChrome()
            return
        }
        if embedded {
            chromeInput.setContentView(view)
            processOutgoingContentViews(contentContainerView.subviews.filter { $0 !== view })
            view.removeFromSuperview()
            if tab.url == nil { focusChrome() } else { focusContent(view) }
            return
        }
        view.unembed(from: chromeView, as: "page")
        showNativeContentView(view, forTabId: tab.id)
        view.devTools?.layOutDocked()
        // A blank tab opens with the command bar: keyboard focus stays in the chrome.
        if tab.url == nil { focusChrome() } else { focusContent(view) }
    }

    /// Test runs load throwaway pages that must never reach the user's Screen Time.
    static var reportsToScreenTime = !ProcessInfo.isRunningUnderXCTest

    /// Has Screen Time follow each web page the window shows. Private spaces keep no history, and an agent's browsing is not
    /// the user's: Screen Time records neither, its limits still apply to both.
    func reportShownPageToScreenTime() {
        guard Self.reportsToScreenTime else { return }
        let locked = tabManager.activeTab.flatMap { tabManager.protectingFolder(of: $0) }?.isLocked == true
        let shown = locked ? [] : tabManager.activeSplit?.layout.paneIds ?? tabManager.activeOpenTabId.map { [$0] } ?? []
        var pages: [UUID: (url: URL, suppress: Bool)] = [:]
        for id in shown {
            guard let tab = tabManager.tab(for: id), tab.kind == .web, let url = tab.url, url.scheme == "http" || url.scheme == "https" else { continue }
            pages[id] = (url, tab.isAgentControlled || tab.spaceId.flatMap { context.spaceManager?.space(with: $0) }?.isPrivate == true)
        }
        // A page no longer shown hands its controller to a newly shown one.
        var spare = screenTime.filter { pages[$0.key] == nil }.map(\.value)
        screenTime = screenTime.filter { pages[$0.key] != nil }
        let split = tabManager.activeSplit != nil
        for (id, page) in pages {
            let controller = screenTime[id] ?? spare.popLast() ?? {
                let controller = STWebpageController()
                screenTimeObservations[ObjectIdentifier(controller)] = controller.observe(\.urlIsBlocked) { [weak self] _, _ in
                    DispatchQueue.main.async { self?.updateScreenTimeBlocks() }
                }
                return controller
            }()
            screenTime[id] = controller
            if unsafe controller.view.superview !== contentContainerView { contentContainerView.addSubview(controller.view) }
            // A split's panes take their frames in SplitPanesController.applyFrames.
            if !split {
                controller.view.frame = contentContainerView.bounds
                controller.view.autoresizingMask = [.width, .height]
            }
            // The page shown so far must not be recorded under the next page's setting.
            if controller.suppressUsageRecording != page.suppress {
                controller.url = nil
                controller.suppressUsageRecording = page.suppress
            }
            if controller.url != page.url { controller.url = page.url }
        }
        for controller in spare {
            controller.url = nil
            controller.view.removeFromSuperview()
            screenTimeObservations[ObjectIdentifier(controller)] = nil
        }
        if split, splitPanes.split == tabManager.activeSplit { splitPanes.applyFrames(animatesFocus: false) }
        updateScreenTimeBlocks()
    }

    private func updateScreenTimeBlocks() {
        screenTimeBlockedTabIds = Set(screenTime.filter { $0.value.urlIsBlocked }.keys)
    }

    /// The cache partition of the tab's space: its profile's, or its own for a private space.
    func stitchFaviconPartition(of view: StitchTabView) -> UUID? {
        stitchSpaceId(of: view).flatMap { context.spaceManager?.space(with: $0) }?.dataStoreId
    }

    /// The space a page belongs to: its tab's, a peek's opener's, a Little window's.
    func stitchSpaceId(of view: StitchTabView) -> UUID? {
        tabManager.tab(for: view.id)?.spaceId ?? pagePopups[view.id].flatMap { tabManager.tab(for: $0.openerTabId)?.spaceId }
            ?? littleWindows[view.id]?.spaceId
    }

    private static let iconSession = URLSession(configuration: {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.timeoutIntervalForRequest = 10
        return configuration
    }())

    /// The page's icons through the favicon pipeline of WebKit tabs: the engine fetches none, so each is loaded here, without
    /// the page's cookies, once the coordinator picks it.
    private func loadStitchIcons(_ icons: [StitchHostedPage.Icon], of view: StitchTabView) {
        let offered = icons.map { icon in
            let size = icon.sizes.split(whereSeparator: \.isWhitespace).flatMap { $0.split(separator: "x", omittingEmptySubsequences: true) }
                .compactMap { Int($0) }.max() ?? 0
            return WKWebViewTab.LinkIcon(url: icon.url, size: size, isTouchIcon: icon.kind != UInt32(StitchIconKind.favicon.rawValue)) { receiver in
                guard let receiver else { return }
                Task {
                    let loaded = try? await Self.iconSession.data(from: icon.url)
                    let status = (loaded?.1 as? HTTPURLResponse)?.statusCode ?? 200
                    receiver(status == 200 ? loaded?.0 : nil)
                }
            }
        }
        faviconCoordinator.extract(
            tabId: view.id, partition: stitchFaviconPartition(of: view), currentURL: { [weak view] in view?.url }, icons: offered
        )
    }

    private func stitchViewDidChange(_ view: StitchTabView) {
        let loaded = !view.isLoading
        var urlChanged = false
        let updated = updateRuntimeTab(id: view.id) { tab in
            urlChanged = view.url != nil && view.url != tab.url
            if urlChanged, tab.url?.host?.lowercased() != view.url?.host?.lowercased() {
                (tab.faviconDominantColor, tab.faviconURL) = (nil, nil)
            }
            tab.isOnStitch = true
            if urlChanged { tab.hasBlockedPopup = false }
            tab.url = view.url ?? tab.url
            tab.title = resolvedTabTitle(currentTitle: view.title, url: tab.url, existingTitle: tab.title, pageLoaded: loaded)
            if loaded || !view.title.isEmpty, tab.matchesHomeURL(tab.url) { tab.homeTitle = tab.title }
            tab.isLoading = view.isLoading
            tab.estimatedProgress = view.isLoading ? view.progress : 1
            tab.canGoBack = view.canGoBack
            tab.canGoForward = view.canGoForward
            let lost = (code: NSURLErrorCannotLoadFromNetwork, name: view.failure, url: view.url?.absoluteString ?? "", noCertificate: false)
            let error = view.isLoading ? nil : view.isPageLost ? lost : Self.stitchNavigationError(view.failure)
            tab.hasNavigationError = error != nil
            tab.navigationErrorCode = error?.code ?? 0
            tab.navigationErrorDomain = error == nil ? "" : "Stitch"
            tab.navigationErrorDescription = error?.name ?? ""
            tab.navigationErrorURL = error?.url ?? ""
            tab.navigationErrorNoCertificate = error?.noCertificate ?? false
            // The engine lets no one past a revoked certificate.
            tab.navigationErrorUsesHSTS = error?.name == "CertRevoked"
            tab.navigationErrorRedirectedFrom = ""
        }
        guard let updated else { return }
        // The page that asked is gone: its prompts and dialogs go with it.
        if urlChanged { view.dismissModalDialogs() }
        if urlChanged, let origin = PermissionOriginKey.of(view.url) { denyPermissionRequests(forTab: view.id, notFromOrigin: origin) }
        // A page of another site takes that site's zoom; an agent's keeps CSS pixels, which its coordinates are in.
        if urlChanged, let host = view.url?.host?.lowercased() {
            let space = updated.spaceId.flatMap { context.spaceManager?.space(with: $0) }
            let zoom = space.flatMap { profileContext?.history.zoom(forHost: host, partition: $0.isPrivate ? $0.id.uuidString : nil) }
            view.setZoom(view.agentDialogHandler != nil ? 1 : zoom)
        }
        enqueueVisibleTabUpdate(updated)
        if urlChanged {
            faviconCoordinator.applyCached(tabId: view.id, url: view.url, partition: stitchFaviconPartition(of: view))
        }
        if urlChanged, tabManager.activeSplit?.layout.paneIds.contains(view.id) ?? (view.id == tabManager.activeOpenTabId) {
            reportShownPageToScreenTime()
        }
        if view.id == tabManager.activeOpenTabId {
            syncPageBar()
            publishActiveTab()
        }
        if loaded, let url = view.url {
            recordStitchVisit(of: view, url: url, spaceId: updated.spaceId, isProtected: tabManager.protectingFolder(of: updated) != nil, urlChanged: urlChanged)
        }
    }

    /// One visit per address the page commits or moves to; the title it sets after takes the visit's name up to five
    /// times, within five seconds for an address within the page. Never for a Private Space or a locked folder.
    func recordStitchVisit(of view: StitchTabView, url: URL, spaceId: UUID?, isProtected: Bool, urlChanged: Bool, openedFrom: String? = nil) {
        // The space's profile keeps the visit: a Little window's space may be another profile's than the window's.
        guard let space = spaceId.flatMap({ context.spaceManager?.space(with: $0) }), !space.isPrivate, !isProtected,
              let history = try? context.profileContexts.context(for: space.profileId).history else { return }
        let title = view.title.trimmingCharacters(in: .whitespacesAndNewlines)
        if let visit = view.visit, visit.url == url {
            guard !title.isEmpty, title != visit.title, visit.changesLeft > 0,
                  visit.renamableUntil.map({ ContinuousClock.now < $0 }) ?? true else { return }
            view.visit = (url, title, visit.changesLeft - 1, visit.renamableUntil)
            history.scheduleUpdateTitle(url: url.absoluteString, title: title)
            return
        }
        guard url.scheme == "https" || url.scheme == "http" else { return }
        history.scheduleRecordVisit(url: url.absoluteString, title: title, openedFrom: openedFrom)
        view.visit = (url, title, 5, urlChanged ? .now + .seconds(5) : nil)
    }

    /// A link or window of the page for another browsing context: a tab right after the page, in its folder, its page the
    /// one the engine opens with the asking document's request.
    private func openStitchNavigation(from view: StitchTabView, url: URL, request: StitchReplyRef, inBackground: Bool, isUser: Bool) {
        // A peek's or a popup's link opens beside the tab it came from.
        let opener = pagePopups[view.id]?.openerTabId ?? view.id
        // Without the user's activation only a site allowed pop-ups opens one, as in a WebKit tab; any other is refused and shown.
        if !isUser, PermissionOriginKey.of(view.url).flatMap({ storedPermissionDecision(type: "popups", origin: $0, tabId: view.id) }) != true {
            return updateAndEmit(opener) { $0.hasBlockedPopup = true }
        }
        // A page of no space shown here (an extension's window) opens nothing in it.
        guard ["http", "https"].contains(url.scheme?.lowercased()), let spaceId = stitchSpaceId(of: view), spaceId == tabManager.currentSpaceId
        else { return }
        let previous = lastTabOpenedFromLink.flatMap { $0.openerId == opener ? sidebarItemBeside($0.tabId) : nil }
        let beside = previous ?? sidebarItemBeside(opener)
        // Activated once its page gives it a URL: an active tab without one is a blank tab, which opens the command bar.
        guard let created = createTabStateFirst(
            url: nil, activate: false, opener: opener, sidebarParentFolderId: beside?.parentFolderId,
            sidebarSection: beside?.section, sidebarIndex: beside.map { $0.sortOrder + 1 }
        ), let target = tabManager.ensureStitchView(forTabId: created.id) else { return }
        lastTabOpenedFromLink = (opener, created.id)
        target.isOpenedByPage = true
        target.open(request, url: url)
        if inBackground { noteBackgroundTab(created.id) } else { activateTabStateFirst(id: created.id) }
    }
}
