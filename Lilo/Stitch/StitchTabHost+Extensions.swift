import AppKit
import StitchC
import WebKit

/// The extension calls of Stitch tabs that need Lilo's interface, answered by the tab, window and extension commands the
/// WebKit path uses, and the tab state those extensions see.
extension StitchTabHost {
    /// Answers the session's asks with `registry`'s extensions, and gives its pages their tab state.
    func serveExtensions(of registry: ProfileExtensionRegistry, in session: StitchSessionRef) {
        session.extensionRegistry = registry
        session.onExtensionAsk = { [weak self, weak registry] session, ask in
            guard let self, let registry else { return ask.isNotice ? () : session.failExtensionAsk(ask.request, "The browser is closing") }
            if ask.isNotice { noteExtensionChange(ask, in: session, registry: registry) } else { answer(ask, in: session, registry: registry) }
        }
        session.syncExtensionTabs = { [weak self, weak registry] session in
            guard let self, let registry else { return }
            syncExtensionTabs(of: session, registry: registry)
        }
    }

    /// The tabs' order, activation or windows changed: each session with extensions takes their state at the end of the turn.
    func extensionTabsChanged() {
        for session in StitchSessionRef.live where session.hasExtensions { session.extensionTabsChanged() }
    }

    /// The Stitch view whose page is the session's tab `id`.
    func view(extensionTab id: Int32, in session: StitchSessionRef) -> StitchTabView? {
        views.values.first { $0.session === session && $0.page?.extensionTabId == id }
    }

    // MARK: Tab state

    private func adapter(of tabId: UUID, registry: ProfileExtensionRegistry) -> TabExtensionAdapter? {
        registry.delegate.windows?.window(forTab: tabId)?.tabManager.tabAdapter(for: tabId)
    }

    /// The id the session's extensions know a space's window by, from 1, for as long as Lilo runs; -1 (Chrome's
    /// WINDOW_ID_NONE) for a window of no space.
    private func extensionWindowId(_ window: WindowExtensionAdapter) -> Int32 {
        guard let spaceId = window.spaceId else { return -1 }
        if let id = extensionWindowIds[spaceId] { return id }
        let id = Int32(extensionWindowIds.count + 1)
        extensionWindowIds[spaceId] = id
        return id
    }

    private func syncExtensionTabs(of session: StitchSessionRef, registry: ProfileExtensionRegistry) {
        let focused = registry.delegate.windowAdapter
        for view in views.values where view.session === session {
            guard let page = view.page, let adapter = adapter(of: view.id, registry: registry),
                  let window = adapter.extensionWindow as? WindowExtensionAdapter else { continue }
            let tab = adapter.tabManager?.tab(for: view.id)
            let index = window.index(of: adapter)
            var flags: UInt32 = 0
            if window.activeTab === adapter { flags |= UInt32(STITCH_EXTENSION_TAB_ACTIVE) | UInt32(STITCH_EXTENSION_TAB_HIGHLIGHTED) }
            if tab?.isPinned == true { flags |= UInt32(STITCH_EXTENSION_TAB_PINNED) }
            if tab?.isAudioPlaying == true { flags |= UInt32(STITCH_EXTENSION_TAB_AUDIBLE) }
            if tab?.isMuted == true { flags |= UInt32(STITCH_EXTENSION_TAB_MUTED) }
            if window.isPrivateWindow { flags |= UInt32(STITCH_EXTENSION_TAB_INCOGNITO) }
            if window === focused { flags |= UInt32(STITCH_EXTENSION_TAB_FOCUSED_WINDOW) }
            let opener = adapter.parent.flatMap { views[$0.tabId]?.page?.extensionTabId } ?? -1
            let state = (window: extensionWindowId(window), index: Int32(index == NSNotFound ? 0 : index), opener: opener, flags: flags)
            guard view.extensionTab.map({ $0 != state }) ?? true else { continue }
            do {
                try page.setExtensionTab(StitchExtensionTab(
                    window: state.window, index: state.index, opener: state.opener, group: -1, flags: state.flags
                ))
                view.extensionTab = state
            } catch {
                Self.logger.error("stitch extension tab: \(String(describing: error), privacy: .public)")
            }
        }
    }

    // MARK: Asks

