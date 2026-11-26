import AppKit
import Stitch

/// The chrome page's accessibility tree as AppKit elements, kept from an assistive app's first question to the chrome
/// view and updated from the engine's change lists; a window no assistive app asks about keeps nothing.
@MainActor
final class ChromeAccessibility {
    private unowned let view: ChromeView
    private let page: StitchPageRef
    private var elements: [StitchNode: ChromeAccessibilityElement] = [:]
    private(set) var root: ChromeAccessibilityElement?
    /// The node holding the page's keyboard focus.
    private var focusedNode: StitchNode = 0
    /// What each live region (status, alert, log) last said.
    private var spoken: [StitchNode: String] = [:]

    var hostView: ChromeView { view }

    init(view: ChromeView, page: StitchPageRef) {
        self.view = view
        self.page = page
    }

    /// The element of `node`, nil for a node outside the tree.
    func element(_ node: StitchNode) -> ChromeAccessibilityElement? { node == 0 ? nil : elements[node] }

    /// The focused element, or its active descendant: what the page's keyboard reaches.
    var focused: ChromeAccessibilityElement? {
        guard let element = element(focusedNode) else { return nil }
        return self.element(element.node.activeDescendant) ?? element
    }

    /// Applies the engine's changes since the last update, telling assistive apps what moved.
    func update() throws {
        let first = root == nil
        let (removed, changed) = try page.axUpdate()
        guard !removed.isEmpty || !changed.isEmpty else { return }
        let shownFocus = focused
        var notes: [(ChromeAccessibilityElement, NSAccessibility.Notification)] = []
        var structure = false
        for node in removed {
            guard let element = elements.removeValue(forKey: node) else { continue }
            if node == focusedNode { focusedNode = 0 }
            spoken[node] = nil
            unsafe NSAccessibility.post(element: element, notification: .uiElementDestroyed)
            structure = true
        }
        for handle in changed {
            guard let node = try page.axNode(handle) else { continue }
            if node.states & UInt32(STITCH_AX_FOCUSED) != 0 {
                focusedNode = handle
            } else if handle == focusedNode {
                focusedNode = 0
            }
            guard let element = elements[handle] else {
                let element = ChromeAccessibilityElement(handle, node, tree: self)
                elements[handle] = element
                if node.parent == 0 { root = element }
                structure = true
                continue
            }
            let old = element.node
            element.node = node
            guard !first else { continue }
            structure = structure || old.children != node.children || old.ignored != node.ignored || old.role != node.role
            if old.value != node.value || (old.states ^ node.states) & UInt32(STITCH_AX_CHECKED | STITCH_AX_MIXED | STITCH_AX_PRESSED) != 0 {
                notes.append((element, .valueChanged))
            }
            if old.name != node.name { notes.append((element, .titleChanged)) }
            if old.selection != node.selection { notes.append((element, .selectedTextChanged)) }
            if (old.states ^ node.states) & UInt32(STITCH_AX_SELECTED) != 0, let parent = element.accessibilityParent() as? ChromeAccessibilityElement {
                notes.append((parent, .selectedChildrenChanged))
            }
            if (old.states ^ node.states) & UInt32(STITCH_AX_EXPANDED) != 0 {
                notes.append((element, node.states & UInt32(STITCH_AX_EXPANDED) != 0 ? .rowExpanded : .rowCollapsed))
            }
        }
        guard !first, let root else { return }
        if structure { unsafe NSAccessibility.post(element: root, notification: .layoutChanged) }
        for (element, notification) in notes { unsafe NSAccessibility.post(element: element, notification: notification) }
        if let focused, focused !== shownFocus { unsafe NSAccessibility.post(element: focused, notification: .focusedUIElementChanged) }
        announceLiveRegions(changed)
    }

    /// Says the new text of each status, alert or log that a change reached, as WebKit does for a live region.
    private func announceLiveRegions(_ changed: [StitchNode]) {
        var regions: [StitchNode] = []
        for handle in changed {
            var at = element(handle)
            while let element = at {
                let role = element.node.role
                if role == StitchAxRole.status || role == StitchAxRole.alert || role == StitchAxRole.log {
                    if !regions.contains(element.handle) { regions.append(element.handle) }
                    break
                }
                at = self.element(element.node.parent)
            }
        }
        for handle in regions {
            guard let region = element(handle) else { continue }
            var text = ""
            region.collectText(into: &text)
            text = text.trimmingCharacters(in: .whitespacesAndNewlines)
            guard spoken[handle] != text else { continue }
            spoken[handle] = text
            guard !text.isEmpty else { continue }
            let priority: NSAccessibilityPriorityLevel = region.node.role == StitchAxRole.alert ? .high : .medium
            unsafe NSAccessibility.post(element: view.window ?? view, notification: .announcementRequested, userInfo: [
                .announcement: text, .priority: priority.rawValue
            ])
        }
    }

