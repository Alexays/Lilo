//! Input as the user's: trusted, with their activation. Coordinates are CSS pixels of the viewport, as screenshots show
//! them.
use super::{
    Action, Answer, Content, Json, ToolError, Value, Work, count, number, object,
    page::{self, ANSWER},
    string, value,
};
use std::{
    collections::HashSet,
    fmt::Write as _,
    fs,
    path::Path,
    time::{Duration, Instant},
};

/// How long a click or key waits for the requests it started.
const REQUESTS: Duration = Duration::from_secs(10);
/// The protocol's modifier bits.
const ALT: i32 = 1;
const CONTROL: i32 = 2;
const META: i32 = 4;
const SHIFT: i32 = 8;

const fn clicks(action: &str) -> bool {
    matches!(
        action.as_bytes(),
        b"left_click" | b"double_click" | b"triple_click"
    )
}

pub(super) fn coordinate(arguments: &Json, key: &str) -> Option<(f64, f64)> {
    let [x, y] = arguments.get(key)?.as_array()? else {
        return None;
    };
    let near = |value: &Json| value.as_f64().filter(|n| n.abs() < 1_000_000.);
    Some((near(x)?, near(y)?))
}

fn modifiers<'a>(names: impl Iterator<Item = &'a str>) -> Option<i32> {
    let mut flags = 0;
    for name in names {
        flags |= match name.to_lowercase().as_str() {
            "cmd" | "command" | "meta" | "super" | "win" | "windows" => META,
            "ctrl" | "control" => CONTROL,
            "alt" | "option" | "opt" => ALT,
            "shift" => SHIFT,
            "fn" => 0,
            _ => return None,
        };
    }
    Some(flags)
}

/// A key press as a real keyboard sends it.
#[derive(Debug, PartialEq, Eq)]
struct Press {
    key: String,
    code: String,
    modifiers: i32,
    /// What it types, none for a key that types nothing.
    text: Option<String>,
    /// The editor command macOS's key bindings give it.
    command: &'static str,
}

/// The keys agents name: their DOM key and code, and their editor commands, alone and with Shift.
const NAMED: &[(&str, &str, &str, &str, &str)] = &[
    ("return", "Enter", "Enter", "insertNewline", "insertNewline"),
    ("enter", "Enter", "Enter", "insertNewline", "insertNewline"),
    (
        "kp_enter",
        "Enter",
        "NumpadEnter",
        "insertNewline",
        "insertNewline",
    ),
    ("tab", "Tab", "Tab", "", ""),
    (
        "escape",
        "Escape",
        "Escape",
        "cancelOperation",
        "cancelOperation",
    ),
    (
        "esc",
        "Escape",
        "Escape",
        "cancelOperation",
        "cancelOperation",
    ),
    (
        "backspace",
        "Backspace",
        "Backspace",
        "deleteBackward",
        "deleteBackward",
    ),
    (
        "delete",
        "Delete",
        "Delete",
        "deleteForward",
        "deleteForward",
    ),
    (
        "arrowleft",
        "ArrowLeft",
        "ArrowLeft",
        "moveLeft",
        "moveLeftAndModifySelection",
    ),
    (
        "left",
        "ArrowLeft",
        "ArrowLeft",
        "moveLeft",
        "moveLeftAndModifySelection",
    ),
    (
        "arrowright",
        "ArrowRight",
        "ArrowRight",
        "moveRight",
        "moveRightAndModifySelection",
    ),
    (
        "right",
        "ArrowRight",
        "ArrowRight",
        "moveRight",
        "moveRightAndModifySelection",
    ),
    (
        "arrowdown",
        "ArrowDown",
        "ArrowDown",
        "moveDown",
        "moveDownAndModifySelection",
    ),
    (
        "down",
        "ArrowDown",
        "ArrowDown",
        "moveDown",
        "moveDownAndModifySelection",
    ),
    (
        "arrowup",
        "ArrowUp",
        "ArrowUp",
        "moveUp",
        "moveUpAndModifySelection",
    ),
    (
        "up",
        "ArrowUp",
        "ArrowUp",
        "moveUp",
        "moveUpAndModifySelection",
    ),
    (
        "home",
        "Home",
        "Home",
        "",
        "moveToBeginningOfDocumentAndModifySelection",
    ),
    (
        "end",
        "End",
        "End",
        "",
        "moveToEndOfDocumentAndModifySelection",
    ),
    ("pageup", "PageUp", "PageUp", "", "pageUpAndModifySelection"),
    (
        "pagedown",
        "PageDown",
        "PageDown",
        "",
        "pageDownAndModifySelection",
    ),
];