    private func answer(_ ask: StitchSessionRef.ExtensionAsk, in session: StitchSessionRef, registry: ProfileExtensionRegistry) {
        let token = ask.request
        let fail = { (message: String) in session.failExtensionAsk(token, message) }
        let done = { (error: Error?) in if let error { fail(error.localizedDescription) } else { session.answerExtensionAsk(token, nil) } }
        guard let context = registry.context(for: ask.extensionId) else { return fail("The extension is not loaded") }
        let delegate = registry.delegate
        let caller = ask.tab >= 0 ? view(extensionTab: ask.tab, in: session) : nil
        /// A tab argument: the session's tab id, or the caller's tab, else the focused window's active one, when absent.
        func tab(_ value: Any?) -> TabExtensionAdapter? {
            if let id = (value as? NSNumber)?.int32Value {
                return view(extensionTab: id, in: session).flatMap { adapter(of: $0.id, registry: registry) }
            }
            return caller.flatMap { adapter(of: $0.id, registry: registry) } ?? delegate.windowAdapter?.activeTab
        }
        let first = ask.args.first, second = ask.args.count > 1 ? ask.args[1] : nil
        switch ask.name {
        case "tabs.create", "tabs.duplicate":
            let properties = ask.name == "tabs.create" ? first as? [String: Any] ?? [:] : [:]
            let source = ask.name == "tabs.duplicate" ? tab(first) : properties["openerTabId"].flatMap(tab)
            if ask.name == "tabs.duplicate", source == nil { return fail("No tab with id: \(first ?? "none").") }
            let url = ask.name == "tabs.duplicate" ? source?.extensionURL : (properties["url"] as? String).flatMap(URL.init(string:))
            let space = (caller.flatMap { adapter(of: $0.id, registry: registry) }?.extensionWindow as? WindowExtensionAdapter)
                ?? delegate.windowAdapter ?? registry.extensionWindows(for: context).first
            guard let space, let (window, created) = delegate.openTab(
                url: url, activate: properties["active"] as? Bool ?? true, in: space, for: context, opener: source?.tabId,
                index: properties["index"] as? Int
            ) else { return fail("No window to open the tab in") }
            if properties["pinned"] as? Bool == true, let spaceId = space.spaceId {
                _ = try? window.applyBrowserCommand(.setPinned(spaceId: spaceId, tabId: created.id, isPinned: true))
            }
            answerTab(created.id, token: token, in: session)
        case "tabs.update":
            let properties = (first as? [String: Any]) ?? (second as? [String: Any]) ?? [:]
            guard let target = tab(first is [String: Any] ? nil : first) else { return fail("No tab with id: \(first ?? "none").") }
            let ignore = { (_: Error?) in }
            if let url = (properties["url"] as? String).flatMap(URL.init(string:)) { target.loadURL(url, for: context, completionHandler: ignore) }
            if let pinned = properties["pinned"] as? Bool { target.setPinned(pinned, for: context, completionHandler: ignore) }
            if let muted = properties["muted"] as? Bool { target.setMuted(muted, for: context, completionHandler: ignore) }
            if properties["active"] as? Bool == true || properties["highlighted"] as? Bool == true {
                target.activate(for: context, completionHandler: ignore)
            }
            answerTab(target.tabId, token: token, in: session)
        case "tabs.remove":
            let ids = first as? [Any] ?? [first as Any]
            let targets = ids.map(tab)
            guard !targets.contains(where: { $0 == nil }) else { return fail("No tab with id: \(ids.map { "\($0)" }.joined(separator: ", ")).") }
            for target in targets.compactMap({ $0 }) { target.close(for: context) { _ in } }
            session.answerExtensionAsk(token, nil)
        case "tabs.reload", "tabs.goBack", "tabs.goForward":
            guard let target = tab(first is [String: Any] ? nil : first), let view = views[target.tabId] else {
                return fail("No tab with id: \(first ?? "none").")
            }
            switch ask.name {
            case "tabs.goBack": view.goBack()
            case "tabs.goForward": view.goForward()
            default: view.reload()
            }
            session.answerExtensionAsk(token, nil)
        case "windows.get", "windows.getCurrent", "windows.getLastFocused":
            let window = ask.name == "windows.get" ? extensionWindow(first, context: context, registry: registry)
                : ask.name == "windows.getCurrent" ? (caller.flatMap { adapter(of: $0.id, registry: registry)?.extensionWindow as? WindowExtensionAdapter } ?? delegate.windowAdapter)
                : delegate.windowAdapter
            guard let window else { return fail("No window with id: \(first ?? "current").") }
            session.answerExtensionAsk(token, windowObject(window, context: context, session: session))
        case "windows.getAll":
            session.answerExtensionAsk(token, registry.extensionWindows(for: context).map { windowObject($0, context: context, session: session) })
        case "windows.update":
            guard let window = extensionWindow(first, context: context, registry: registry) else { return fail("No window with id: \(first ?? "none").") }
            let properties = second as? [String: Any] ?? [:]
            if let state = properties["state"] as? String {
                let states: [String: WKWebExtension.WindowState] = ["normal": .normal, "minimized": .minimized, "maximized": .maximized, "fullscreen": .fullscreen]
                if let state = states[state] { window.setWindowState(state, for: context) { _ in } }
            }
            if properties["focused"] as? Bool == true { window.focus(for: context) { _ in } }
            session.answerExtensionAsk(token, windowObject(window, context: context, session: session))
        case "windows.remove":
            guard let window = extensionWindow(first, context: context, registry: registry) else { return fail("No window with id: \(first ?? "none").") }
            window.close(for: context, completionHandler: done)
        case "runtime.openOptionsPage":
            delegate.webExtensionController(registry.controller, openOptionsPageFor: context, completionHandler: done)
        case "action.openPopup":
            let target = delegate.windowAdapter?.activeTab
            guard !delegate.hasOpenActionPopover else { return fail("Another popup is already open.") }
            guard context.action(for: target)?.presentsPopup == true else { return fail("Extension does not have a popup on the active tab.") }
            context.performAction(for: target)
            session.answerExtensionAsk(token, nil)
        case "runtime.sendNativeMessage":
            guard let application = first as? String, let message = second else { return fail("Invalid native message") }
            delegate.webExtensionController(registry.controller, sendMessage: message, toApplicationWithIdentifier: application, for: context) { reply, error in
                if let error { fail(error.localizedDescription) } else { session.answerExtensionAsk(token, reply) }
            }
        case "permissions.request":
            let request = first as? [String: Any] ?? [:]
            Task { @MainActor in
                let granted = await delegate.promptForPermissions(
                    request["permissions"] as? [String] ?? [], origins: request["origins"] as? [String] ?? [], for: context
                )
                session.answerExtensionAsk(token, granted)
            }
        case let name where name.hasPrefix("notifications."):
            let method = String(name.dropFirst("notifications.".count))
            // Chrome's arguments, as the bridge names them; the result is the bridge's field of Chrome's value.
            var params = (ask.args.last as? [String: Any]) ?? [:]
            if let id = first as? String { params["notificationId"] = id }
            let field = ["create": "notificationId", "update": "wasUpdated", "clear": "wasCleared", "getPermissionLevel": "level"][method]
            Task { @MainActor in
                let (result, error) = await registry.routeGap("notifications", method, params: params, extensionId: ask.extensionId)
                if let error { return fail(error) }
                if method == "create", let id = (result as? [String: Any])?["notificationId"] as? String {
                    registry.stitchNotifications.insert("\(ask.extensionId):\(id)")
                }
                session.answerExtensionAsk(token, field.map { (result as? [String: Any])?[$0] } ?? result)
            }
        default:
            fail("\(ask.name) is not available in Stitch tabs yet")
        }
    }