    /// The node's border box in the view, in points: CSS pixels, as the page's viewport is the view's size.
    func viewRect(_ node: StitchPageRef.AxNode) -> CGRect {
        var rect = node.bounds
        var container = node.container
        // The document's own box hangs off its origin, with the viewport's scroll.
        if node.parent == 0 { return rect }
        while true {
            guard let holder = element(container) else {
                let scroll = root?.node.scroll ?? .zero
                return rect.offsetBy(dx: -scroll.x, dy: -scroll.y)
            }
            rect = rect.offsetBy(dx: holder.node.bounds.minX - holder.node.scroll.x, dy: holder.node.bounds.minY - holder.node.scroll.y)
            container = holder.node.container
        }
    }

    func screenRect(_ rect: CGRect) -> CGRect {
        guard let window = unsafe view.window else { return .zero }
        return window.convertToScreen(view.convert(rect, to: nil))
    }

    /// The deepest element under a point of the view, in points; the root when none.
    func hitTest(_ point: CGPoint) -> ChromeAccessibilityElement? {
        guard var found = root else { return nil }
        descend: while true {
            // Later children paint over earlier ones.
            for child in found.shownChildren.reversed() where viewRect(child.node).contains(point) {
                found = child
                continue descend
            }
            return found
        }
    }

    /// Performs `action` on `element`'s node and lets the page draw and report what it did.
    func perform(_ element: ChromeAccessibilityElement, _ action: StitchAxAction, value: String = "", range: NSRange = NSRange()) -> Bool {
        var done = false
        view.runAccessibilityAction { done = try page.axAction(element.handle, action, value: value, range: range) }
        return done
    }

    func stop() throws {
        if let root { unsafe NSAccessibility.post(element: root, notification: .uiElementDestroyed) }
        elements.removeAll()
        root = nil
        try page.axStop()
    }
}

/// One node of the chrome's accessibility tree. An ignored node is never handed out: its children stand in its place.
/// AppKit's overrides are nonisolated but always called on the main thread: each asserts it, so a call off it traps.
@MainActor
final class ChromeAccessibilityElement: NSAccessibilityElement {
    let handle: StitchNode
    var node: StitchPageRef.AxNode
    private unowned let tree: ChromeAccessibility

    init(_ handle: StitchNode, _ node: StitchPageRef.AxNode, tree: ChromeAccessibility) {
        self.handle = handle
        self.node = node
        self.tree = tree
        super.init()
    }

    private func has(_ state: Int32) -> Bool { node.states & UInt32(state) != 0 }

    /// The children an assistive app sees: ignored ones replaced by theirs.
    var shownChildren: [ChromeAccessibilityElement] {
        var shown: [ChromeAccessibilityElement] = []
        var stack = Array(node.children.reversed())
        while let handle = stack.popLast() {
            guard let child = tree.element(handle) else { continue }
            if child.node.ignored { stack.append(contentsOf: child.node.children.reversed()) } else { shown.append(child) }
        }
        return shown
    }

    /// Appends the text of the static text under this node.
    func collectText(into text: inout String) {
        if node.role == StitchAxRole.staticText, !node.ignored {
            text += node.name
            return
        }
        for child in node.children { tree.element(child)?.collectText(into: &text) }
    }

    /// Descendants of `role`, not through another element of the container's role.
    private func descendants(_ role: StitchAxRole) -> [ChromeAccessibilityElement] {
        var found: [ChromeAccessibilityElement] = []
        var stack = Array(node.children.reversed())
        while let handle = stack.popLast() {
            guard let child = tree.element(handle), child.node.role != node.role else { continue }
            if child.node.role == role, !child.node.ignored { found.append(child) }
            stack.append(contentsOf: child.node.children.reversed())
        }
        return found
    }

    private var isTextField: Bool {
        [StitchAxRole.textBox, StitchAxRole.searchBox, StitchAxRole.spinButton].contains(node.role)
            || node.role == StitchAxRole.comboBox && has(STITCH_AX_EDITABLE)
    }

    // MARK: Role

    nonisolated override func accessibilityRole() -> NSAccessibility.Role? { isolated(self) { e in Self.roles(e.node).role } }
    nonisolated override func accessibilitySubrole() -> NSAccessibility.Subrole? { isolated(self) { e in Self.roles(e.node).subrole } }

