// Keyboard shortcuts and menu actions.

import AppKit
import UniformTypeIdentifiers
import WebKit

extension MainWindowController {
    // MARK: - Menu Actions

    @objc func newTab(_ sender: Any?) {
        // A chrome_url_overrides.newtab extension replaces the blank new tab (only this user-facing
        // path, never session-restore or programmatic tab creation).
        if let url = newTabOverrideURL {
            createTabStateFirst(url: url)
        } else {
            focusChrome()
            bridgeRouter.send(event: "openCommandBar", data: ["createOnSubmit": true])
        }
    }

    /// As in Chrome, no extension page replaces a private space's new tab: it would run outside the space's store.
    var newTabOverrideURL: URL? {
        tabManager.windowAdapter?.isPrivateWindow == true ? nil : profileContext?.extensions.activeNewTabOverrideURL
    }

    func openBlankTabWithCommandBar() {
        createTabStateFirst(url: nil)
        bridgeRouter.send(event: "openCommandBar", data: ["newTab": true])
    }
    @objc func newPrivateSpace(_ sender: Any?) {
        // An agent's isolated tabs live in a private space too: that one is the agent's, never reused here.
        let agentSessions = context.agentControl.sessions
        if let existingPrivateSpace = context.spaceManager?.spaces.first(where: { space in
            space.isPrivate && !agentSessions.contains { $0.isolatedSpaceId == space.id }
        }) {
            if tabManager.currentSpaceId != existingPrivateSpace.id {
                switchToSpace(existingPrivateSpace.id)
            }
            openBlankTabWithCommandBar()
            return
        }

        do {
            try createSpace(
                name: "Private".localized,
                icon: "🔒",
                color: "#3f4656",
                isPrivate: true,
                targetProfileId: nil
            )
            openBlankTabWithCommandBar()
        } catch {
            Self.logger.error("Failed to create private space: \(error.localizedDescription, privacy: .public)")
        }
    }

    @objc func closeCurrentTab(_ sender: Any?) {
        if let popup = pagePopups.values.first(where: { $0.window?.isKeyWindow == true }) {
            popup.requestClose()
        } else if tabGlance.hasFocus {
            endTabGlance(notify: true)
        } else if changesPeek != nil {
            dismissChangesPeek()
        } else if let peek = pagePopups.values.first(where: { unsafe $0.peekView?.superview != nil }) {
            peek.requestClose()
        } else if pageShellOpen {
            // The chrome closes the system screen covering the page; the tab under it stays.
            bridgeRouter.send(event: "closePageShell")
        } else if let id = tabManager.activeOpenTabId {
            closeTabStateFirst(id: id)
        }
    }

    @objc func toggleReader(_ sender: Any?) {
        guard let id = tabManager.activeOpenTabId, let engine = tabManager.activeEngineTab else { return }
        if readerModeTabs.contains(id) {
            readerModeTabs.remove(id)
            tabManager.reloadActiveTab()
        } else {
            ReaderMode.apply(to: engine.wkWebView) { [weak self] rendered in
                if rendered { self?.readerModeTabs.insert(id) } else { NSSound.beep() }
            }
        }
    }
    @objc func openSettings(_ sender: Any?) {
        focusChrome()
        bridgeRouter.send(event: "openSettings")
    }
    @objc func clearBrowsingData(_ sender: Any?) {
        focusChrome()
        bridgeRouter.send(event: "openClearBrowsingData")
    }
    @objc func replayOnboarding(_ sender: Any?) { bridgeRouter.send(event: "startOnboarding") }
    @objc func openDesignSystem(_ sender: Any?) { bridgeRouter.send(event: "openDesignSystem") }
    @objc func openDiagnostics(_ sender: Any?) { bridgeRouter.send(event: "openDiagnostics") }
    @objc func togglePerfRecording(_ sender: Any?) { context.togglePerfRecording() }
    @objc func openProcessManager(_ sender: Any?) {
        focusChrome()
        bridgeRouter.send(event: "openProcessManager")
    }
    @objc func openDownloads(_ sender: Any?) {
        focusChrome()
        bridgeRouter.send(event: "openDownloads")
    }
    @objc func openFeatureFlags(_ sender: Any?) { bridgeRouter.send(event: "openConfig") }
    @objc func togglePictureInPicture(_ sender: Any?) { tabManager.activeEngineTab?.togglePictureInPicture() }
    @objc func openHistory(_ sender: Any?) {
        focusChrome()
        bridgeRouter.send(event: "openHistory")
    }
    @objc func addExtension(_ sender: Any?) { createTabStateFirst(url: URL(string: "https://chromewebstore.google.com")) }
    @objc func manageExtensions(_ sender: Any?) {
        focusChrome()
        bridgeRouter.send(event: "openExtensions")
    }

    @objc func openExtensionFromMenu(_ sender: NSMenuItem) {
        guard let extensionId = sender.representedObject as? String else { return }
        Task { @MainActor [weak self] in
            guard let self,
                  let registry = self.profileContext?.extensions,
                  registry.context(for: extensionId) != nil else { return }
            if registry.toggleSidePanelOnActionClick?(extensionId, self) == true { return }
            registry.noteUserGesture(extensionId: extensionId)
            registry.delegate.closeOpenActionPopups(reason: "menu open", extensionId: extensionId)
            let actionTabAdapter = self.tabManager.activeOpenTabId.flatMap { self.tabManager.tabAdapter(for: $0) }
            if let actionTabAdapter {
                registry.delegate.windowAdapter?.activeAdapter = actionTabAdapter
            }
            await registry.backgrounds.ensureResponsive(extensionId)
            // Re-fetch: a stale worker is reloaded into a new context (see handleOpenExtensionPopup).
            guard let context = registry.context(for: extensionId) else { return }
            let tab = actionTabAdapter ?? registry.delegate.windowAdapter?.activeTab
            if registry.performsActionOnStitch(extensionId, tab: tab) { return }
            // Reading the popup creates it: watched before its first frame loads.
            if let popup = context.action(for: tab)?.popupWebView { registry.frameCookies.watch(popup) }
            context.performAction(for: tab)
        }
    }