    /// Answers `token` with the session's tab id of `tabId` once its page has one; a tab not on Stitch fails it, and so
    /// does one whose page goes first, as the unanswered token then does.
    private func answerTab(_ tabId: UUID, token: StitchRequest, in session: StitchSessionRef) {
        guard let view = views[tabId], view.session === session else {
            return session.failExtensionAsk(token, "The tab does not run on Stitch")
        }
        session.afterCookies { [weak view] in
            guard let page = view?.page else { return session.failExtensionAsk(token, "The tab closed") }
            page.withExtensionTabId { session.answerExtensionAsk(token, $0) }
        }
    }

    private func extensionWindow(_ id: Any?, context: WKWebExtensionContext, registry: ProfileExtensionRegistry) -> WindowExtensionAdapter? {
        let windows = registry.extensionWindows(for: context)
        // -2 is Chrome's WINDOW_ID_CURRENT.
        guard let id = (id as? NSNumber)?.int32Value, id != -2 else { return registry.delegate.windowAdapter }
        return windows.first { extensionWindowId($0) == id }
    }

    /// Chrome's Window, its tabs as the session's tab ids, which the engine turns into its own tab objects.
    private func windowObject(_ window: WindowExtensionAdapter, context: WKWebExtensionContext, session: StitchSessionRef) -> [String: Any] {
        let frame = window.frame(for: context), screen = window.screenFrame(for: context)
        let state: String = switch window.windowState(for: context) {
        case .minimized: "minimized"
        case .maximized: "maximized"
        case .fullscreen: "fullscreen"
        default: "normal"
        }
        let tabs = window.tabs(for: context).compactMap { ($0 as? TabExtensionAdapter).flatMap { views[$0.tabId] } }
            .filter { $0.session === session }.compactMap { $0.page?.extensionTabId }
        return [
            "id": extensionWindowId(window), "focused": window === session.extensionRegistry?.delegate.windowAdapter,
            "incognito": window.isPrivateWindow, "type": "normal", "state": state, "alwaysOnTop": false,
            "left": Int(frame.minX), "top": Int(screen.maxY - frame.maxY), "width": Int(frame.width), "height": Int(frame.height), "tabs": tabs
        ]
    }