    /// WebKit's roles for the ARIA and HTML roles, so that VoiceOver reads the chrome as it read the WebKit one.
    private static func roles(_ node: StitchPageRef.AxNode) -> (role: NSAccessibility.Role, subrole: NSAccessibility.Subrole?) {
        let group = NSAccessibility.Role.group
        let subrole = { (name: String) in (group, NSAccessibility.Subrole(rawValue: name)) }
        switch node.role {
        case StitchAxRole.rootWebArea: return (NSAccessibility.Role(rawValue: "AXWebArea"), nil)
        case StitchAxRole.staticText: return (.staticText, nil)
        case StitchAxRole.button: return (.button, nil)
        case StitchAxRole.link: return (.link, nil)
        case StitchAxRole.textBox: return (node.states & UInt32(STITCH_AX_MULTILINE) != 0 ? .textArea : .textField, nil)
        case StitchAxRole.searchBox: return (.textField, .searchField)
        case StitchAxRole.spinButton: return (.incrementor, nil)
        case StitchAxRole.checkBox: return (.checkBox, nil)
        case StitchAxRole.switch: return (.checkBox, .switch)
        case StitchAxRole.radio: return (.radioButton, nil)
        case StitchAxRole.radioGroup: return (.radioGroup, nil)
        case StitchAxRole.comboBox: return (node.states & UInt32(STITCH_AX_EDITABLE) != 0 ? .comboBox : .popUpButton, nil)
        case StitchAxRole.listBox, StitchAxRole.list: return (.list, .contentList)
        case StitchAxRole.option: return (.staticText, nil)
        case StitchAxRole.heading: return (NSAccessibility.Role(rawValue: "AXHeading"), nil)
        case StitchAxRole.image: return (.image, nil)
        case StitchAxRole.navigation: return subrole("AXLandmarkNavigation")
        case StitchAxRole.main: return subrole("AXLandmarkMain")
        case StitchAxRole.banner: return subrole("AXLandmarkBanner")
        case StitchAxRole.contentInfo: return subrole("AXLandmarkContentInfo")
        case StitchAxRole.complementary: return subrole("AXLandmarkComplementary")
        case StitchAxRole.region: return subrole("AXLandmarkRegion")
        case StitchAxRole.search: return subrole("AXLandmarkSearch")
        case StitchAxRole.article: return subrole("AXDocumentArticle")
        case StitchAxRole.document: return subrole("AXDocument")
        case StitchAxRole.note: return subrole("AXDocumentNote")
        case StitchAxRole.math: return subrole("AXDocumentMath")
        case StitchAxRole.definition: return subrole("AXDefinition")
        case StitchAxRole.term: return subrole("AXTerm")
        case StitchAxRole.tooltip: return subrole("AXUserInterfaceTooltip")
        case StitchAxRole.toolbar: return (.toolbar, nil)
        case StitchAxRole.tabList: return (.tabGroup, nil)
        case StitchAxRole.tab: return (.radioButton, NSAccessibility.Subrole(rawValue: "AXTabButton"))
        case StitchAxRole.tabPanel: return subrole("AXTabPanel")
        case StitchAxRole.menu: return (.menu, nil)
        case StitchAxRole.menuBar: return (.menuBar, nil)
        case StitchAxRole.menuItem, StitchAxRole.menuItemCheckBox, StitchAxRole.menuItemRadio: return (.menuItem, nil)
        case StitchAxRole.separator: return (.splitter, nil)
        case StitchAxRole.dialog: return subrole("AXApplicationDialog")
        case StitchAxRole.alertDialog: return subrole("AXApplicationAlertDialog")
        case StitchAxRole.status: return subrole("AXApplicationStatus")
        case StitchAxRole.alert: return subrole("AXApplicationAlert")
        case StitchAxRole.log: return subrole("AXApplicationLog")
        case StitchAxRole.marquee: return subrole("AXApplicationMarquee")
        case StitchAxRole.timer: return subrole("AXApplicationTimer")
        case StitchAxRole.application: return subrole("AXLandmarkApplication")
        case StitchAxRole.slider: return (.slider, nil)
        case StitchAxRole.progressBar: return (.progressIndicator, nil)
        case StitchAxRole.meter: return (.levelIndicator, nil)
        case StitchAxRole.scrollBar: return (.scrollBar, nil)
        case StitchAxRole.tree, StitchAxRole.treeGrid: return (.outline, nil)
        case StitchAxRole.treeItem: return (.row, .outlineRow)
        case StitchAxRole.table, StitchAxRole.grid: return (.table, nil)
        case StitchAxRole.row: return (.row, nil)
        case StitchAxRole.cell, StitchAxRole.gridCell, StitchAxRole.columnHeader, StitchAxRole.rowHeader: return (.cell, nil)
        case StitchAxRole.disclosureTriangle: return (.disclosureTriangle, nil)
        default: return (group, nil)
        }
    }