    @objc func copyCurrentURL(_ sender: Any?) {
        guard let url = focusedPageURL?.absoluteString,
              !url.isEmpty else {
            bridgeRouter.send(event: "urlCopyFailed")
            return
        }

        chromeView.pasteboard.clearContents()
        let didCopy = chromeView.pasteboard.setString(url, forType: .string)
        bridgeRouter.send(event: didCopy ? "urlCopied" : "urlCopyFailed")
    }

    @objc func printCurrentPage(_ sender: Any?) {
        if let view = tabManager.activeStitchView { printStitchPage(view) } else { focusedEngineTab?.printPage(in: window) }
    }

    @objc func savePageAs(_ sender: Any?) {
        guard let window, let webView = focusedEngineTab?.wkWebView, let pageURL = webView.url else { return }
        let page = WebViewPrivateAccessors(webView)
        // A PDF, an image or any other document WebKit shows as is saves as the bytes it loaded, under its own name.
        // A web page saves as a web archive: a paginated PDF of it is the print panel's.
        let mimeType = page.string("_MIMEType") ?? "text/html"
        let isWebPage = mimeType == "text/html" || mimeType == "application/xhtml+xml"
        let panel = NSSavePanel()
        panel.allowedContentTypes = [isWebPage ? .webArchive : UTType(mimeType: mimeType) ?? .data]
        let fileName = pageURL.lastPathComponent
        let title = !isWebPage && !fileName.isEmpty && fileName != "/" ? fileName
            : (webView.title?.isEmpty == false ? webView.title : pageURL.host()) ?? "Page"
        panel.nameFieldStringValue = title.replacingOccurrences(of: "/", with: "-").replacingOccurrences(of: ":", with: "-")
        panel.beginSheetModal(for: window) { response in
            guard response == .OK, let url = panel.url else { return }
            Task { @MainActor in
                do {
                    let data: Data = try await withCheckedThrowingContinuation { continuation in
                        if isWebPage {
                            webView.createWebArchiveData { continuation.resume(with: $0) }
                        } else if !page.mainResourceData(completion: { data in
                            continuation.resume(with: data.map(Result.success) ?? .failure(CocoaError(.fileReadUnknown)))
                        }) {
                            continuation.resume(throwing: CocoaError(.featureUnsupported))
                        }
                    }
                    try data.write(to: url, options: .atomic)
                    DownloadQuarantine.stamp(path: url.path, source: pageURL.absoluteString)
                    // A private page leaves no trace of where it came from.
                    if webView.configuration.websiteDataStore.isPersistent {
                        DownloadQuarantine.recordOrigin(path: url.path, urls: [pageURL.absoluteString])
                    }
                } catch {
                    NSAlert(error: error).beginSheetModal(for: window, completionHandler: nil)
                }
            }
        }
    }

    @objc func translatePage(_ sender: Any?) {
        if let engine = focusedEngineTab { tabRequestsTranslation(engine) }
    }

    func tabRequestsTranslation(_ tab: WKWebViewTab) {
        if unsafe pageTranslator.hostView.superview == nil { window?.contentView?.addSubview(pageTranslator.hostView) }
        Task { await pageTranslator.toggle(in: tab.wkWebView) }
    }

    @objc func viewPageSource(_ sender: Any?) {
        guard let url = focusedPageURL, url.scheme == "http" || url.scheme == "https",
              let source = URL(string: "\(ViewSourceSchemeHandler.scheme):\(url.absoluteString)") else { return }
        // The markup the tab already loaded: a re-fetch costs a slow link the whole page, and may get another one.
        let handedOver = focusedEngineTab.map { engine in
            WebViewPrivateAccessors(engine.wkWebView).mainResourceData { [weak self] data in
                guard let self else { return }
                if let data, engine.currentURL == url { context.engineFactory.viewSourceSchemeHandler.handOver(data, of: url) }
                createTabStateFirst(url: source)
            }
        } ?? false
        if !handedOver { createTabStateFirst(url: source) }
    }
    @objc func duplicateCurrentTab(_ sender: Any?) { if let tab = tabManager.visibleActiveTab { duplicateTab(tab) } }
    @objc func restoreClosedTab(_ sender: Any?) { _ = restoreClosedTabStateFirst() }

    /// During a call, toggles the call's microphone instead: muting the call's tab would silence the others.
    @objc func toggleMuteCurrentTab(_ sender: Any?) {
        if let call = shownCallTab { return controlCall(tabId: call.id, action: "togglemicrophone") }
        if let id = tabManager.activeOpenTabId, let tab = tabManager.activeTab { tabManager.setTabMuted(id: id, muted: !tab.isMuted) }
    }

    @objc func showWebInspector(_ sender: Any?) {
        if let engine = focusedEngineTab { engine.showWebInspector() } else { tabManager.activeStitchView?.showDevTools()?.show() }
    }
    @objc func inspectElement(_ sender: Any?) {
        if let engine = focusedEngineTab {
            engine.toggleWebInspectorElementSelection()
        } else {
            tabManager.activeStitchView?.showDevTools()?.show("DevToolsAPI.enterInspectElementMode()")
        }
    }
    @objc func showWebInspectorConsole(_ sender: Any?) {
        if let engine = focusedEngineTab { engine.showWebInspectorConsole() } else { tabManager.activeStitchView?.showDevTools()?.show("DevToolsAPI.showPanel('console')") }
    }
    @objc func showWebInspectorResources(_ sender: Any?) {
        if let engine = focusedEngineTab { engine.showWebInspectorResources() } else { tabManager.activeStitchView?.showDevTools()?.show("DevToolsAPI.showPanel('sources')") }
    }
    @objc func toggleWebInspectorPageProfiling(_ sender: Any?) { focusedEngineTab?.toggleWebInspectorPageProfiling() }

