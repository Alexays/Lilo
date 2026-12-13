import AppKit

/// The keys an agent names, as the key presses a real keyboard sends: chords like "cmd+a", on the user's layout.
@MainActor
enum AgentInput {
    struct KeyPress {
        let characters: String
        let ignoringModifiers: String
        let keyCode: UInt16
        let modifiers: NSEvent.ModifierFlags
    }

    static func parseChord(_ token: String) -> KeyPress? {
        var parts = token.split(separator: "+", omittingEmptySubsequences: false).map(String.init)
        // "cmd++" ends with an empty part: the key itself is "+".
        if parts.count > 1, parts.last == "", parts[parts.count - 2] == "" { parts.removeLast(2); parts.append("+") }
        guard let keyName = parts.popLast(), !keyName.isEmpty, let modifiers = modifierFlags(parts) else { return nil }
        if let named = namedKeys[keyName.lowercased()] {
            return KeyPress(characters: named.characters, ignoringModifiers: named.characters, keyCode: named.keyCode, modifiers: modifiers)
        }
        guard keyName.count == 1 else { return nil }
        let base = keyName.lowercased()
        let characters = modifiers.contains(.shift) && !modifiers.contains(.command) ? keyName.uppercased() : base
        return KeyPress(characters: characters, ignoringModifiers: base, keyCode: keyCode(base), modifiers: modifiers)
    }

    /// `["cmd", "shift"]` as flags; nil for a name that is no modifier.
    static func modifierFlags<S: Sequence>(_ names: S) -> NSEvent.ModifierFlags? where S.Element: StringProtocol {
        var flags: NSEvent.ModifierFlags = []
        for name in names {
            switch name.lowercased() {
            case "cmd", "command", "meta", "super", "win", "windows": flags.insert(.command)
            case "ctrl", "control": flags.insert(.control)
            case "alt", "option", "opt": flags.insert(.option)
            case "shift": flags.insert(.shift)
            case "fn": flags.insert(.function)
            default: return nil
            }
        }
        return flags
    }

    private static let namedKeys: [String: (characters: String, keyCode: UInt16)] = {
        func function(_ key: Int) -> String { String(UnicodeScalar(UInt16(key)).map(Character.init) ?? " ") }
        var keys: [String: (String, UInt16)] = [
            "return": ("\r", 36), "enter": ("\r", 36), "tab": ("\t", 48), "space": (" ", 49),
            "escape": ("\u{1b}", 53), "esc": ("\u{1b}", 53), "backspace": ("\u{7f}", 51),
            "delete": (function(NSDeleteFunctionKey), 117),
            "arrowleft": (function(NSLeftArrowFunctionKey), 123), "left": (function(NSLeftArrowFunctionKey), 123),
            "arrowright": (function(NSRightArrowFunctionKey), 124), "right": (function(NSRightArrowFunctionKey), 124),
            "arrowdown": (function(NSDownArrowFunctionKey), 125), "down": (function(NSDownArrowFunctionKey), 125),
            "arrowup": (function(NSUpArrowFunctionKey), 126), "up": (function(NSUpArrowFunctionKey), 126),
            "home": (function(NSHomeFunctionKey), 115), "end": (function(NSEndFunctionKey), 119),
            "pageup": (function(NSPageUpFunctionKey), 116), "pagedown": (function(NSPageDownFunctionKey), 121)
        ]
        let fKeyCodes: [UInt16] = [122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111]
        for (index, code) in fKeyCodes.enumerated() { keys["f\(index + 1)"] = (function(NSF1FunctionKey + index), code) }
        return keys
    }()

    /// The key typing `character` on the user's layout, as a real press of it carries: a page reading `code` sees
    /// their keyboard. A digit AZERTY types unshifted only on the keypad keeps its main-row key, pressed with Shift there.
    static func keyCode(_ character: String) -> UInt16 {
        if let code = KeyboardShortcuts.keyStroke(character)?.keyCode, !keypadKeyCodes.contains(code) { return code }
        return keyCodes[character] ?? 0
    }

    private static let keypadKeyCodes: Set<UInt16> = [65, 67, 69, 71, 75, 76, 78, 81, 82, 83, 84, 85, 86, 87, 88, 89, 91, 92]

    /// ANSI virtual key codes, for a character no key of the layout types unshifted.
    private static let keyCodes: [String: UInt16] = [
        "a": 0, "s": 1, "d": 2, "f": 3, "h": 4, "g": 5, "z": 6, "x": 7, "c": 8, "v": 9, "b": 11, "q": 12,
        "w": 13, "e": 14, "r": 15, "y": 16, "t": 17, "1": 18, "2": 19, "3": 20, "4": 21, "6": 22, "5": 23,
        "=": 24, "9": 25, "7": 26, "-": 27, "8": 28, "0": 29, "]": 30, "o": 31, "u": 32, "[": 33, "i": 34,
        "p": 35, "l": 37, "j": 38, "'": 39, "k": 40, ";": 41, "\\": 42, ",": 43, "/": 44, "n": 45, "m": 46,
        ".": 47, "`": 50, " ": 49
    ]
}