    // MARK: Name, value, state

    nonisolated override func accessibilityLabel() -> String? { isolated(self) { e in e.node.name.isEmpty ? nil : e.node.name } }
    nonisolated override func accessibilityHelp() -> String? { isolated(self) { e in e.node.description.isEmpty ? nil : e.node.description } }
    nonisolated override func accessibilityValue() -> Any? { isolated(self) { e in e.value } }

    private var value: Any? {
        let checked = NSNumber(value: has(STITCH_AX_CHECKED) ? 1 : has(STITCH_AX_MIXED) ? 2 : 0)
        switch node.role {
        case StitchAxRole.checkBox, StitchAxRole.switch, StitchAxRole.radio: return checked
        case StitchAxRole.tab: return NSNumber(value: has(STITCH_AX_SELECTED) ? 1 : 0)
        case StitchAxRole.heading: return NSNumber(value: node.level)
        case StitchAxRole.staticText, StitchAxRole.option: return node.name
        case StitchAxRole.disclosureTriangle: return NSNumber(value: has(STITCH_AX_EXPANDED) ? 1 : 0)
        case StitchAxRole.slider, StitchAxRole.progressBar, StitchAxRole.meter, StitchAxRole.scrollBar:
            return Double(node.value).map { NSNumber(value: $0) }
        default: return isTextField || !node.value.isEmpty ? node.value : nil
        }
    }

    nonisolated override func isAccessibilityEnabled() -> Bool { isolated(self) { e in !e.has(STITCH_AX_DISABLED) } }
    nonisolated override func isAccessibilityFocused() -> Bool { isolated(self) { e in e.tree.focused === e } }
    nonisolated override func isAccessibilitySelected() -> Bool { isolated(self) { e in e.has(STITCH_AX_SELECTED) } }
    nonisolated override func isAccessibilityExpanded() -> Bool { isolated(self) { e in e.has(STITCH_AX_EXPANDED) } }
    nonisolated override func isAccessibilityRequired() -> Bool { isolated(self) { e in e.has(STITCH_AX_REQUIRED) } }
    nonisolated override func accessibilityOrientation() -> NSAccessibilityOrientation { isolated(self) { e in e.has(STITCH_AX_VERTICAL) ? .vertical : .unknown } }
    nonisolated override func accessibilityIndex() -> Int { isolated(self) { e in max(e.node.position - 1, 0) } }
    nonisolated override func accessibilityDisclosureLevel() -> Int { isolated(self) { e in max(e.node.level - 1, 0) } }
    nonisolated override func isAccessibilityDisclosed() -> Bool { isolated(self) { e in e.has(STITCH_AX_EXPANDED) } }
    nonisolated override func accessibilityLinkedUIElements() -> [Any]? { isolated(self) { e in e.node.controls.compactMap { e.tree.element($0) } } }

    // MARK: Tree and geometry

    nonisolated override func accessibilityParent() -> Any? { isolated(self) { e in e.parent } }

    private var parent: Any? {
        var at = tree.element(node.parent)
        while let element = at, element.node.ignored { at = tree.element(element.node.parent) }
        return at ?? (tree.root === self ? tree.hostView : nil)
    }

    nonisolated override func accessibilityChildren() -> [Any]? { isolated(self) { e in e.shownChildren } }
    nonisolated override func accessibilityFrame() -> NSRect { isolated(self) { e in e.tree.screenRect(e.tree.viewRect(e.node)) } }
    nonisolated override func accessibilityHitTest(_ point: NSPoint) -> Any? { self }
    nonisolated override var accessibilityFocusedUIElement: Any? { isolated(self) { e in e.tree.focused ?? e } }

    nonisolated override func accessibilityRows() -> [Any]? { isolated(self) { e in e.rows } }
    nonisolated override func accessibilitySelectedRows() -> [Any]? { isolated(self) { e in e.rows?.filter { $0.has(STITCH_AX_SELECTED) } } }

    private var rows: [ChromeAccessibilityElement]? {
        switch node.role {
        case StitchAxRole.tree, StitchAxRole.treeGrid: descendants(StitchAxRole.treeItem)
        case StitchAxRole.table, StitchAxRole.grid: descendants(StitchAxRole.row)
        default: nil
        }
    }

    // MARK: Text fields