    /// The tab whose responsive preview the menu, the device toolbar and the chrome's state all mean: the shown
    /// tab outside a split. Nil on a tab whose engine has no preview yet (a Stitch tab).
    var responsiveTarget: WKWebViewTab? { tabManager.activeSplit == nil ? tabManager.activeEngineTab : nil }

    /// Enters or leaves the responsive-design preview of the shown tab, as Safari's Develop menu does.
    /// It enters at the size the page already has, so nothing jumps until a size is picked.
    @objc func toggleResponsiveDesignMode(_ sender: Any?) {
        guard let engine = responsiveTarget else { return }
        let bounds = contentContainerView.bounds
        let room = NSSize(
            width: (bounds.width - 2 * ResponsiveMode.margin).rounded(.down),
            height: (bounds.height - 2 * ResponsiveMode.margin - ResponsiveMode.toolbarRoom).rounded(.down)
        )
        setResponsiveMode(engine.responsiveMode == nil ? ResponsiveMode(size: room) : nil)
    }

    /// The chrome's device toolbar or the menu changes the preview of the shown tab.
    func setResponsiveMode(_ mode: ResponsiveMode?) {
        guard let engine = responsiveTarget else { return }
        engine.responsiveMode = mode
        engine.fitView(in: contentContainerView.bounds)
        (contentContainerView as? ContentContainerView)?.updateStage(under: engine.view, fixedSize: engine.responsiveMode != nil || engine.agentViewport != nil)
        sendResponsiveMode()
    }

    /// Tells the chrome the shown tab's preview, so its device toolbar never shows another tab's.
    func sendResponsiveMode() {
        // Every tab switch calls this: only a shown tab with a preview pays responsiveTarget's lilo-core lookups.
        let shown = tabManager.activeTabId.flatMap(tabManager.engineHost.engine(for:))
        let mode = shown?.responsiveMode == nil ? nil : responsiveTarget?.responsiveMode
        guard mode != sentResponsiveMode else { return }
        sentResponsiveMode = mode
        guard let mode else { return bridgeRouter.send(latest: "responsiveModeChanged", data: ["active": false]) }
        bridgeRouter.send(latest: "responsiveModeChanged", data: [
            "active": true,
            "width": Double(mode.size.width),
            "height": Double(mode.size.height),
            "deviceScaleFactor": Double(mode.deviceScaleFactor),
            "mobileUserAgent": mode.mobileUserAgent
        ])
    }

    @objc func reloadCurrentPageFromOrigin(_ sender: Any?) {
        if let engine = focusedEngineTab, engine !== tabManager.activeEngineTab { return engine.reloadFromOrigin() }
        if let url = tabManager.activeTab?.url, let space = context.spaceManager?.space(with: tabManager.currentSpaceId),
           let store = context.faviconStore(for: space.dataStoreId) {
            store.core.removeFavicon(url: url.absoluteString, partition: store.partition)
        }
        tabManager.reloadActiveTab(fromOrigin: true)
    }

    // MARK: - Menu-bar navigation / zoom / find actions
    //
    // Shared with the keyboard shortcuts below: menu items carry the key equivalents (so the combos
    // show in the menu), and these actions back both the menu and the chrome's own controls.

    @objc func goBackInHistory(_ sender: Any?) {
        if let engine = focusedEngineTab { engine.goBack() } else { tabManager.activeStitchView?.goBack() }
    }
    @objc func goForwardInHistory(_ sender: Any?) {
        if let engine = focusedEngineTab { engine.goForward() } else { tabManager.activeStitchView?.goForward() }
    }