    // MARK: Notices

    /// What an extension changed that Lilo shows: its toolbar action, its context menu items.
    private func noteExtensionChange(_ ask: StitchSessionRef.ExtensionAsk, in session: StitchSessionRef, registry: ProfileExtensionRegistry) {
        let first = ask.args.first as? [String: Any]
        if ask.name.hasPrefix("contextMenus.") {
            var items = session.extensionMenus[ask.extensionId] ?? []
            switch ask.name {
            case "contextMenus.create":
                if let first { items.append(first) }
            case "contextMenus.update":
                let id = ask.args.first.map { "\($0)" }
                if let index = items.firstIndex(where: { $0["id"].map { "\($0)" } == id }), let changes = ask.args.last as? [String: Any] {
                    items[index].merge(changes) { $1 }
                }
            case "contextMenus.remove":
                let id = ask.args.first.map { "\($0)" }
                var removed: Set<String> = id.map { [$0] } ?? []
                // A removed item takes its children with it.
                while let child = items.first(where: { item in item["parentId"].map { removed.contains("\($0)") } == true && !removed.contains(item["id"].map { "\($0)" } ?? "") }) {
                    removed.insert(child["id"].map { "\($0)" } ?? "")
                }
                items.removeAll { removed.contains($0["id"].map { "\($0)" } ?? "") }
            default:
                items = []
            }
            session.extensionMenus[ask.extensionId] = items.isEmpty ? nil : items
            return
        }
        // action.setBadgeText({text, tabId}) and the like; enable and disable take the tab id alone.
        let tabValue = first?["tabId"] ?? (ask.args.first is NSNumber ? ask.args.first : nil)
        let tabId = (tabValue as? NSNumber).flatMap { view(extensionTab: $0.int32Value, in: session)?.id }
        if tabValue != nil, tabId == nil { return }
        var fields: [String: Any] = [:]
        switch ask.name {
        case "action.setBadgeText": fields["badgeText"] = first?["text"] as? String ?? ""
        case "action.setTitle": fields["actionLabel"] = first?["title"] as? String ?? ""
        case "action.setPopup": fields["hasPopup"] = !(first?["popup"] as? String ?? "").isEmpty
        case "action.enable": fields["actionEnabled"] = true
        case "action.disable": fields["actionEnabled"] = false
        case "action.setBadgeBackgroundColor":
            fields["badgeColor"] = Self.cssColor(first?["color"])
        case "action.setIcon":
            guard let icon = Self.iconDataURL(first?["path"], extensionId: ask.extensionId, registry: registry) else { return }
            fields["iconDataURL"] = icon
        default: return
        }
        registry.updateStitchAction(for: ask.extensionId, tab: tabId, fields)
    }

    /// A badge color as Chrome takes it: a CSS string, or [r, g, b, a] from 0 to 255.
    private static func cssColor(_ value: Any?) -> String {
        if let text = value as? String { return text }
        guard let rgba = value as? [NSNumber], rgba.count == 4 else { return "" }
        return "rgba(\(rgba[0]), \(rgba[1]), \(rgba[2]), \(rgba[3].doubleValue / 255))"
    }

