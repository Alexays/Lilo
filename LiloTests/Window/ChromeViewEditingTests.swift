import XCTest
@testable import Lilo

/// Text editing in the chrome's fields: input methods through NSTextInputClient, and the clipboard through the Edit
/// menu's commands and the page's own requests, on a private pasteboard.
@MainActor
final class ChromeViewEditingTests: XCTestCase {
    private final class KeyWindow: NSWindow { override var isKeyWindow: Bool { true } }

    /// The chrome bundle in a key window, with a text field the probe adds and focuses.
    @MainActor private struct Field {
        let window: NSWindow
        let chrome: ChromeView
        let pasteboard: NSPasteboard
        /// The field's value, selection, focus and the editing events the page saw, in order.
        let state: () async throws -> [String: Any]
        let post: ([String: Any]) throws -> Void

        /// Posts `message` and returns once the page ran it: a posted call runs at the next frame, after input sent now.
        func deliver(_ message: [String: Any]) async throws {
            try post(message)
            _ = try await state()
        }

        func log() async throws -> [String] { try await state()["log"] as? [String] ?? [] }
        func value() async throws -> String? { try await state()["value"] as? String }
    }

    private var cleanup: [() -> Void] = []

    override func tearDown() async throws {
        cleanup.reversed().forEach { $0() }
        cleanup = []
    }