/// The code of the key that types `base` on an ANSI keyboard.
fn code_of(base: &str) -> String {
    let named = match base {
        " " => "Space",
        "-" => "Minus",
        "=" => "Equal",
        "[" => "BracketLeft",
        "]" => "BracketRight",
        "\\" => "Backslash",
        ";" => "Semicolon",
        "'" => "Quote",
        "`" => "Backquote",
        "," => "Comma",
        "." => "Period",
        "/" => "Slash",
        _ => match base.as_bytes() {
            [letter @ b'a'..=b'z'] => {
                return format!("Key{}", char::from(letter.to_ascii_uppercase()));
            }
            [digit @ b'0'..=b'9'] => return format!("Digit{}", char::from(*digit)),
            _ => "",
        },
    };
    named.to_owned()
}

/// A chord like "cmd+shift+a"; none for a name that is no key.
fn chord(token: &str) -> Option<Press> {
    let (names, key) = if token == "+" {
        ("", "+")
    } else if let Some(names) = token.strip_suffix("++") {
        (names, "+")
    } else {
        token.rsplit_once('+').unwrap_or(("", token))
    };
    let modifiers = modifiers(names.split('+').filter(|name| !name.is_empty()))?;
    let lower = key.to_lowercase();
    let shift = modifiers & SHIFT != 0;
    if let Some((_, key, code, plain, shifted)) = NAMED.iter().find(|known| known.0 == lower) {
        return Some(Press {
            key: (*key).to_owned(),
            code: (*code).to_owned(),
            modifiers,
            text: None,
            command: if shift { shifted } else { plain },
        });
    }
    let function = lower.strip_prefix('f').and_then(|n| n.parse().ok());
    if function.is_some_and(|n: u8| (1..=12).contains(&n)) {
        let name = lower.to_uppercase();
        return Some(Press {
            key: name.clone(),
            code: name,
            modifiers,
            text: None,
            command: "",
        });
    }
    let base = if lower == "space" { " " } else { &lower };
    if base.chars().count() != 1 {
        return None;
    }
    let command = modifiers & META != 0;
    let typed = if shift && !command {
        base.to_uppercase()
    } else {
        base.to_owned()
    };
    // The Edit menu's commands, as its key equivalents run them.
    let edits = match base {
        _ if modifiers & !SHIFT != META => "",
        "z" if shift => "redo",
        _ if shift => "",
        "a" => "selectAll",
        "c" => "copy",
        "x" => "cut",
        "v" => "paste",
        "z" => "undo",
        _ => "",
    };
    let types = modifiers & (META | CONTROL) == 0;
    Some(Press {
        key: typed.clone(),
        code: code_of(base),
        modifiers,
        text: types.then_some(typed),
        command: edits,
    })
}

fn presses_enter(action: &str, text: &str) -> bool {
    let enter = |name: &str| {
        let name = name.to_lowercase();
        matches!(name.as_str(), "return" | "enter" | "kp_enter")
    };
    match action {
        "key" => text.split([' ', '+']).any(enter),
        "type" => text.contains(['\n', '\r']),
        _ => false,
    }
}

/// Which button a mouse event is of, held or not, and the clicks it counts.
#[derive(Clone, Copy, Default)]
struct Mouse {
    button: &'static str,
    held: i32,
    clicks: i32,
    modifiers: i32,
    delta: (f64, f64),
}

