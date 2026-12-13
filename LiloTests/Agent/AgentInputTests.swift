import XCTest
@testable import Lilo

@MainActor
final class AgentInputTests: AgentToolTestCase {
    private var keyReturned = false

    private static let page = """
    <!doctype html><body style="margin:0">
    <input id="i" style="position:absolute;left:20px;top:20px;width:200px;height:30px">
    <button id="b" style="position:absolute;left:20px;top:80px;width:200px;height:60px">B</button>
    <script>
    window.clicks = 0; window.keys = [];
    document.getElementById('b').addEventListener('click', () => clicks++);
    document.addEventListener('keydown', e => keys.push(e.key + ':' + (e.metaKey ? 'M' : '') + (e.shiftKey ? 'S' : '')));
    </script></body>
    """

    private func clickField(_ tab: Int) async {
        _ = await client.callTool("computer", ["tabId": tab, "action": "left_click", "coordinate": [120, 35]])
    }

    private func key(_ chord: String, tab: Int) async {
        _ = await client.callTool("computer", ["tabId": tab, "action": "key", "text": chord])
    }

    func testAgentTypingFillsTheFocusedInputAndNeverMovesUserFocus() async throws {
        let tab = try await agentTab(showing: Self.page)
        let nsWindow = try XCTUnwrap(window.window)
        let field = NSTextField(frame: NSRect(x: 0, y: 0, width: 200, height: 24))
        try XCTUnwrap(nsWindow.contentView).addSubview(field)
        XCTAssertTrue(nsWindow.makeFirstResponder(field))
        let userFocusIntact = { ((nsWindow.firstResponder as? NSTextView)?.delegate as AnyObject?) === field }

        await clickField(tab)
        _ = await client.callTool("computer", ["tabId": tab, "action": "type", "text": "abc"])
        await key("ArrowLeft", tab: tab)

        let value = try await js("i.value", tab: tab) as? String
        XCTAssertEqual(value, "abc")
        XCTAssertTrue(userFocusIntact(), "the user's field keeps the keyboard")
    }

    func testKeyChordsReachPage() async throws {
        let tab = try await agentTab(showing: Self.page)
        await clickField(tab)

        await key("shift+a ArrowLeft cmd+a", tab: tab)
        await pollUntil { (try? await self.js("keys.length", tab: tab) as? Int) == 3 }

        let keys = try await js("keys", tab: tab) as? [String]
        XCTAssertEqual(keys, ["A:S", "ArrowLeft:", "a:M"])
    }

    /// Registered before any other listener, so no one hears the keyup.
    private static let swallowedKeyUp = "addEventListener('keyup', e => e.stopImmediatePropagation(), true)"

    /// Presses cmd+a and reports whether it returned within `seconds`.
    private func selectAllReturns(tab: Int, within seconds: TimeInterval) async -> Bool {
        keyReturned = false
        // Not awaited: a stalled press must fail the test, not hang it.
        Task { await key("cmd+a", tab: tab); keyReturned = true }
        return await pollUntil(timeout: seconds) { self.keyReturned }
    }

    func testSelectAllLeftToAPageThatHandlesItAndSwallowsTheKeyUp() async throws {
        let tab = try await agentTab(showing: Self.page)
        _ = try await js("i.value = 'hello'; addEventListener('keydown', e => { if (e.metaKey && e.key === 'a') e.preventDefault() }); " + Self.swallowedKeyUp, tab: tab)
        await clickField(tab)

        let returned = await selectAllReturns(tab: tab, within: 5)

        XCTAssertTrue(returned, "a swallowed keyup must not hold the call")
        let selected = try await js("i.selectionEnd - i.selectionStart", tab: tab) as? Int
        XCTAssertEqual(selected, 0, "the page's own shortcut wins over the menu's")
    }

    func testSelectAllRunsOnAPageThatLeavesItButSwallowsTheKeyUp() async throws {
        let tab = try await agentTab(showing: Self.page)
        _ = try await js("i.value = 'hello'; " + Self.swallowedKeyUp, tab: tab)
        await clickField(tab)

        let returned = await selectAllReturns(tab: tab, within: 5)

        XCTAssertTrue(returned, "a swallowed keyup must not hold the call")
        let selected = try await js("i.selectionEnd - i.selectionStart", tab: tab) as? Int
        XCTAssertEqual(selected, 5)
    }

    func testAnAgentShortcutThePageLeavesNeverRunsAMenuItem() async throws {
        final class Probe: NSObject {
            var fired = 0
            @objc func fire(_ sender: Any?) { fired += 1 }
        }
        let tab = try await agentTab(showing: Self.page)
        let probe = Probe()
        let item = NSMenuItem(title: "Probe", action: #selector(Probe.fire(_:)), keyEquivalent: "t")
        item.target = probe
        let top = NSMenuItem(title: "Probe", action: nil, keyEquivalent: "")
        top.submenu = NSMenu(title: "Probe")
        top.submenu?.addItem(item)
        let saved = NSApp.mainMenu
        defer { NSApp.mainMenu = saved }
        NSApp.mainMenu = NSMenu(title: "")
        NSApp.mainMenu?.addItem(top)
        await clickField(tab)

        await key("cmd+t", tab: tab)
        await pollUntil { (try? await self.js("keys.includes('t:M')", tab: tab) as? Bool) == true }
        // A round trip to the page after the key: an unhandled key down would be back in the app by then.
        _ = try await js("0", tab: tab)

        XCTAssertEqual(probe.fired, 0)
    }

    func testSelectAllRunsInAFocusedFrame() async throws {
        let tab = try await agentTab(showing: Self.page)
        _ = try await js("""
            const frame = document.createElement('iframe')
            frame.srcdoc = '<input id="f" value="hello">'
            frame.style = 'position:absolute;left:300px;top:20px'
            document.body.append(frame)
            """, tab: tab)
        await pollUntil { (try? await self.js("!!document.querySelector('iframe').contentDocument?.getElementById('f')", tab: tab) as? Bool) == true }
        _ = try await js("document.querySelector('iframe').contentDocument.getElementById('f').focus()", tab: tab)

        await key("cmd+a", tab: tab)

        let selected = try await js(
            "(f => f.selectionEnd - f.selectionStart)(document.querySelector('iframe').contentDocument.getElementById('f'))", tab: tab
        ) as? Int
        XCTAssertEqual(selected, 5)
    }

    /// A letter the agent sends comes from the key typing it on the Mac's layout, as a real press: KeyQ for A on AZERTY.
    func testKeysTypeTheirOwnCharacterOnTheCurrentLayout() throws {
        // A layout of another script (Cyrillic) types no Latin letter: those keep their ANSI key.
        for character in "abcdefghijklmnopqrstuvwxyz".map(String.init) where KeyboardShortcuts.keyStroke(character) != nil {
            let event = try XCTUnwrap(NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: 0, context: nil,
                characters: character, charactersIgnoringModifiers: character, isARepeat: false, keyCode: AgentInput.keyCode(character)
            ))
            XCTAssertEqual(event.characters(byApplyingModifiers: []), character)
        }
        // A digit never comes from the keypad, which AZERTY types digits on unshifted: its number-row key takes Shift there.
        let keypad: Set<UInt16> = [65, 67, 69, 71, 75, 76, 78, 81, 82, 83, 84, 85, 86, 87, 88, 89, 91, 92]
        XCTAssertTrue(Set((0...9).map { AgentInput.keyCode(String($0)) }).isDisjoint(with: keypad))
    }
}