    /// The active tab's previous or next page in a new tab, as Cmd- or middle-clicking Back and Forward does in Chrome and Safari.
    func openHistoryInNewTab(forward: Bool, inBackground: Bool) {
        guard let view = tabManager.activeStitchView, let history = view.page?.history else { return }
        let index = history.index + (forward ? 1 : -1)
        guard history.urls.indices.contains(index), let url = history.urls[index], ["http", "https"].contains(url.scheme?.lowercased()),
              let created = createTabStateFirst(url: url, activate: !inBackground, opener: view.id) else { return }
        if inBackground { noteBackgroundTab(created.id) }
    }
    @objc func reloadCurrentPage(_ sender: Any?) {
        if let engine = focusedEngineTab, engine !== tabManager.activeEngineTab { engine.reload() } else { tabManager.reloadActiveTab() }
    }
    @objc func stopLoadingCurrentPage(_ sender: Any?) {
        if let engine = focusedEngineTab { engine.stopLoading() } else { tabManager.activeStitchView?.stopLoading() }
    }
    @objc func zoomInCurrentPage(_ sender: Any?) { zoomActiveTab(in: true) }
    @objc func zoomOutCurrentPage(_ sender: Any?) { zoomActiveTab(in: false) }
    @objc func resetCurrentPageZoom(_ sender: Any?) { resetActiveTabZoom() }
    @objc func showFindBar(_ sender: Any?) { presentFindBar() }
    @objc func openLocation(_ sender: Any?) {
        focusChrome()
        bridgeRouter.send(event: "toggleCommandBar", data: ["prefill": tabManager.visibleActiveTab?.url?.absoluteString ?? "", "selectAll": true])
    }
    @objc func toggleSidebarVisibility(_ sender: Any?) { toggleSidebar() }
    @objc func toggleToolbarVisibility(_ sender: Any?) { toggleToolbar() }
    @objc func showNextTab(_ sender: Any?) { switchToAdjacentTab(forward: true) }
    @objc func showPreviousTab(_ sender: Any?) { switchToAdjacentTab(forward: false) }
    /// A page picked in the History menu loads in the current tab.
    @objc func openHistoryItem(_ sender: NSMenuItem) {
        guard let url = sender.representedObject as? URL else { return }
        if tabManager.activeTab?.kind == .web, let engine = tabManager.activeEngineTab { engine.loadURL(url) } else { createTabStateFirst(url: url) }
    }
    @objc func openHelp(_ sender: Any?) { createTabStateFirst(url: URL(string: "https://github.com/Alexays/Lilo#readme")) }
    @objc func reportIssue(_ sender: Any?) {
        let os = ProcessInfo.processInfo.operatingSystemVersion
        var form = URLComponents(string: "https://github.com/Alexays/Lilo/issues/new")
        form?.queryItems = [
            URLQueryItem(name: "template", value: "bug_report.yml"),
            URLQueryItem(name: "lilo-version", value: Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String),
            URLQueryItem(name: "webkit-version", value: WKEngineFactory.webKitDescription),
            URLQueryItem(name: "macos-version", value: "\(os.majorVersion).\(os.minorVersion).\(os.patchVersion)")
        ]
        createTabStateFirst(url: form?.url)
    }
    /// The bug report form, filled in about the active page freezing; the user reviews it and sends it, or not.
    func reportUnresponsivePage() {
        let page = tabManager.activeEngineTab?.currentURL
        // Only the origin goes in the report: a path or query can hold tokens, and this URL lands in history and a public issue.
        let origin = page.map { "\($0.scheme ?? "")://\($0.host() ?? "")" } ?? ""
        let os = ProcessInfo.processInfo.operatingSystemVersion
        let extensions = profileContext?.extensions.loadedExtensions.map { $0.context.webExtension.displayName ?? $0.id } ?? []
        var form = URLComponents(string: "https://github.com/Alexays/Lilo/issues/new")
        form?.queryItems = [
            URLQueryItem(name: "template", value: "bug_report.yml"),
            URLQueryItem(name: "title", value: "[Bug] \(page?.host() ?? "A page") keeps freezing"),
            URLQueryItem(name: "lilo-version", value: Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String),
            URLQueryItem(name: "webkit-version", value: WKEngineFactory.webKitDescription),
            URLQueryItem(name: "macos-version", value: "\(os.majorVersion).\(os.minorVersion).\(os.patchVersion)"),
            URLQueryItem(name: "actual", value: """
                The page stopped responding twice in a row.

                URL: \(origin)
                Enabled extensions: \(extensions.isEmpty ? "none" : extensions.joined(separator: ", "))
                """)
        ]
        createTabStateFirst(url: form?.url)
    }
    @objc func findNextMatch(_ sender: Any?) {
        if let terminal = activeTerminalView {
            terminal.findAgain(older: true)
        } else if tabManager.activeTab?.agentId != nil {
            // The chrome draws a conversation: its find bar searches the thread itself.
            bridgeRouter.send(event: "findStep", data: ["forward": true])
        } else if let engine = focusedEngineTab {
            engine.findNext()
        } else {
            tabManager.activeStitchView?.findAgain(backward: false)
        }
    }

    @objc func findPreviousMatch(_ sender: Any?) {
        if let terminal = activeTerminalView {
            terminal.findAgain(older: false)
        } else if tabManager.activeTab?.agentId != nil {
            bridgeRouter.send(event: "findStep", data: ["forward": false])
        } else if let engine = focusedEngineTab {
            engine.findPrevious()
        } else {
            tabManager.activeStitchView?.findAgain(backward: true)
        }
    }

    /// Searches for the page's selection without opening the find bar, so Find Next goes on from there.
    @objc func useSelectionForFind(_ sender: Any?) {
        guard let engine = focusedEngineTab else { return }
        Task { @MainActor in
            guard let text = await engine.selectedTextForFind() else { return }
            engine.findInPage(text, caseSensitive: false)
        }
    }

    /// Chrome's zoom levels, which zooming in and out steps through.
    static let pageZoomLevels: [Double] = [0.25, 1 / 3, 0.5, 2 / 3, 0.75, 0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3, 4, 5]

    /// Moves the shown page's zoom to the next level up or down, persisted per host and reflected in the chrome.
    func zoomActiveTab(in zoomIn: Bool) {
        if let terminal = activeTerminalView {
            bridgeRouter.send(event: "zoomChanged", data: ["level": terminal.setZoom(by: zoomIn ? 1 : -1)])
            return
        }
        if focusedEngineTab == nil, let view = tabManager.activeStitchView {
            let zoom = view.zoom ?? context.settingsStore?.defaultZoom ?? 1
            let next = zoomIn ? Self.pageZoomLevels.first { $0 > zoom + 0.001 } : Self.pageZoomLevels.last { $0 < zoom - 0.001 }
            if let next { applyUserZoom(next, to: view) }
            return
        }
        guard let engine = focusedEngineTab else { return }
        let zoom = engine.zoom
        let next = zoomIn ? Self.pageZoomLevels.first { $0 > zoom + 0.001 } : Self.pageZoomLevels.last { $0 < zoom - 0.001 }
        if let next { applyUserZoom(next, to: engine) }
    }

    func resetActiveTabZoom() {
        if let terminal = activeTerminalView {
            bridgeRouter.send(event: "zoomChanged", data: ["level": terminal.setZoom(by: nil)])
            return
        }
        if focusedEngineTab == nil, let view = tabManager.activeStitchView {
            return applyUserZoom(context.settingsStore?.defaultZoom ?? 1, to: view)
        }
        guard let engine = focusedEngineTab else { return }
        applyUserZoom(context.settingsStore?.defaultZoom ?? 1, to: engine)
    }