impl Work<'_> {
    /// A key down then up, each answered once the page handled it.
    fn press(&self, press: &Press) -> Result<(), ToolError> {
        let mut event = object! {
            "type" => "keyUp", "key" => &press.key, "code" => &press.code, "modifiers" => press.modifiers,
        };
        let up = event.clone();
        value::set(
            &mut event,
            "type",
            if press.text.is_some() {
                "keyDown"
            } else {
                "rawKeyDown"
            },
        );
        if let Some(text) = &press.text {
            value::set(&mut event, "text", text);
        }
        if !press.command.is_empty() {
            value::set(&mut event, "commands", vec![press.command]);
        }
        self.page.ask("Input.dispatchKeyEvent", event)?;
        self.page.ask("Input.dispatchKeyEvent", up)?;
        Ok(())
    }

    fn mouse(&self, kind: &str, (x, y): (f64, f64), mouse: Mouse) -> Result<(), ToolError> {
        let button = if mouse.button.is_empty() {
            "none"
        } else {
            mouse.button
        };
        let event = object! {
            "type" => kind, "x" => x, "y" => y, "button" => button, "buttons" => mouse.held,
            "clickCount" => mouse.clicks, "modifiers" => mouse.modifiers,
            "deltaX" => mouse.delta.0, "deltaY" => mouse.delta.1,
        };
        self.page.point((x, y));
        self.page.ask("Input.dispatchMouseEvent", event)?;
        Ok(())
    }

    /// The center of `ref` once scrolled into view, or `coordinate`.
    fn point(&self) -> Result<(f64, f64), ToolError> {
        if let Some(named) = self.call.text("ref") {
            let found = self.page.run("rect", &object! { "ref" => named }, ANSWER)?;
            let side = |key| found.get(key).and_then(Value::as_f64);
            let point = side("x").zip(side("y"));
            return point.ok_or_else(|| ToolError::new(format!("No element {named}")));
        }
        coordinate(&self.call.arguments, "coordinate")
            .ok_or_else(|| ToolError::new("coordinate or ref is required"))
    }

    /// What is under a point, with a space after it.
    fn hit(&self, (x, y): (f64, f64)) -> String {
        let hit = self.page.text("hitAt", &object! { "x" => x, "y" => y });
        hit.ok()
            .filter(|hit| !hit.is_empty())
            .map(|hit| hit + " ")
            .unwrap_or_default()
    }

    /// Asks before a click or Enter on a control that signs in, pays, deletes, publishes or sends.
    fn approve(&self, action: &str, enter: bool) -> Result<bool, ToolError> {
        let target = if enter {
            object! { "enter" => true }
        } else if let Some(named) = self.call.text("ref").filter(|_| clicks(action)) {
            object! { "ref" => named }
        } else if let Some((x, y)) =
            coordinate(&self.call.arguments, "coordinate").filter(|_| clicks(action))
        {
            object! { "x" => x, "y" => y }
        } else {
            return Ok(false);
        };
        let flagged = self.page.run("consequential", &target, ANSWER)?;
        let Some(label) = string(&flagged, "label") else {
            return Ok(false);
        };
        let action = Action {
            kind: if enter { "enter" } else { "click" },
            label: label.to_owned(),
            sensitive: flagged.get("sensitive").is_none_or(Value::truthy),
        };
        self.desk.approve(self.call, &action)
    }

    pub(super) fn computer(&self) -> Answer {
        let (call, page) = (self.call, self.page);
        let action = call.text("action").unwrap_or_default();
        let text = call.text("text").unwrap_or_default();
        let names = call.text("modifiers").unwrap_or_default();
        let held = modifiers(names.split('+').filter(|name| !name.is_empty()))
            .ok_or_else(|| ToolError::new(format!("Unknown modifiers: {names}")))?;
        match action {
            "wait" => {
                let seconds = number(&call.arguments, "duration").unwrap_or(1.);
                std::thread::sleep(Duration::from_secs_f64(seconds.clamp(0., 10.)));
                return Content::text("Waited");
            }
            "screenshot" => return self.screenshot(),
            "zoom" => return self.zoom(),
            "type" | "insert_text" => {
                let field = page.run("focusedField", &object! {}, ANSWER)?;
                if field.as_str().is_none() {
                    return Err(ToolError::new(
                        "No text field has focus: the text would go to the page, where letters can trigger its shortcuts. Click the field first, then type; for keys meant for the page itself, use key.",
                    ));
                }
            }
            _ => {}
        }
        let enter = presses_enter(action, text);
        let allowed = self.approve(action, enter)?;
        call.check()?;
        if enter || clicks(action) {
            self.sends();
        }
        let known: HashSet<String> = page.notes().requests.iter().map(|r| r.id.clone()).collect();
        let before = page.state()?.url;
        let _ = page.text("snapshot", &object! {});
        let mut said = self.act(action, text, held)?;
        // A click or Enter that leaves the page: the next read must find the new one, not the old.
        if clicks(action) || action == "key" {
            let start = Instant::now();
            let loading = || page.state().is_ok_and(|state| state.loading);
            while !loading() && start.elapsed() < Duration::from_millis(100) {
                std::thread::sleep(Duration::from_millis(20));
            }
            if loading() {
                page.settle(call.deadline);
            }
            let left = page.drain(
                |r| !known.contains(&r.id),
                call.deadline.min(start + REQUESTS),
            );
            if !left.is_empty() {
                let shown = left.iter().take(3).map(|r| {
                    let url: String = r.url.chars().take(120).collect();
                    format!("{} {url}", r.method)
                });
                let shown: Vec<_> = shown.collect();
                let many = if left.len() == 1 { "" } else { "s" };
                let _ = write!(
                    said,
                    ". {} request{many} it started still running ({}): leaving or reloading the page now may cancel them",
                    left.len(),
                    shown.join(", ")
                );
            }
        }
        self.tell_delta(&mut said, &before);
        if allowed {
            said.push_str(" (the user allowed it in Lilo)");
        }
        Content::text(said)
    }

    fn act(&self, action: &str, text: &str, modifiers: i32) -> Result<String, ToolError> {
        let shown = |(x, y): (f64, f64)| format!("({}, {})", page::rounded(x), page::rounded(y));
        let plain = Mouse {
            modifiers,
            ..Mouse::default()
        };
        let left = Mouse {
            button: "left",
            clicks: 1,
            ..plain
        };
        let arguments = &self.call.arguments;
        Ok(match action {
            "left_click" | "right_click" | "double_click" | "triple_click" => {
                let point = self.point()?;
                let hit = self.hit(point);
                let right = action == "right_click";
                let (button, held) = if right { ("right", 2) } else { ("left", 1) };
                self.mouse("mouseMoved", point, plain)?;
                let times = match action {
                    "double_click" => 2,
                    "triple_click" => 3,
                    _ => 1,
                };
                for clicks in 1..=times {
                    let mouse = Mouse {
                        button,
                        clicks,
                        ..plain
                    };
                    self.mouse("mousePressed", point, Mouse { held, ..mouse })?;
                    self.mouse("mouseReleased", point, mouse)?;
                }
                let did = if right { "Right-clicked" } else { "Clicked" };
                format!("{did} {hit}at {}", shown(point))
            }
            "hover" => {
                let point = self.point()?;
                self.mouse("mouseMoved", point, plain)?;
                format!("Hovered {}at {}", self.hit(point), shown(point))
            }
            "type" => {
                for letter in text.chars() {
                    let press = if matches!(letter, '\n' | '\r') {
                        chord("return")
                    } else {
                        let base = letter.to_lowercase().to_string();
                        Some(Press {
                            key: letter.to_string(),
                            code: code_of(&base),
                            modifiers: 0,
                            text: Some(letter.to_string()),
                            command: "",
                        })
                    };
                    self.call.check()?;
                    press.map_or(Ok(()), |press| self.press(&press))?;
                }
                "Typed".to_owned()
            }
            "insert_text" => {
                self.page
                    .ask("Input.insertText", object! { "text" => text })?;
                "Inserted".to_owned()
            }
            "key" => {
                if text.is_empty() {
                    return Err(ToolError::new("text holds the keys to press"));
                }
                for _ in 0..count(arguments, "repeat", 1, 100).max(1) {
                    for token in text.split_whitespace() {
                        let press = chord(token)
                            .ok_or_else(|| ToolError::new(format!("Unknown key: {token}")))?;
                        self.call.check()?;
                        self.press(&press)?;
                    }
                }
                format!("Pressed {text}")
            }
            "scroll" => {
                let middle = || {
                    let size = self
                        .page
                        .evaluate("[innerWidth / 2, innerHeight / 2]", ANSWER)?;
                    let size = object! { "at" => size };
                    Ok(coordinate(&size, "at").unwrap_or_default())
                };
                let point = self.point().or_else(|_: ToolError| middle())?;
                let far = number(arguments, "scroll_amount").unwrap_or(3.);
                let far = far.clamp(-100., 100.) * 100.;
                let way = self.call.text("scroll_direction").unwrap_or("down");
                let delta = match way {
                    "up" => (0., -far),
                    "left" => (-far, 0.),
                    "right" => (far, 0.),
                    _ => (0., far),
                };
                self.mouse("mouseWheel", point, Mouse { delta, ..plain })?;
                let at = object! { "x" => point.0, "y" => point.1 };
                let state = self.page.text("scrollState", &at)?;
                format!("Scrolled {way}, now at {state}")
            }
            "left_click_drag" => {
                let start = coordinate(arguments, "start_coordinate")
                    .ok_or_else(|| ToolError::new("start_coordinate is required"))?;
                let end = self.point()?;
                self.mouse("mousePressed", start, Mouse { held: 1, ..left })?;
                for step in 1..=10 {
                    let t = f64::from(step) / 10.;
                    let way = |from: f64, to: f64| (to - from).mul_add(t, from);
                    let at = (way(start.0, end.0), way(start.1, end.1));
                    self.mouse("mouseMoved", at, Mouse { held: 1, ..plain })?;
                }
                self.mouse("mouseReleased", end, left)?;
                format!("Dragged from {} to {}", shown(start), shown(end))
            }
            "scroll_to" => {
                self.point()?;
                let named = self.call.text("ref").unwrap_or_default();
                format!("Scrolled {named} into view")
            }
            _ => return Err(ToolError::new(format!("Unknown action: {action}"))),
        })
    }

    /// The viewport as a PNG in base64: one pixel per CSS pixel, or the screen's own.
    pub(super) fn capture(
        &self,
        full: bool,
        region: Option<[f64; 4]>,
    ) -> Result<String, ToolError> {
        let size = self
            .page
            .evaluate("[innerWidth, innerHeight, devicePixelRatio]", ANSWER)?;
        let side = |at: usize| size.as_array().and_then(|s| s.get(at)?.as_f64());
        let ratio = side(2).filter(|ratio| *ratio > 0.).unwrap_or(1.);
        let mut params = object! { "format" => "png" };
        // Frames of other sites show in the whole viewport at its own scale only.
        if region.is_some() || !full && (ratio - 1.).abs() > 0.01 {
            let whole = [0., 0., side(0).unwrap_or(1.), side(1).unwrap_or(1.)];
            let [x, y, width, height] = region.unwrap_or(whole);
            let scale = if full { 1. } else { 1. / ratio };
            let clip = object! { "x" => x, "y" => y, "width" => width, "height" => height, "scale" => scale };
            value::set(&mut params, "clip", clip);
        }
        let mut reply = self.page.ask("Page.captureScreenshot", params)?;
        match page::take(&mut reply, "data") {
            Value::String(data) if !data.is_empty() => Ok(data.into_owned()),
            _ => Err(ToolError::new("The tab could not be captured")),
        }
    }

    fn zoom(&self) -> Answer {
        let region = self.call.arguments.get("region").and_then(Value::as_array);
        let side = |at: usize| region.and_then(|r| r.get(at)?.as_f64());
        let (Some(x0), Some(y0), Some(x1), Some(y1)) = (side(0), side(1), side(2), side(3)) else {
            return Err(ToolError::new("region is (x0, y0, x1, y1)"));
        };
        if x1 <= x0 || y1 <= y0 {
            return Err(ToolError::new("Could not capture that region"));
        }
        let shot = self.capture(true, Some([x0, y0, x1 - x0, y1 - y0]))?;
        Ok(vec![Content::Image(shot, "image/png")])
    }

    fn screenshot(&self) -> Answer {
        let call = self.call;
        if call.flag("fullPage") || call.text("ref").is_some() || call.text("selector").is_some() {
            return Err(ToolError::new(
                "fullPage and element screenshots are not available yet: take the viewport",
            ));
        }
        let path = call.text("savePath").filter(|path| !path.is_empty());
        let png = |path: &str| {
            let end = Path::new(path).extension().unwrap_or_default();
            end.eq_ignore_ascii_case("png") && path.starts_with('/')
        };
        if path.is_some_and(|path| !png(path)) {
            return Err(ToolError::new(
                "savePath is an absolute path ending in .png",
            ));
        }
        let shot = self.capture(call.flag("fullResolution"), None)?;
        let Some(path) = path else {
            return Ok(vec![Content::Image(shot, "image/png")]);
        };
        let bytes = unbase64(&shot);
        let write = || {
            if let Some(folder) = Path::new(path).parent() {
                fs::create_dir_all(folder)?;
            }
            fs::write(path, &bytes)
        };
        write().map_err(|error| ToolError::new(error.to_string()))?;
        let side = |at: usize| {
            let side = bytes.get(at..at + 4).and_then(|side| side.try_into().ok());
            side.map_or(0, u32::from_be_bytes)
        };
        let (width, height) = (side(16), side(20));
        Content::text(format!("Saved a {width}x{height} screenshot to {path}"))
    }
}