    private func field() async throws -> Field {
        let window = KeyWindow(contentRect: NSRect(x: 0, y: 0, width: 600, height: 400), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let chrome = ChromeView(frame: NSRect(x: 0, y: 0, width: 600, height: 400))
        try XCTUnwrap(window.contentView).addSubview(chrome)
        let pasteboard = NSPasteboard(name: NSPasteboard.Name("lilo.tests.\(UUID().uuidString)"))
        chrome.pasteboard = pasteboard
        cleanup.append {
            chrome.close()
            window.orderOut(nil)
            pasteboard.releaseGlobally()
        }
        var mounted = false
        var states: [[String: Any]] = []
        chrome.onMessage = { json in
            guard let message = try? JSONSerialization.jsonObject(with: json) as? [String: Any] else { return }
            if message["action"] as? String == "probeState", let payload = message["payload"] as? [String: Any] { states.append(payload) }
            if (message["payload"] as? [String: Any])?["event"] as? String == "chromeMounted" { mounted = true }
        }
        let probe = """
            (() => {
              const host = window.__liloHost, receive = host.receive;
              const log = [];
              let field, accent;
              const post = (payload) => webkit.messageHandlers.lilo.postMessage({ action: "probeState", payload });
              const read = () => navigator.clipboard.readText().then((text) => log.push("read:" + text), (error) => log.push("readError:" + error.name));
              for (const type of ["compositionstart", "compositionupdate", "compositionend", "copy", "cut", "paste", "mousedown", "click", "contextmenu"]) {
                addEventListener(type, (event) => log.push(type + ":" + (event.data ?? event.button ?? "")), true);
              }
              addEventListener("keydown", (event) => { if (event.key === "w") navigator.clipboard.writeText("from a key"); }, true);
              addEventListener("paste", read, true);
              const state = () => ({
                value: field?.value ?? null, start: field?.selectionStart ?? -1, end: field?.selectionEnd ?? -1,
                focused: !!field && document.activeElement === field, log: log.slice(), accent,
              });
              host.receive = (message) => {
                switch (message?.event) {
                  case "probeField":
                    field = document.createElement("input");
                    field.style.cssText = "position: fixed; left: 20px; top: 20px; width: 200px; z-index: 2147483647";
                    document.body.append(field);
                    field.focus();
                    return post(state());
                  case "probeState": return post(state());
                  case "probeCancelKey":
                    addEventListener("keydown", (event) => { if (event.key === message.key) event.preventDefault(); }, true);
                    return post(state());
                  case "probeDropZone": {
                    const zone = document.createElement("div");
                    zone.style.cssText = "position: fixed; left: 300px; top: 200px; width: 100px; height: 50px; z-index: 2147483647";
                    for (const type of ["dragenter", "dragover"]) zone.addEventListener(type, (event) => event.preventDefault());
                    for (const type of ["dragenter", "dragleave"]) zone.addEventListener(type, (event) => log.push(type + ":" + event.dataTransfer.types.join(",")));
                    zone.addEventListener("drop", (event) => { event.preventDefault(); log.push("drop:" + event.dataTransfer.getData("text/uri-list")); });
                    document.body.append(zone);
                    return post(state());
                  }
                  case "probeTitled": {
                    const titled = document.createElement("div");
                    titled.title = "Made-up title";
                    titled.style.cssText = "position: fixed; left: 300px; top: 200px; width: 100px; height: 50px; z-index: 2147483647";
                    document.body.append(titled);
                    return post(state());
                  }
                  case "probeAccent": {
                    const swatch = document.createElement("div");
                    swatch.style.color = "AccentColor";
                    document.body.append(swatch);
                    accent = getComputedStyle(swatch).color;
                    return post(state());
                  }
                  case "probeWrite": navigator.clipboard.writeText(message.text); return post(state());
                  case "probeWriteOn":
                    addEventListener(message.type, async (event) => {
                      if (message.type === "keydown" && !(event.metaKey && event.key === "c")) return;
                      if (message.delay === 0) await Promise.resolve();
                      if (message.delay > 0) await new Promise((resolve) => setTimeout(resolve, message.delay));
                      navigator.clipboard.writeText(message.text).then(() => log.push("written:" + message.text), (error) => log.push("writeError:" + error.name));
                    }, { capture: true, once: true });
                    return post(state());
                  case "probeRead": read(); return post(state());
                  default: return receive(message);
                }
              };
            })();
            """
        try chrome.load(bootstrap: MainWindowController.buildBootstrapScript(sidebarWidth: 260, windowBackgroundColor: "", tabLayout: .default) + probe)
        window.orderFrontRegardless()
        window.makeFirstResponder(chrome)
        let booted = await pollUntil { mounted }
        XCTAssertTrue(booted, "the bundle never mounted")
        // Script reaches the clipboard only in a shown, focused page; the window server reports the window shown later.
        let shown = await pollUntil { chrome.isShown }
        XCTAssertTrue(shown)
        let deliver = { (message: [String: Any]) throws in chrome.deliver(try JSONSerialization.data(withJSONObject: message)) }
        let state = { () async throws -> [String: Any] in
            let count = states.count
            try deliver(["event": "probeState"])
            _ = await pollUntil { states.count > count }
            return try XCTUnwrap(states.last)
        }
        try deliver(["event": "probeField"])
        let focused = await pollUntil { (try? await state())?["focused"] as? Bool == true }
        XCTAssertTrue(focused, "the probe's field has no focus")
        return Field(window: window, chrome: chrome, pasteboard: pasteboard, state: state, post: deliver)
    }

    private func key(_ window: NSWindow, _ characters: String, unmodified: String, _ keyCode: UInt16) throws {
        for type in [NSEvent.EventType.keyDown, .keyUp] {
            window.sendEvent(try XCTUnwrap(NSEvent.keyEvent(
                with: type, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: window.windowNumber, context: nil, characters: characters, charactersIgnoringModifiers: unmodified,
                isARepeat: false, keyCode: keyCode
            )))
        }
    }

    /// Stands in for the input method within the key down's interpretKeyEvents: `answer` runs there, as AppKit's
    /// calls do, on the chrome views of this test.
    private func interpreting(_ answer: @escaping @MainActor (ChromeView) -> Void) throws {
        let selector = #selector(NSResponder.interpretKeyEvents(_:))
        let inherited = try XCTUnwrap(class_getInstanceMethod(ChromeView.superclass(), selector))
        let block: @convention(block) (AnyObject, NSArray) -> Void = { view, _ in
            MainActor.assumeIsolated { if let view = view as? ChromeView { answer(view) } }
        }
        let imp = imp_implementationWithBlock(block)
        if !class_addMethod(ChromeView.self, selector, imp, method_getTypeEncoding(inherited)) {
            method_setImplementation(try XCTUnwrap(class_getInstanceMethod(ChromeView.self, selector)), imp)
        }
        cleanup.append {
            if let own = class_getInstanceMethod(ChromeView.self, selector) { method_setImplementation(own, method_getImplementation(inherited)) }
        }
    }

    /// The text a key types reaches the field, though AppKit empties the string it handed once interpretation ends.
    func testTypedTextOutlivesTheInputMethodsString() async throws {
        let field = try await field()
        try interpreting { chrome in
            let typed = NSMutableString(string: "a")
            chrome.insertText(typed, replacementRange: NSRange(location: NSNotFound, length: 0))
            typed.setString("")
        }
        try key(field.window, "a", unmodified: "a", 0)
        let typed = await pollUntil { (try? await field.value()) == "a" }
        let seen = try await field.value()
        XCTAssertTrue(typed, "value \(String(describing: seen))")
    }

    /// The same for the text an input method marks within a key down: the accent shows, then commits.
    func testMarkedTextOutlivesTheInputMethodsString() async throws {
        let field = try await field()
        try interpreting { chrome in
            let marked = NSMutableAttributedString(string: "\u{B4}")
            chrome.setMarkedText(marked, selectedRange: NSRange(location: 1, length: 0), replacementRange: NSRange(location: NSNotFound, length: 0))
            marked.mutableString.setString("")
        }
        try key(field.window, "\u{B4}", unmodified: "e", 14)
        let marked = await pollUntil { (try? await field.value()) == "\u{B4}" }
        let seen = try await field.value()
        XCTAssertTrue(marked, "value \(String(describing: seen))")
        XCTAssertTrue(field.chrome.hasMarkedText())
    }

    /// A dead key then its letter, as AppKit's input context gives them within each key down: one accented letter.
    func testDeadKeyThenLetterTypesOneAccentedLetter() async throws {
        let field = try await field()
        let none = NSRange(location: NSNotFound, length: 0)
        var step = 0
        try interpreting { chrome in
            step += 1
            if step == 1 {
                let marked = NSMutableAttributedString(string: "^")
                chrome.setMarkedText(marked, selectedRange: NSRange(location: 1, length: 0), replacementRange: none)
                marked.mutableString.setString("")
            } else {
                let typed = NSMutableString(string: "\u{EA}")
                chrome.insertText(typed, replacementRange: none)
                typed.setString("")
            }
        }
        try key(field.window, "", unmodified: "^", 33)
        try key(field.window, "\u{EA}", unmodified: "e", 14)
        let typed = await pollUntil { (try? await field.value()) == "\u{EA}" }
        let seen = try await field.value()
        XCTAssertTrue(typed, "value \(String(describing: seen))")
        XCTAssertFalse(field.chrome.hasMarkedText())
    }

    /// Press and hold: the letter typed, then the accent picked from the menu after the keys, replacing it.
    func testAccentPickedFromTheMenuReplacesItsLetter() async throws {
        let field = try await field()
        try interpreting { chrome in
            let typed = NSMutableString(string: "e")
            chrome.insertText(typed, replacementRange: NSRange(location: NSNotFound, length: 0))
            typed.setString("")
        }
        try key(field.window, "e", unmodified: "e", 14)
        _ = await pollUntil { (try? await field.value()) == "e" }
        field.chrome.insertText(NSMutableString(string: "\u{E9}"), replacementRange: NSRange(location: 0, length: 1))
        let typed = await pollUntil { (try? await field.value()) == "\u{E9}" }
        let seen = try await field.value()
        XCTAssertTrue(typed, "value \(String(describing: seen))")
    }

    /// A replacement range past the field's text is refused by the page, which still takes the text and later keys.
    func testOutOfRangeReplacementKeepsThePage() async throws {
        let field = try await field()
        field.chrome.insertText("abc", replacementRange: NSRange(location: NSNotFound, length: 0))
        _ = await pollUntil { (try? await field.value()) == "abc" }
        field.chrome.insertText("x", replacementRange: NSRange(location: 10, length: 5))
        field.chrome.insertText("y", replacementRange: NSRange(location: NSNotFound, length: 0))
        let typed = await pollUntil { (try? await field.value())?.hasSuffix("y") == true }
        let seen = try await field.value()
        XCTAssertTrue(typed, "value \(String(describing: seen))")
        XCTAssertFalse(field.chrome.failed)
    }

    /// Text an input method sends after the keys, not that of the key down before it: a canceled key does not drop it.
    func testLateTextAfterACanceledKeyTypes() async throws {
        let field = try await field()
        try await field.deliver(["event": "probeCancelKey", "key": "x"])
        try key(field.window, "x", unmodified: "x", 7)
        let canceled = try await field.value()
        XCTAssertEqual(canceled, "", "the canceled key typed")
        field.chrome.insertText("\u{E9}", replacementRange: NSRange(location: NSNotFound, length: 0))
        let typed = await pollUntil { (try? await field.value()) == "\u{E9}" }
        let seen = try await field.value()
        XCTAssertTrue(typed, "value \(String(describing: seen))")
    }

    /// Keys through the window and its input context: the text each types reaches the field after its key down.
    func testTypedKeysReachTheFieldAsText() async throws {
        let field = try await field()
        try XCTUnwrap(field.chrome.inputContext).activate()
        try key(field.window, "a", unmodified: "a", 0)
        try key(field.window, "b", unmodified: "b", 11)
        let typed = await pollUntil { (try? await field.value()) == "ab" }
        let seen = try await field.value()
        XCTAssertTrue(typed, "value \(String(describing: seen))")
    }

    /// An input method that answers after the key is done: its text, outside any key down, still types.
    func testTextAfterItsKeyTypes() async throws {
        let field = try await field()
        let none = NSRange(location: NSNotFound, length: 0)
        for (letter, keyCode) in [("a", UInt16(0)), ("b", UInt16(11))] {
            try key(field.window, "", unmodified: "", keyCode)
            field.chrome.insertText(NSMutableString(string: letter), replacementRange: none)
        }
        let typed = await pollUntil { (try? await field.value()) == "ab" }
        let seen = try await field.value()
        XCTAssertTrue(typed, "value \(String(describing: seen))")
    }

    /// A replacement range replaces that range, as in WebKit: the caret's own range types at the caret, another
    /// range is replaced wherever the caret is.
    func testTextReplacesItsReplacementRange() async throws {
        let field = try await field()
        field.chrome.insertText("abc", replacementRange: NSRange(location: NSNotFound, length: 0))
        _ = await pollUntil { (try? await field.value()) == "abc" }
        field.chrome.insertText("\u{E9}", replacementRange: NSRange(location: 3, length: 0))
        let atCaret = await pollUntil { (try? await field.value()) == "abc\u{E9}" }
        let first = try await field.value()
        XCTAssertTrue(atCaret, "value \(String(describing: first))")
        field.chrome.insertText("x", replacementRange: NSRange(location: 0, length: 0))
        let atStart = await pollUntil { (try? await field.value()) == "xabc\u{E9}" }
        let second = try await field.value()
        XCTAssertTrue(atStart, "value \(String(describing: second))")
    }

    /// Option-E then E as the system's input context sends a dead key: the accent marked, then the accented letter
    /// committed in its place. A test host is never the active app, so its key events do not reach the input context:
    /// the calls are made here in the order AppKit makes them.
    func testDeadKeyComposesAnAccent() async throws {
        let field = try await field()
        let none = NSRange(location: NSNotFound, length: 0)
        field.chrome.setMarkedText("\u{B4}", selectedRange: NSRange(location: 1, length: 0), replacementRange: none)
        XCTAssertTrue(field.chrome.hasMarkedText())
        let marked = try await field.value()
        XCTAssertEqual(marked, "\u{B4}")
        field.chrome.insertText("\u{E9}", replacementRange: none)
        let typed = await pollUntil { (try? await field.value()) == "\u{E9}" }
        let seen = try await field.value()
        XCTAssertTrue(typed, "value \(String(describing: seen))")
        XCTAssertFalse(field.chrome.hasMarkedText())
        let log = try await field.log()
        XCTAssertEqual(log, ["compositionstart:", "compositionupdate:\u{B4}", "compositionupdate:\u{E9}", "compositionend:\u{E9}"])
    }

    /// Marked text shows in the field and moves the caret the candidate window follows; committed it stays, ended empty
    /// it goes.
    func testMarkedTextCommitsAndCancels() async throws {
        let field = try await field()
        let chrome = field.chrome
        let none = NSRange(location: NSNotFound, length: 0)
        let before = chrome.firstRect(forCharacterRange: NSRange(location: 0, length: 0), actualRange: nil)
        chrome.setMarkedText("k", selectedRange: NSRange(location: 1, length: 0), replacementRange: none)
        chrome.setMarkedText("\u{304B}", selectedRange: NSRange(location: 1, length: 0), replacementRange: none)
        XCTAssertTrue(chrome.hasMarkedText())
        XCTAssertEqual(chrome.markedRange(), NSRange(location: 0, length: 1))
        XCTAssertEqual(chrome.selectedRange(), NSRange(location: 1, length: 0))
        XCTAssertEqual(chrome.attributedSubstring(forProposedRange: NSRange(location: 0, length: 5), actualRange: nil)?.string, "\u{304B}")
        let marked = try await field.value()
        XCTAssertEqual(marked, "\u{304B}")
        let caret = chrome.firstRect(forCharacterRange: NSRange(location: 1, length: 0), actualRange: nil)
        XCTAssertGreaterThan(caret.height, 0)
        XCTAssertGreaterThan(caret.minX, before.minX, "the caret did not move past the marked text")
        XCTAssertTrue(field.window.frame.contains(caret), "the caret \(caret) is outside the window \(field.window.frame)")

        chrome.insertText("\u{304B}", replacementRange: none)
        XCTAssertFalse(chrome.hasMarkedText())
        let committed = await pollUntil { (try? await field.value()) == "\u{304B}" }
        XCTAssertTrue(committed)

        chrome.setMarkedText("abc", selectedRange: NSRange(location: 3, length: 0), replacementRange: none)
        let shown = try await field.value()
        XCTAssertEqual(shown, "\u{304B}abc")
        chrome.setMarkedText("", selectedRange: NSRange(location: 0, length: 0), replacementRange: none)
        XCTAssertFalse(chrome.hasMarkedText())
        let cancelled = await pollUntil { (try? await field.value()) == "\u{304B}" }
        let seen = try await field.value()
        XCTAssertTrue(cancelled, "value \(String(describing: seen))")
        let log = try await field.log()
        XCTAssertEqual(log.filter { $0.hasPrefix("compositionstart") }.count, 2)
        XCTAssertEqual(log.filter { $0.hasPrefix("compositionend") }, ["compositionend:\u{304B}", "compositionend:"])
    }

    /// An input method reads the field through the page: its value, selection, glyph rectangles and the character under
    /// a point; a replacement range replaces those characters; Undo and Redo take the typed run back and forth.
    func testInputMethodReadsTheFieldAndUndoRedoes() async throws {
        let field = try await field()
        let chrome = field.chrome
        let none = NSRange(location: NSNotFound, length: 0)
        chrome.insertText("hello", replacementRange: none)
        let typed = await pollUntil { (try? await field.value()) == "hello" }
        XCTAssertTrue(typed)
        XCTAssertEqual(chrome.selectedRange(), NSRange(location: 5, length: 0))
        XCTAssertEqual(chrome.markedRange().location, NSNotFound)
        XCTAssertEqual(chrome.attributedSubstring(forProposedRange: NSRange(location: 1, length: 3), actualRange: nil)?.string, "ell")
        var actual = NSRange(location: 0, length: 0)
        let glyphs = unsafe chrome.firstRect(forCharacterRange: NSRange(location: 1, length: 2), actualRange: &actual)
        XCTAssertEqual(actual, NSRange(location: 1, length: 2))
        XCTAssertGreaterThan(glyphs.width, 0)
        XCTAssertEqual(chrome.characterIndex(for: NSPoint(x: glyphs.midX, y: glyphs.midY)), 2)
        XCTAssertEqual(chrome.characterIndex(for: NSPoint(x: field.window.frame.maxX - 5, y: field.window.frame.minY + 5)), NSNotFound)
        // AutoFill asks for the rect of the range selectedRange() gives with no field focused.
        XCTAssertEqual(chrome.firstRect(forCharacterRange: none, actualRange: nil), .zero)
        XCTAssertEqual(chrome.firstRect(forCharacterRange: NSRange(location: NSNotFound, length: 3), actualRange: nil), .zero)

        chrome.insertText("J", replacementRange: NSRange(location: 0, length: 1))
        let replaced = await pollUntil { (try? await field.value()) == "Jello" }
        XCTAssertTrue(replaced)
        XCTAssertTrue(field.window.firstResponder?.tryToPerform(#selector(ChromeView.undo(_:)), with: nil) == true)
        let undone = await pollUntil { (try? await field.value()) == "hello" }
        XCTAssertTrue(undone)
        XCTAssertTrue(field.window.firstResponder?.tryToPerform(#selector(ChromeView.redo(_:)), with: nil) == true)
        let redone = await pollUntil { (try? await field.value()) == "Jello" }
        XCTAssertTrue(redone)
    }

    /// Paste, select all, copy and cut, sent as the Edit menu sends them, to the first responder.
    func testEditMenuPastesSelectsCopiesAndCuts() async throws {
        let field = try await field()
        let window = field.window
        let pasteboard = field.pasteboard
        let paste = NSMenuItem(title: "Paste", action: #selector(ChromeView.paste(_:)), keyEquivalent: "v")
        XCTAssertTrue(field.chrome.validateMenuItem(paste), "Paste is off in a focused field")
        pasteboard.clearContents()
        pasteboard.setString("hello", forType: .string)
        XCTAssertTrue(window.firstResponder?.tryToPerform(#selector(ChromeView.paste(_:)), with: nil) == true)
        let pasted = await pollUntil { (try? await field.value()) == "hello" }
        let seen = try await field.value()
        XCTAssertTrue(pasted, "value \(String(describing: seen))")
        let readDuringPaste = await pollUntil { (try? await field.log())?.contains("read:hello") == true }
        let events = try await field.log()
        XCTAssertTrue(readDuringPaste, "a read during the user's paste is refused: \(events)")

        let copy = NSMenuItem(title: "Copy", action: #selector(ChromeView.copy(_:)), keyEquivalent: "c")
        let cutItem = NSMenuItem(title: "Cut", action: #selector(ChromeView.cut(_:)), keyEquivalent: "x")
        XCTAssertFalse(field.chrome.validateMenuItem(copy), "Copy is on with nothing selected in the field")
        XCTAssertFalse(field.chrome.validateMenuItem(cutItem), "Cut is on with nothing selected in the field")
        XCTAssertTrue(window.firstResponder?.tryToPerform(#selector(ChromeView.selectAll(_:)), with: nil) == true)
        XCTAssertTrue(field.chrome.validateMenuItem(copy), "Copy is off over a selection")
        XCTAssertTrue(field.chrome.validateMenuItem(cutItem), "Cut is off over a selection")
        let selected = try await field.state()
        XCTAssertEqual([selected["start"] as? Int, selected["end"] as? Int], [0, 5], "select all")
        pasteboard.clearContents()
        pasteboard.setString("other", forType: .string)
        XCTAssertTrue(window.firstResponder?.tryToPerform(#selector(ChromeView.copy(_:)), with: nil) == true)
        XCTAssertEqual(pasteboard.string(forType: .string), "hello")
        pasteboard.clearContents()
        XCTAssertTrue(window.firstResponder?.tryToPerform(#selector(ChromeView.cut(_:)), with: nil) == true)
        XCTAssertEqual(pasteboard.string(forType: .string), "hello")
        let cut = await pollUntil { (try? await field.value()) == "" }
        XCTAssertTrue(cut)
        let log = try await field.log()
        XCTAssertTrue(["paste:", "copy:", "cut:"].allSatisfy(log.contains), "events \(log)")
    }

    /// The Emacs bindings of the system's key map reach the field as its editor commands: Control-A to the line's start,
    /// Control-K to kill to its end, Control-Y to yank it back.
    func testKeyBindingsRunTheirEditorCommands() async throws {
        let field = try await field()
        let none = NSRange(location: NSNotFound, length: 0)
        field.chrome.insertText("hello world", replacementRange: none)
        let typed = await pollUntil { (try? await field.value()) == "hello world" }
        XCTAssertTrue(typed)
        func control(_ letter: String, _ keyCode: UInt16) throws {
            let control = String(UnicodeScalar(UInt8(letter.unicodeScalars.first!.value) - 96))
            for type in [NSEvent.EventType.keyDown, .keyUp] {
                field.window.sendEvent(try XCTUnwrap(NSEvent.keyEvent(
                    with: type, location: .zero, modifierFlags: [.control], timestamp: ProcessInfo.processInfo.systemUptime,
                    windowNumber: field.window.windowNumber, context: nil, characters: control, charactersIgnoringModifiers: letter,
                    isARepeat: false, keyCode: keyCode
                )))
            }
        }
        try control("a", 0)
        let start = await pollUntil { (try? await field.state())?["start"] as? Int == 0 }
        XCTAssertTrue(start, "Control-A did not move the caret to the line's start")
        try control("k", 40)
        let killed = await pollUntil { (try? await field.value()) == "" }
        XCTAssertTrue(killed, "Control-K did not kill to the line's end")
        try control("y", 16)
        let yanked = await pollUntil { (try? await field.value()) == "hello world" }
        XCTAssertTrue(yanked, "Control-Y did not yank the killed text back")
    }

    /// The Edit menu follows the page's edit state: Undo once something was typed, Copy, Cut and Delete over a selection
    /// only; Delete removes the selection.
    func testEditMenuFollowsTheEditStateAndDeletes() async throws {
        let field = try await field()
        let chrome = field.chrome
        let item = { (action: Selector) in NSMenuItem(title: "", action: action, keyEquivalent: "") }
        XCTAssertFalse(chrome.validateMenuItem(item(#selector(ChromeView.undo(_:)))), "Undo is on before any edit")
        chrome.insertText("hello", replacementRange: NSRange(location: NSNotFound, length: 0))
        let typed = await pollUntil { (try? await field.value()) == "hello" }
        XCTAssertTrue(typed)
        XCTAssertTrue(chrome.validateMenuItem(item(#selector(ChromeView.undo(_:)))), "Undo is off after typing")
        XCTAssertFalse(chrome.validateMenuItem(item(#selector(ChromeView.redo(_:)))), "Redo is on with nothing undone")
        for action in [#selector(ChromeView.copy(_:)), #selector(ChromeView.cut(_:)), #selector(ChromeView.delete(_:))] {
            XCTAssertFalse(chrome.validateMenuItem(item(action)), "\(action) is on at a caret")
        }
        XCTAssertTrue(field.window.firstResponder?.tryToPerform(#selector(ChromeView.selectAll(_:)), with: nil) == true)
        for action in [#selector(ChromeView.copy(_:)), #selector(ChromeView.cut(_:)), #selector(ChromeView.delete(_:))] {
            XCTAssertTrue(chrome.validateMenuItem(item(action)), "\(action) is off over a selection")
        }
        XCTAssertTrue(field.window.firstResponder?.tryToPerform(#selector(ChromeView.delete(_:)), with: nil) == true)
        let deleted = await pollUntil { (try? await field.value()) == "" }
        XCTAssertTrue(deleted, "Delete did not remove the selection")
    }

    /// The `title` under the pointer becomes the view's tooltip, which AppKit shows at the pointer, and goes as it leaves.
    func testTitleUnderThePointerIsTheTooltip() async throws {
        let field = try await field()
        let chrome = field.chrome
        try await field.deliver(["event": "probeTitled"])
        _ = try await field.state()
        func move(_ x: CGFloat, _ y: CGFloat) throws {
            chrome.mouseMoved(with: try XCTUnwrap(NSEvent.mouseEvent(
                with: .mouseMoved, location: chrome.convert(NSPoint(x: x, y: y), to: nil), modifierFlags: [],
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: field.window.windowNumber, context: nil, eventNumber: 0,
                clickCount: 0, pressure: 0
            )))
        }
        try move(350, 225)
        let shown = await pollUntil { chrome.toolTip == "Made-up title" }
        XCTAssertTrue(shown, "tooltip \(String(describing: chrome.toolTip))")
        try move(500, 350)
        let gone = await pollUntil { chrome.toolTip == nil }
        XCTAssertTrue(gone, "tooltip \(String(describing: chrome.toolTip)) outside the titled element")
    }

    /// AccentColor is the system's accent as the view's appearance resolves it, not Chrome's fixed blue.
    func testAccentColorIsTheSystems() async throws {
        let field = try await field()
        try await field.deliver(["event": "probeAccent"])
        var expected = ""
        field.chrome.effectiveAppearance.performAsCurrentDrawingAppearance {
            let accent = NSColor.controlAccentColor.usingColorSpace(.sRGB)
            let channels = [accent?.redComponent, accent?.greenComponent, accent?.blueComponent].map { Int((($0 ?? 0) * 255).rounded()) }
            expected = "rgb(\(channels[0]), \(channels[1]), \(channels[2]))"
        }
        let accent = try await field.state()["accent"] as? String
        XCTAssertEqual(accent, expected)
    }

    /// What AppKit tells a drag destination, at a point of the window, for a pasteboard.
    @MainActor private final class Drag: NSObject, NSDraggingInfo {
        let draggingPasteboard: NSPasteboard
        var draggingLocation: NSPoint
        let draggingDestinationWindow: NSWindow?
        init(_ pasteboard: NSPasteboard, at point: NSPoint, in window: NSWindow) {
            (draggingPasteboard, draggingLocation, draggingDestinationWindow) = (pasteboard, point, window)
        }
        var draggingSourceOperationMask: NSDragOperation { [.copy, .link, .generic] }
        var draggedImageLocation: NSPoint { draggingLocation }
        var draggedImage: NSImage? { nil }
        var draggingSource: Any? { nil }
        var draggingSequenceNumber: Int { 1 }
        var draggingFormation: NSDraggingFormation = .default
        var animatesToDestination = false
        var numberOfValidItemsForDrop = 1
        var springLoadingHighlight: NSSpringLoadingHighlight { .none }
        func slideDraggedImage(to screenPoint: NSPoint) {}
        func enumerateDraggingItems(options enumOpts: NSDraggingItemEnumerationOptions = [], for view: NSView?, classes classArray: [AnyClass],
                                    searchOptions: [NSPasteboard.ReadingOptionKey: Any] = [:],
                                    using block: (NSDraggingItem, Int, UnsafeMutablePointer<ObjCBool>) -> Void) {}
        func resetSpringLoading() {}
    }

    /// A link dragged over the chrome goes to the page, which reads its types on entering and its URL at the drop; over
    /// the rest it goes to the content view under the point, and the page sees it leave.
    func testDragGoesToThePageOrToTheContentUnderIt() async throws {
        let field = try await field()
        let chrome = field.chrome
        final class Content: NSView {
            var steps: [String] = []
            override func draggingEntered(_ sender: any NSDraggingInfo) -> NSDragOperation { steps.append("enter"); return .copy }
            override func draggingUpdated(_ sender: any NSDraggingInfo) -> NSDragOperation { steps.append("over"); return .copy }
            override func draggingExited(_ sender: (any NSDraggingInfo)?) { steps.append("exit") }
        }
        let content = Content(frame: chrome.frame)
        content.registerForDraggedTypes([.URL, .string])
        try XCTUnwrap(field.window.contentView).addSubview(content, positioned: .below, relativeTo: chrome)
        try await field.deliver(["event": "probeDropZone"])
        _ = try await field.state()
        let pasteboard = field.pasteboard
        pasteboard.clearContents()
        pasteboard.writeObjects([URL(string: "https://example.com/dropped")! as NSURL])
        let drag = Drag(pasteboard, at: chrome.convert(NSPoint(x: 350, y: 225), to: nil), in: field.window)

        XCTAssertEqual(chrome.draggingEntered(drag), .copy, "the page refused the link over its drop zone")
        _ = chrome.draggingUpdated(drag)
        // Off the page, where it lets the point through: the content view's.
        let page = drag.draggingLocation
        let through = stride(from: 5.0, to: 600, by: 10).lazy.flatMap { x in stride(from: 5.0, to: 400, by: 10).lazy.map { NSPoint(x: x, y: $0) } }
            .first { !chrome.takesPoint($0) }
        drag.draggingLocation = chrome.convert(try XCTUnwrap(through, "the page lets no point through"), to: nil)
        XCTAssertEqual(chrome.draggingUpdated(drag), .copy)
        XCTAssertEqual(content.steps, ["enter"])
        drag.draggingLocation = page
        _ = chrome.draggingUpdated(drag)
        XCTAssertEqual(content.steps, ["enter", "exit"])
        XCTAssertTrue(chrome.prepareForDragOperation(drag))
        XCTAssertTrue(chrome.performDragOperation(drag))
        chrome.concludeDragOperation(drag)
        let dropped = await pollUntil { (try? await field.log())?.contains("drop:https://example.com/dropped") == true }
        let log = try await field.log()
        XCTAssertTrue(dropped, "no drop with the link: \(log)")
        XCTAssertTrue(log.first { $0.hasPrefix("drag") }?.hasPrefix("dragenter:") == true, "events \(log)")
        XCTAssertTrue(log.first { $0.hasPrefix("dragenter") }?.contains("text/uri-list") == true, "events \(log)")
        XCTAssertTrue(log.contains { $0.hasPrefix("dragleave") }, "the page did not see the drag leave for the content: \(log)")
    }

    /// A Control-click is AppKit's secondary click: the page sees a right button press and its contextmenu, no click.
    func testControlClickOpensThePagesContextMenu() async throws {
        let field = try await field()
        let window = field.window
        // On the probe's field, in window points.
        let point = field.chrome.convert(NSPoint(x: 60, y: 30), to: nil)
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            window.sendEvent(try XCTUnwrap(NSEvent.mouseEvent(
                with: type, location: point, modifierFlags: [.control], timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: type == .leftMouseUp ? 0 : 1
            )))
        }
        let opened = await pollUntil { (try? await field.log())?.contains("contextmenu:2") == true }
        let log = try await field.log()
        XCTAssertTrue(opened, "no contextmenu: \(log)")
        XCTAssertTrue(log.contains("mousedown:2"), "the press is not the right button's: \(log)")
        XCTAssertFalse(log.contains { $0.hasPrefix("click:") }, "a Control-click clicked: \(log)")
    }

    /// Script writes the clipboard only shortly after a user gesture, and never reads it outside the user's paste.
    func testScriptClipboardNeedsAUserGesture() async throws {
        let field = try await field()
        let pasteboard = field.pasteboard
        pasteboard.clearContents()
        pasteboard.setString("secret", forType: .string)
        try await field.deliver(["event": "probeWrite", "text": "unasked"])
        try await field.deliver(["event": "probeRead"])
        let refused = await pollUntil { (try? await field.log())?.contains("readError:NotAllowedError") == true }
        let seen = try await field.log()
        XCTAssertTrue(refused, "a script read was not refused: \(seen)")
        XCTAssertEqual(pasteboard.string(forType: .string), "secret", "a script wrote the clipboard with no gesture")

        try key(field.window, "w", unmodified: "w", 13)
        let written = await pollUntil { pasteboard.string(forType: .string) == "from a key" }
        XCTAssertTrue(written, "a write on a key press was refused")
    }

    /// A click's write lands also after an await or a timer, as Chrome's activation lasts; a Command-C the Edit menu
    /// leaves to the page (nothing selected) is a gesture too, as the command bar's copy of a row needs.
    func testScriptClipboardWriteAfterAClickOrCommandC() async throws {
        let field = try await field()
        let pasteboard = field.pasteboard
        let point = field.chrome.convert(NSPoint(x: 60, y: 30), to: nil)
        for (delay, text) in [(-1, "sync"), (0, "microtask"), (300, "timer")] {
            try await field.deliver(["event": "probeWriteOn", "type": "click", "delay": delay, "text": text])
            for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                field.window.sendEvent(try XCTUnwrap(NSEvent.mouseEvent(
                    with: type, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                    windowNumber: field.window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: type == .leftMouseUp ? 0 : 1
                )))
            }
            let written = await pollUntil { pasteboard.string(forType: .string) == text }
            let log = try await field.log()
            XCTAssertTrue(written, "a click's \(text) write did not land: \(log)")
        }
        try await field.deliver(["event": "probeWriteOn", "type": "keydown", "delay": -1, "text": "command c"])
        for type in [NSEvent.EventType.keyDown, .keyUp] {
            field.window.sendEvent(try XCTUnwrap(NSEvent.keyEvent(
                with: type, location: .zero, modifierFlags: [.command], timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: field.window.windowNumber, context: nil, characters: "c", charactersIgnoringModifiers: "c",
                isARepeat: false, keyCode: 8
            )))
        }
        let written = await pollUntil { pasteboard.string(forType: .string) == "command c" }
        let log = try await field.log()
        XCTAssertTrue(written, "a Command-C write did not land: \(log)")
    }
}