    /// A zoom the user asked for on a Stitch tab, kept for its site; a Private Space keeps it in memory over the profile's.
    private func applyUserZoom(_ zoom: Double, to view: StitchTabView) {
        let defaultZoom = context.settingsStore?.defaultZoom ?? 1
        view.setZoom(abs(zoom - defaultZoom) < 0.01 ? nil : zoom)
        // A tab whose space is unknown keeps its zoom nowhere: only a known public space writes the profile's.
        if let host = view.url?.host, let space = tabManager.tab(for: view.id)?.spaceId.flatMap({ context.spaceManager?.space(with: $0) }) {
            profileContext?.history.setZoom(zoom, forHost: host, default: defaultZoom, partition: space.isPrivate ? space.id.uuidString : nil)
        }
        bridgeRouter.send(event: "zoomChanged", data: ["level": zoom])
    }

    /// A zoom the user asked for, as the tab's extension zoom settings allow: a disabled tab ignores
    /// it and a manual one only tells its extension.
    private func applyUserZoom(_ zoom: Double, to engine: WKWebViewTab) {
        switch engine.zoomSettings.mode {
        case "disabled": return
        case "manual": return engine.reportZoomChange(from: engine.zoom, to: zoom)
        default: engine.setPageZoom(zoom)
        }
        if engine.zoomSettings.scope == "per-origin", let host = engine.currentURL?.host {
            profileContext?.history.setZoom(zoom, forHost: host, default: context.settingsStore?.defaultZoom ?? 1,
                                            partition: privateSpaceId(of: engine)?.uuidString)
        }
        bridgeRouter.send(event: "zoomChanged", data: ["level": zoom])
        if let adapter = tabManager.tabAdapter(for: engine.id), let registry = tabManager.extensionRegistry, registry.hasLoadedExtensions {
            registry.controller.didChangeTabProperties(.zoomFactor, for: adapter)
        }
    }

    func presentFindBar() {
        Task { @MainActor [weak self] in
            guard let self else { return }
            let selectedText = if let terminal = activeTerminalView {
                terminal.session.withLockedTerminal { $0.selectionText }
            } else {
                await focusedEngineTab?.selectedTextForFind()
            }
            focusChrome()
            if let selectedText {
                bridgeRouter.send(event: "toggleFindBar", data: ["query": selectedText])
            } else {
                bridgeRouter.send(event: "toggleFindBar")
            }
        }
    }

    // MARK: - Keyboard Shortcuts

    func handleMonitoredKeyboardEvent(_ event: NSEvent) -> Bool {
        // Every window's monitor sees every key: a browser window handles its own, and the
        // active one also those of floating panels (extension popovers, panels, Little windows). Page popups,
        // the detached inspector, sheets and modal panels keep their keys.
        let target = event.window
        guard target === window
            || (context.windows.activeWindow === self
                && (target == nil || (target is NSPanel && !(target is NSSavePanel)
                    && target?.sheetParent == nil && NSApp.modalWindow == nil)))
        else { return false }
        if isShowingWhatsNew { return false }
        if event.type == .flagsChanged {
            // Pushes Command-key state to the chrome so the hover-link pill can flag "open in background tab".
            let down = event.modifierFlags.contains(.command)
            if down != lastCommandKeyDown {
                lastCommandKeyDown = down
                bridgeRouter.send(latest: "commandKeyChanged", data: ["down": down])
            }
        }
        if event.type == .keyDown, let id = recordingShortcutId {
            recordShortcut(event, for: id)
            return true
        }
        if handleTabSwitcherEvent(event) { return true }
        // ⌘← and ⌘→ go through history as in Chrome, while the focused page has no caret or selection for them to move:
        // WebKit would scroll with them otherwise, so the page never lets them go.
        if event.type == .keyDown, event.keyCode == 123 || event.keyCode == 124,
           event.modifierFlags.intersection(.deviceIndependentFlagsMask).subtracting([.numericPad, .function]) == .command,
           let webView = window?.firstResponder as? WKWebView,
           WebViewPrivateAccessors(webView).int("_selectionAttributes") == 0 {
            if event.keyCode == 123 { goBackInHistory(nil) } else { goForwardInHistory(nil) }
            return true
        }
        // Escape while a press is held in the chrome (a sidebar drag) belongs to that drag,
        // wherever key focus is.
        if event.type == .keyDown, event.keyCode == 53, chromeView.holdsPress {
            bridgeRouter.send(event: "cancelDrag")
            return true
        }
        // Escape stops a loading page as in Chrome, once a focused page lets it go; the chrome's own Escape
        // (command bar, find bar) and the page's dialog come first.
        if event.type == .keyDown, event.keyCode == 53,
           event.modifierFlags.intersection(.deviceIndependentFlagsMask).subtracting([.numericPad, .function]).isEmpty,
           window?.firstResponder !== chromeView, let engine = focusedEngineTab, engine.isLoading, engine.modalDialogs.isEmpty {
            if event !== keyLeftToPage, window?.firstResponder is WKWebView {
                keyLeftToPage = event
                return false
            }
            keyLeftToPage = nil
            engine.stopLoading()
            return true
        }
        return (event.type == .keyDown && handleKeyboardShortcut(event))
            || (event.type == .keyDown && profileContext?.extensions.handleExtensionKeyDown(event) == true)
            || routeUnhandledGlobalEvent(event)
    }

    /// Keys a page never gets, as in Chrome: opening, closing, reopening and walking tabs, windows and spaces, and the
    /// address bar. A focused page sees every other shortcut first, which runs once WebKit sends the key back unhandled.
    private static let reservedShortcuts = Set([
        "tab.new", "space.newPrivate", "tab.close", "window.close", "location.open", "tab.reopenClosed",
        "tab.next", "tab.previous", "tab.recentNext", "tab.recentPrevious", "space.next", "space.previous"
    ] + (1...9).flatMap { ["tab.select\($0)", "space.select\($0)"] })