    /// An icon path, or paths by size, of the extension's folder as a data URL, the size nearest 32 px.
    private static func iconDataURL(_ path: Any?, extensionId: String, registry: ProfileExtensionRegistry) -> String? {
        let file = (path as? String) ?? (path as? [String: String]).flatMap { paths in
            paths.compactMap { size, file in Int(size).map { ($0, file) } }.min { abs($0.0 - 32) < abs($1.0 - 32) }?.1
        }
        guard let file, let folder = registry.loadedExtensions.first(where: { $0.id == extensionId })?.sourcePath else { return nil }
        let url = URL(fileURLWithPath: folder).appendingPathComponent(file.hasPrefix("/") ? String(file.dropFirst()) : file).standardizedFileURL
        guard url.path.hasPrefix(URL(fileURLWithPath: folder).standardizedFileURL.path + "/"), let data = try? Data(contentsOf: url) else { return nil }
        return "data:image/png;base64,\(data.base64EncodedString())"
    }

    // MARK: Context menu

    /// The items the session's extensions added for a menu over `pressed`, one submenu per extension with several, as
    /// Chrome shows them; choosing one fires its extension's `contextMenus.onClicked` with the tab.
    func extensionMenuItems(for pressed: StitchHostedPage.ContextMenu, of view: StitchTabView) -> [NSMenuItem] {
        let session = view.session
        guard !session.extensionMenus.isEmpty, let registry = session.extensionRegistry, let tabId = view.page?.extensionTabId else { return [] }
        var contexts: Set<String> = ["all", "page"]
        if pressed.linkURL != nil { contexts.insert("link") }
        if !pressed.selection.isEmpty { contexts = ["all", "selection"] }
        if pressed.isEditable { contexts.insert("editable") }
        if pressed.media == UInt32(STITCH_MEDIA_IMAGE.rawValue) { contexts.insert("image") }
        var info: [String: Any] = ["editable": pressed.isEditable, "pageUrl": view.url?.absoluteString ?? ""]
        if let link = pressed.linkURL { info["linkUrl"] = link.absoluteString }
        if let source = pressed.sourceURL { info["srcUrl"] = source.absoluteString }
        if !pressed.selection.isEmpty { info["selectionText"] = pressed.selection }
        if pressed.media == UInt32(STITCH_MEDIA_IMAGE.rawValue) { info["mediaType"] = "image" }
        var result: [NSMenuItem] = []
        for (extensionId, items) in session.extensionMenus.sorted(by: { $0.key < $1.key }) {
            let shown = items.filter { item in
                item["visible"] as? Bool != false
                    && !Set(item["contexts"] as? [String] ?? ["page"]).isDisjoint(with: contexts)
            }
            func children(of parent: String?) -> [NSMenuItem] {
                shown.filter { $0["parentId"].map { "\($0)" } == parent }.map { item in
                    let id = item["id"].map { "\($0)" } ?? ""
                    if item["type"] as? String == "separator" { return NSMenuItem.separator() }
                    let title = (item["title"] as? String ?? "").replacingOccurrences(of: "%s", with: pressed.selection)
                    let menuItem = StitchExtensionMenuItem(title: title) { [weak session] in
                        var details = info
                        details["menuItemId"] = item["id"]
                        if let parent = item["parentId"] { details["parentMenuItemId"] = parent }
                        if let checked = item["checked"] as? Bool { details["wasChecked"] = checked; details["checked"] = item["type"] as? String == "radio" || !checked }
                        registry.noteUserGesture(extensionId: extensionId)
                        session?.extensionEvent(extensionId, "contextMenus.onClicked", [details, tabId])
                    }
                    menuItem.isEnabled = item["enabled"] as? Bool != false
                    if let checked = item["checked"] as? Bool { menuItem.state = checked ? .on : .off }
                    let sub = children(of: id)
                    if !sub.isEmpty {
                        menuItem.submenu = NSMenu(title: title)
                        sub.forEach { menuItem.submenu?.addItem($0) }
                    }
                    return menuItem
                }
            }
            let top = children(of: nil)
            guard !top.isEmpty else { continue }
            if top.count == 1 {
                result += top
            } else {
                let name = registry.context(for: extensionId)?.webExtension.displayShortName ?? extensionId
                let group = NSMenuItem(title: name, action: nil, keyEquivalent: "")
                group.submenu = NSMenu(title: name)
                top.forEach { group.submenu?.addItem($0) }
                result.append(group)
            }
        }
        return result
    }
}

/// A context menu item that runs its closure when chosen.
final class StitchExtensionMenuItem: NSMenuItem {
    private let run: () -> Void

    init(title: String, run: @escaping () -> Void) {
        self.run = run
        super.init(title: title, action: #selector(choose), keyEquivalent: "")
        target = self
    }

    required init(coder: NSCoder) { fatalError("not from a nib") }

    @objc private func choose() { run() }
}