    nonisolated override func accessibilityNumberOfCharacters() -> Int { isolated(self) { e in e.node.value.utf16.count } }
    nonisolated override func accessibilitySelectedTextRange() -> NSRange { isolated(self) { e in e.has(STITCH_AX_FOCUSED) ? e.node.selection : NSRange() } }
    nonisolated override func accessibilitySelectedText() -> String? { accessibilityString(for: accessibilitySelectedTextRange()) }
    nonisolated override func accessibilityVisibleCharacterRange() -> NSRange { isolated(self) { e in NSRange(location: 0, length: e.node.value.utf16.count) } }
    nonisolated override func accessibilityInsertionPointLineNumber() -> Int { 0 }
    nonisolated override func accessibilityLine(for index: Int) -> Int { 0 }
    nonisolated override func accessibilityRange(forLine line: Int) -> NSRange { accessibilityVisibleCharacterRange() }

    nonisolated override func accessibilityString(for range: NSRange) -> String? {
        isolated(self) { e in
            let text = e.node.value as NSString
            guard range.location >= 0, NSMaxRange(range) <= text.length else { return nil }
            return text.substring(with: range)
        }
    }

    nonisolated override func setAccessibilityValue(_ value: Any?) {
        guard let text = value as? String else { return }
        isolated(self) { e in
            if e.isTextField { _ = e.tree.perform(e, StitchAxAction.setValue, value: text) }
        }
    }

    nonisolated override func setAccessibilitySelectedTextRange(_ range: NSRange) {
        isolated(self) { e in _ = e.tree.perform(e, StitchAxAction.setSelection, range: range) }
    }

    // MARK: Actions

    nonisolated override func setAccessibilityFocused(_ focused: Bool) {
        isolated(self) { e in
            if focused { _ = e.tree.perform(e, StitchAxAction.focus) }
        }
    }

    nonisolated override func setAccessibilityExpanded(_ expanded: Bool) {
        isolated(self) { e in _ = e.tree.perform(e, expanded ? StitchAxAction.expand : StitchAxAction.collapse) }
    }

    nonisolated override func accessibilityPerformPress() -> Bool { isolated(self) { e in e.tree.perform(e, StitchAxAction.press) } }
    nonisolated override func accessibilityPerformIncrement() -> Bool { isolated(self) { e in e.tree.perform(e, StitchAxAction.increment) } }
    nonisolated override func accessibilityPerformDecrement() -> Bool { isolated(self) { e in e.tree.perform(e, StitchAxAction.decrement) } }

    /// The actions and settable attributes the node takes, and nothing else: VoiceOver offers what this allows.
    nonisolated override func isAccessibilitySelectorAllowed(_ selector: Selector) -> Bool {
        let allowed: Bool? = isolated(self) { e in
            switch selector {
            case #selector(accessibilityPerformPress): e.pressable
            case #selector(accessibilityPerformIncrement), #selector(accessibilityPerformDecrement):
                e.node.role == StitchAxRole.slider || e.node.role == StitchAxRole.spinButton
            case #selector(setAccessibilityFocused(_:)): e.has(STITCH_AX_FOCUSABLE)
            case #selector(setAccessibilityValue(_:)): e.isTextField && e.has(STITCH_AX_EDITABLE)
            case #selector(setAccessibilitySelectedTextRange(_:)): e.isTextField
            case #selector(setAccessibilityExpanded(_:)): e.has(STITCH_AX_EXPANDED) || e.has(STITCH_AX_COLLAPSED)
            default: nil
            }
        }
        return allowed ?? super.isAccessibilitySelectorAllowed(selector)
    }

    private var pressable: Bool {
        guard !has(STITCH_AX_DISABLED) else { return false }
        return has(STITCH_AX_FOCUSABLE) || [
            StitchAxRole.button, StitchAxRole.link, StitchAxRole.checkBox, StitchAxRole.switch, StitchAxRole.radio,
            StitchAxRole.tab, StitchAxRole.menuItem, StitchAxRole.menuItemCheckBox, StitchAxRole.menuItemRadio,
            StitchAxRole.option, StitchAxRole.treeItem, StitchAxRole.comboBox, StitchAxRole.disclosureTriangle
        ].contains(node.role)
    }
}

/// AppKit calls its accessibility overrides, nonisolated, on the main thread: each runs `body` isolated there and traps
/// off it. NSAccessibilityElement is not Sendable, so the receiver and the result cross the closure unchecked.
nonisolated func isolated<Receiver, T>(_ receiver: Receiver, _ body: @MainActor (Receiver) -> T) -> T {
    let receiver = Unchecked(value: receiver)
    return MainActor.assumeIsolated { Unchecked(value: body(receiver.value)) }.value
}

private struct Unchecked<Value>: @unchecked Sendable { let value: Value }