    /// Runs the shortcut `event` types, or leaves it to the focused page or to its menu item.
    func handleKeyboardShortcut(_ event: NSEvent) -> Bool {
        guard let id = KeyboardShortcuts.action(for: event) else { return false }
        if event === keyLeftToPage {
            keyLeftToPage = nil
        } else if !Self.reservedShortcuts.contains(id), (event.window ?? window)?.firstResponder is WKWebView {
            keyLeftToPage = event
            return false
        }
        // Without a page, as on a terminal tab, these keys go on to the focused view and the menus.
        if focusedEngineTab == nil, ["history.back", "history.forward", "page.print", "page.save"].contains(id) { return false }
        // A Little window closes, reloads and addresses its own page; its other shortcuts act on this window.
        if let little = event.window as? LittlePanel, let action = [
            "tab.close": #selector(closeCurrentTab(_:)), "window.close": #selector(NSWindow.performClose(_:)),
            "location.open": #selector(openLocation(_:)), "page.reload": #selector(reloadCurrentPage(_:)),
            "page.copyURL": #selector(copyCurrentURL(_:))
        ][id] {
            return little.tryToPerform(action, with: nil)
        }
        switch id {
        case "tab.new":
            // A blank tab keeps its existing toggle behavior; a page stays visible under the new-tab bar.
            if newTabOverrideURL == nil, let activeTab = tabManager.activeTab, activeTab.url == nil, activeTab.kind == .web {
                bridgeRouter.send(event: "toggleNewTab")
            } else {
                newTab(nil)
            }
        case "space.newPrivate": newPrivateSpace(nil)
        case "tab.close": closeCurrentTab(nil)
        case "window.close": window?.performClose(nil)
        case "location.open": openLocation(nil)
        case "devtools.inspector": showWebInspector(nil)
        case "devtools.responsiveDesign": toggleResponsiveDesignMode(nil)
        case "page.reload": reloadCurrentPage(nil)
        case "page.reloadFromOrigin": reloadCurrentPageFromOrigin(nil)
        case "history.back": goBackInHistory(nil)
        case "history.forward": goForwardInHistory(nil)
        case "tab.reopenClosed": _ = restoreClosedTabStateFirst()
        case "sidebar.toggle": toggleSidebar()
        case "toolbar.toggle": toggleToolbar()
        case "tabs.positionLeft": setTabPosition(.left)
        case "tabs.positionRight": setTabPosition(.right)
        case "tabs.positionTop": setTabPosition(.top)
        case "tabs.positionBottom": setTabPosition(.bottom)
        case "page.copyURL": copyCurrentURL(nil)
        // The menu item carries only the first combo, so Chrome's ⇧⌘V is sent from here.
        case "edit.pasteMatchStyle":
            return (event.window ?? window)?.firstResponder?.tryToPerform(#selector(NSTextView.pasteAsPlainText(_:)), with: nil) ?? false
        case "tab.mute": toggleMuteCurrentTab(nil)
        case "zoom.in": zoomInCurrentPage(nil)
        case "zoom.out": zoomOutCurrentPage(nil)
        case "zoom.reset": resetCurrentPageZoom(nil)
        case "terminal.newTab": createTerminalTab()
        case "agents.ask": askAgent(nil)
        case "tab.next", "tab.previous": switchToAdjacentTab(forward: id == "tab.next")
        case "tab.recentNext", "tab.recentPrevious": openTabSwitcher(holding: event.modifierFlags, backwards: id == "tab.recentPrevious")
        case "find.show": presentFindBar()
        case "find.next": findNextMatch(nil)
        case "find.previous": findPreviousMatch(nil)
        case "page.print": printCurrentPage(nil)
        case "page.save": savePageAs(nil)
        case "page.viewSource": viewPageSource(nil)
        case "app.settings": openSettings(nil)
        // The Spaces menu is rebuilt on open, so it never answers a key: every item of it is matched here.
        case "space.next", "space.previous": switchToAdjacentSpace(forward: id == "space.next")
        case "space.new": newSpace(nil)
        case "space.edit": editCurrentSpace(nil)
        default:
            if id.hasPrefix("tab.select"), let ordinal = Int(id.dropFirst(10)) {
                selectTab(ordinal: ordinal)
            } else if id.hasPrefix("space.select"), let ordinal = Int(id.dropFirst(12)) {
                switchToSpace(ordinal: ordinal)
            } else if let item = KeyboardShortcuts.menuItem(id, missedBy: event), let action = item.action {
                unsafe item.menu?.update()
                return item.isEnabled && NSApp.sendAction(action, to: item.target, from: item)
            } else {
                return false
            }
        }
        return true
    }

    /// Settings records the shortcut `id`: Escape cancels, Delete unbinds, and keys another action
    /// holds go back to Settings to confirm.
    private func recordShortcut(_ event: NSEvent, for id: String) {
        let bare = event.modifierFlags.isDisjoint(with: [.command, .option, .control, .shift])
        if bare, event.keyCode == 53 {
            recordingShortcutId = nil
        } else if bare, event.keyCode == 51 || event.keyCode == 117 {
            recordingShortcutId = nil
            KeyboardShortcuts.set(id, to: [], store: context.settingsStore)
        } else if let combo = KeyboardShortcuts.combo(for: event) {
            recordingShortcutId = nil
            if let owner = KeyboardShortcuts.owner(of: combo), owner.id != id {
                bridgeRouter.send(event: "shortcutConflict", data: [
                    "id": id, "combo": combo, "keys": KeyboardShortcuts.display(combo), "owner": owner.title
                ])
                return
            }
            KeyboardShortcuts.set(id, to: [combo], store: context.settingsStore)
        } else {
            // Typing keys never bind: one needs ⌘, ⌃ or ⌥, unless it is a function key.
            NSSound.beep()
            return
        }
        bridgeRouter.send(event: "shortcutsLoaded", data: KeyboardShortcuts.bridgePayload)
    }

    @discardableResult
    func routeUnhandledGlobalEvent(_ event: NSEvent) -> Bool {
        guard let window else { return false }
        guard event.windowNumber == 0 || event.windowNumber == window.windowNumber else { return false }
        // Only forward to content when focus is nowhere (the window itself or nil). Any focused view
        // keeps its own keys, such as a WKWebExtension popup web view, which would type them twice.
        let responder = window.firstResponder
        guard responder == nil || responder === window else { return false }
        return chromeInput.routeUnhandledGlobalEvent(event)
    }

    /// A key a web view sends back unhandled ends here, past the window. AppKit beeps for it, which no browser does:
    /// a page that blurs its field on Enter leaves WebKit no editor for the newline, and every search would beep.
    override func noResponder(for eventSelector: Selector) {
        if eventSelector == #selector(NSResponder.keyDown(with:)), window?.firstResponder is WKWebView { return }
        super.noResponder(for: eventSelector)
    }

    func switchToAdjacentTab(forward: Bool) {
        let tabs = tabManager.currentTabs
        guard tabs.count > 1, let activeId = tabManager.activeOpenTabId,
              let idx = tabs.firstIndex(where: { $0.id == activeId }) else { return }
        let next = forward ? (idx + 1) % tabs.count : (idx - 1 + tabs.count) % tabs.count
        activateTabStateFirst(id: tabs[next].id)
    }

    /// Selects the Nth open tab in the active space (1-based). `9` always selects the last tab;
    /// `1` to `8` are no-ops when fewer tabs are open.
    func selectTab(ordinal: Int) {
        let openTabs = tabManager.currentTabs.filter { !$0.isClosed }
        guard !openTabs.isEmpty else { return }
        let index = ordinal == 9 ? openTabs.count - 1 : ordinal - 1
        guard index >= 0, index < openTabs.count else { return }
        activateTabStateFirst(id: openTabs[index].id)
    }
}

extension MainWindowController: NSUserInterfaceValidations {
    func validateUserInterfaceItem(_ item: NSValidatedUserInterfaceItem) -> Bool {
        let action = item.action
        if isShowingWhatsNew && action != #selector(showWhatsNew(_:)) { return false }

        if action == #selector(closeCurrentTab(_:)) { return tabManager.activeTab != nil || pageShellOpen }
        if action == #selector(openPageAsTab(_:)) { return pagePopups.values.contains { unsafe $0.peekView?.superview != nil } }
        let stitchView = focusedEngineTab == nil ? tabManager.activeStitchView : nil
        if action == #selector(goBackInHistory(_:)) { return focusedEngineTab?.canGoBack ?? stitchView?.canGoBack == true }
        if action == #selector(goForwardInHistory(_:)) { return focusedEngineTab?.wkWebView.canGoForward ?? stitchView?.canGoForward == true }
        if action == #selector(stopLoadingCurrentPage(_:)) { return focusedEngineTab?.isLoading ?? stitchView?.isLoading == true }
        if action == #selector(showNextTab(_:)) || action == #selector(showPreviousTab(_:)) { return tabManager.currentTabs.count > 1 }
        if action == #selector(togglePerfRecording(_:)) {
            (item as? NSMenuItem)?.title = PerfRecorder.isRecording ? "Stop Performance Recording".localized : "Record Performance Session".localized
            return true
        }
        if action == #selector(toggleSidebarVisibility(_:)) {
            (item as? NSMenuItem)?.title = sidebarVisible ? "Hide Sidebar".localized : "Show Sidebar".localized
            return !sidebarCollapseLocked
        }
        if action == #selector(toggleToolbarVisibility(_:)) {
            (item as? NSMenuItem)?.title = toolbarVisible ? "Hide Toolbar".localized : "Show Toolbar".localized
            return tabLayout.canHideToolbar
        }
        if action == #selector(toggleMuteCurrentTab(_:)), let call = shownCallTab {
            let muted = call.isMicrophoneMuted || context.browserState.liveEngine(forTab: call.id)?.callControls.microphoneActive == false
            (item as? NSMenuItem)?.title = muted ? "Unmute Microphone".localized : "Mute Microphone".localized
            (item as? NSMenuItem)?.image = (muted ? MenuIcon.unmute : .mute).image
            return true
        }
        if action == #selector(toggleMuteCurrentTab(_:)) {
            let muted = tabManager.activeTab?.isMuted == true
            (item as? NSMenuItem)?.title = muted ? "Unmute Tab".localized : "Mute Tab".localized
            (item as? NSMenuItem)?.image = (muted ? MenuIcon.unmute : .mute).image
            return tabManager.activeTab != nil
        }
        if action == #selector(copyCurrentURL(_:)) || action == #selector(copyCurrentURLAsMarkdown(_:)) { return focusedPageURL != nil }
        if action == #selector(duplicateCurrentTab(_:)) { return tabManager.visibleActiveTab?.url != nil }
        if action == #selector(closeOtherTabs(_:)) { return tabManager.currentTabs.count > 1 }
        if action == #selector(restoreClosedTab(_:)) { return !reopenableClosedEntries(limit: 1).isEmpty }
        if action == #selector(showNextSpace(_:)) || action == #selector(showPreviousSpace(_:)) { return switchableSpaces.count > 1 }
        if action == #selector(pinCurrentTab(_:)) {
            let pinned = tabManager.activeTab?.isPinned == true
            (item as? NSMenuItem)?.title = pinned ? "Unpin Tab".localized : "Pin Tab".localized
            (item as? NSMenuItem)?.image = (pinned ? MenuIcon.unpin : .pin).image
            return tabManager.activeTab != nil
        }
        if action == #selector(bookmarkCurrentTab(_:)) {
            (item as? NSMenuItem)?.state = tabManager.activeTab?.isBookmarked == true ? .on : .off
            return tabManager.activeTab != nil
        }
        if action == #selector(moveCurrentTabToNewWindow(_:)) { return context.settingsStore?.singleWindow == false && tabManager.activeOpenTabId != nil }
        if action == #selector(keepCurrentTabAwakeUntilDone(_:)) {
            guard let tab = tabManager.activeTab, tab.kind == .terminal else { return false }
            return tabManager.terminalHost.isBusy(tab.id) && context.settingsStore?.get("terminalPreventSleep") != "false"
        }
        if action == #selector(takeViewportScreenshot(_:)) || action == #selector(takeFullPageScreenshot(_:))
            || action == #selector(startRegionSelection(_:)) {
            return focusedEngineTab != nil
        }
        if action == #selector(reloadCurrentPageFromOrigin(_:)) { return focusedEngineTab !== tabManager.activeEngineTab || tabManager.activeTab?.url != nil }
        if action == #selector(findNextMatch(_:)) || action == #selector(findPreviousMatch(_:)) {
            return activeTerminalView != nil || tabManager.activeTab?.agentId != nil || focusedEngineTab?.canFindAgain == true
                || tabManager.activeStitchView?.findQuery.isEmpty == false
        }
        // A terminal or Changes tab has no page for these.
        if action == #selector(reloadCurrentPage(_:)) { return focusedEngineTab != nil || stitchView != nil }
        if action == #selector(reportBrokenPage(_:)) { return ["http", "https"].contains(tabManager.activeTab?.url?.scheme) }
        if action == #selector(togglePictureInPicture(_:)) { return tabManager.activeEngineTab != nil }
        if action == #selector(toggleResponsiveDesignMode(_:)) {
            let on = responsiveTarget?.responsiveMode != nil
            (item as? NSMenuItem)?.title = on ? "Exit Responsive Design Mode".localized : "Enter Responsive Design Mode".localized
            (item as? NSMenuItem)?.state = on ? .on : .off
            return responsiveTarget != nil
        }
        if action == #selector(printCurrentPage(_:)) { return focusedEngineTab?.wkWebView.url != nil || stitchView?.url != nil }
        if action == #selector(toggleReader(_:)) {
            let reading = tabManager.activeOpenTabId.map(readerModeTabs.contains) == true
            (item as? NSMenuItem)?.title = reading ? "Hide Reader".localized : "Show Reader".localized
            return tabManager.activeEngineTab?.wkWebView.url != nil
        }
        if action == #selector(shareCurrentPage(_:)) || action == #selector(showQRCode(_:)) { return shareableURL() != nil }
        if action == #selector(savePageAs(_:)) { return focusedEngineTab?.wkWebView.url != nil }
        if action == #selector(translatePage(_:)) { return focusedEngineTab?.wkWebView.url != nil }
        if action == #selector(hideElement(_:)) { return hidesElements && ["http", "https"].contains(focusedEngineTab?.currentURL?.scheme) }
        if action == #selector(newSplitView(_:)) {
            return tabManager.activeTab != nil && (tabManager.activeSplit?.layout.paneIds.count ?? 0) < SplitLayout.maxPanes
        }
        if action == #selector(closeSplitView(_:)) { return tabManager.activeSplit != nil }
        if action == #selector(closeActiveSplitPane(_:)) || action == #selector(maximizeActiveSplitPane(_:)) {
            guard let id = tabManager.activeOpenTabId else { return false }
            return tabManager.activeSplit?.layout.paneIds.contains(id) ?? false
        }
        if action == #selector(moveSplitPane(_:)) {
            guard let item = item as? NSMenuItem, let id = tabManager.activeOpenTabId,
                  let direction = SplitPaneDirection(rawValue: item.tag) else { return false }
            return SplitPanesController.neighborPane(of: id, in: splitPanes.sentPaneFrames, direction: direction) != nil
        }
        if action == #selector(showChanges(_:)) { return tabManager.activeTab.map { $0.kind == .terminal && !$0.gitBranch.isEmpty } ?? false }
        if action == #selector(newTerminalBeside(_:)) || action == #selector(newTerminalBelow(_:)) {
            return context.settingsStore?.terminalEnabled != false
                && (tabManager.activeSplit?.layout.paneIds.count ?? 0) < SplitLayout.maxPanes
        }
        if action == #selector(newTerminalTab(_:)) || action == #selector(showNextWaitingTerminal(_:)) {
            return context.settingsStore?.terminalEnabled != false
        }
        if action == #selector(askAgent(_:)) {
            return agentsEnabled && context.spaceManager?.space(with: tabManager.currentSpaceId)?.isPrivate == false
        }
        if action == #selector(viewPageSource(_:)) { return ["http", "https"].contains(focusedPageURL?.scheme) }

        if action == #selector(showWebInspector(_:))
            || action == #selector(inspectElement(_:))
            || action == #selector(showWebInspectorConsole(_:))
            || action == #selector(showWebInspectorResources(_:))
            || action == #selector(toggleWebInspectorPageProfiling(_:)) {
            // Chromium's DevTools on a Stitch tab, but for page profiling, which is Web Inspector's.
            if focusedEngineTab == nil, tabManager.activeStitchView?.page != nil, action != #selector(toggleWebInspectorPageProfiling(_:)) {
                (item as? NSMenuItem)?.state = .off
                return true
            }
            guard let engine = focusedEngineTab,
                  engine.supportsWebInspector else {
                if let menuItem = item as? NSMenuItem {
                    menuItem.state = .off
                }
                return false
            }

            if let menuItem = item as? NSMenuItem {
                if action == #selector(inspectElement(_:)) {
                    menuItem.state = engine.isWebInspectorElementSelectionActive ? .on : .off
                } else if action == #selector(toggleWebInspectorPageProfiling(_:)) {
                    menuItem.state = engine.isWebInspectorPageProfilingActive ? .on : .off
                } else {
                    menuItem.state = .off
                }
            }

            return true
        }

        return true
    }
}