pub(super) fn unbase64(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut held) = (0_u32, 0);
    for byte in text.bytes() {
        let digit = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        };
        bits = bits << 6 | u32::from(digit);
        held += 6;
        if held >= 8 {
            held -= 8;
            out.push((bits >> held & 0xFF) as u8);
        }
    }
    out
}

#[test]
fn a_chord_names_the_key_a_keyboard_sends() {
    let press = |token| chord(token).map(|p| (p.key, p.code, p.modifiers, p.text, p.command));
    let typed = |key: &str, code: &str, modifiers, text: Option<&str>, command| {
        Some((
            key.to_owned(),
            code.to_owned(),
            modifiers,
            text.map(str::to_owned),
            command,
        ))
    };
    assert_eq!(press("cmd+a"), typed("a", "KeyA", META, None, "selectAll"));
    assert_eq!(press("shift+a"), typed("A", "KeyA", SHIFT, Some("A"), ""));
    assert_eq!(
        press("cmd+shift+z"),
        typed("z", "KeyZ", META | SHIFT, None, "redo")
    );
    assert_eq!(
        press("shift+left"),
        typed(
            "ArrowLeft",
            "ArrowLeft",
            SHIFT,
            None,
            "moveLeftAndModifySelection"
        )
    );
    assert_eq!(press("cmd++"), typed("+", "", META, None, ""));
    assert_eq!(press("F5"), typed("F5", "F5", 0, None, ""));
    assert_eq!(press("space"), typed(" ", "Space", 0, Some(" "), ""));
    assert_eq!(press("hyper+a"), None);
    assert!(presses_enter("key", "tab cmd+Return") && presses_enter("type", "a\n"));
    assert!(!presses_enter("type", "enter"));
}

#[test]
fn base64_goes_both_ways() {
    for text in ["", "a", "ab", "abc", "abcd"] {
        assert_eq!(unbase64(&page::base64(text.as_bytes())), text.as_bytes());
    }
    assert_eq!(page::base64(b"abcd"), "YWJjZA==");
}
