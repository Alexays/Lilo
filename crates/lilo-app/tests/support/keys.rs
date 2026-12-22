//! The keys the app hears before its menus: ⌘ over a link, a shortcut being recorded, and the switcher held open.
use super::{
    Browser, Result, WindowApp,
    around::{Heard, on, press, run, text},
    loaded,
};
use std::time::Duration;
use stitch_sdk::{
    Context,
    json::Value,
    window::{ALT, CONTROL, KeyEvent, META, SHIFT},
};

/// The keys of an action in Settings' list, as shown.
fn keys(event: &Value<'_>, id: &str) -> Vec<String> {
    let groups = event.get("groups").and_then(Value::as_array).unwrap();
    let mut items = groups
        .iter()
        .flat_map(|group| group.get("items").and_then(Value::as_array).unwrap());
    let item = items.find(|item| text(item, "id") == id).unwrap();
    let keys = item.get("keys").and_then(Value::as_array).unwrap();
    keys.iter()
        .map(|key| key.as_str().unwrap().into())
        .collect()
}

pub fn exercise(b: &Browser, app: &WindowApp, url: &str) -> Result<()> {
    let first = b.active().unwrap();
    let mut tabs = vec![first];
    for path in ["/keys1", "/keys2", "/keys3"] {
        run(
            b,
            "createTab",
            &format!(r#"{{"url":"{url}{}"}}"#, &path[1..]),
        )?;
        loaded(b, app, path, "Loaded");
        tabs.push(b.active().unwrap());
    }
    let release = || b.press(&KeyEvent::Modifiers(0));
    // The interface moves its selection as the keys come: two back from the tab on screen, then the one before.
    b.choose("recentNext");
    assert!(b.press(&press("Tab", CONTROL)), "the page gets the key");
    assert!(!release());
    loaded(b, app, "/keys1", "Loaded");
    assert_eq!(b.active(), Some(tabs[1]));
    b.choose("recentNext");
    for (key, modifiers) in [
        ("ArrowDown", CONTROL),
        ("ArrowUp", CONTROL),
        ("Tab", CONTROL),
        ("Tab", CONTROL | SHIFT),
        ("x", CONTROL),
    ] {
        assert!(b.press(&press(key, modifiers)), "{key}");
    }
    assert!(b.press(&press("Enter", CONTROL)));
    loaded(b, app, "/keys3", "Loaded");
    assert_eq!(b.active(), Some(tabs[3]));
    b.choose("recentNext");
    assert!(b.press(&press("Escape", CONTROL)));
    app.run_until(Duration::from_millis(400), || false);
    assert_eq!(b.active(), Some(tabs[3]), "cancelled");

    let context = Context::new()?;
    let heard = Heard::new(app, &context, 1)?;
    let by = |event: &Value<'_>| event.get("by").and_then(Value::as_i64);
    b.choose("recentNext");
    heard.hears("tabSwitcherOpened", |_| true);
    b.press(&press("Tab", CONTROL));
    heard.hears("tabSwitcherMoved", |event| by(event) == Some(1));
    b.press(&press("Tab", CONTROL | SHIFT));
    heard.hears("tabSwitcherMoved", |event| by(event) == Some(-1));
    // A key without them means that their release went unheard: it goes on to the page.
    assert!(!b.press(&press("a", 0)));
    heard.hears("tabSwitcherClosed", |event| on(event, "commit"));
    b.choose("recentPrevious");
    b.press(&press("Escape", CONTROL));
    heard.hears("tabSwitcherClosed", |event| !on(event, "commit"));

    // ⌘ alone, told once for each change.
    release();
    heard.rest();
    let down = |modifiers| b.press(&KeyEvent::Modifiers(modifiers));
    assert!(!down(META) && !down(META | SHIFT) && !b.press(&press("c", META)));
    heard.hears("commandKeyChanged", |event| on(event, "down"));
    assert!(!down(0));
    let up = heard.hears("commandKeyChanged", |_| true);
    assert!(!on(&up, "down"), "told twice that it is down");

    // A key that types is waited out, one another action has is refused, and Escape changes nothing.
    let record = || run(b, "recordShortcut", r#"{"id":"tab.duplicate"}"#);
    record()?;
    assert!(b.press(&press("d", 0)) && !down(CONTROL));
    assert!(b.press(&press("t", META)));
    let refused = heard.hears("shortcutConflict", |event| text(event, "combo") == "⌘t");
    assert_eq!(text(&refused, "owner"), "New Tab");
    assert!(!b.press(&press("7", CONTROL | ALT)), "still recording");
    let recorded = |key: &str, modifiers| {
        record().unwrap();
        assert!(b.press(&press(key, modifiers)));
        let event = heard.hears("shortcutsLoaded", |_| true);
        keys(&event, "tab.duplicate")
    };
    assert_eq!(recorded("7", CONTROL | ALT), ["⌃⌥7"]);
    heard.hears("shortcutKeys", |event| {
        text(event.get("keys").unwrap(), "tab.duplicate") == "⌃⌥7"
    });
    assert_eq!(recorded("Escape", 0), ["⌃⌥7"]);
    assert_eq!(recorded("Backspace", 0), [""; 0]);
    record()?;
    run(b, "recordShortcut", "{}")?;
    assert!(
        !b.press(&press("8", CONTROL | ALT)),
        "the recording goes on"
    );

    // The presets, and the order of ⌃⇥.
    let preset = |name: &str| {
        let preset = format!(r#"{{"preset":"{name}"}}"#);
        run(b, "applyShortcutPreset", &preset).unwrap();
        heard.hears("shortcutsLoaded", |_| true)
    };
    let arc = preset("arc");
    assert_eq!(keys(&arc, "tab.pin"), ["⌘D"]);
    assert_eq!(keys(&arc, "sidebar.toggle"), ["⌘S"]);
    let lilo = preset("lilo");
    assert!(keys(&lilo, "tab.pin").is_empty());
    assert_eq!(text(&lilo, "controlTabOrder"), "recent");
    drop(heard);
    for tab in tabs.drain(1..) {
        b.command("closeTab", &crate::payload("id", tab))?;
    }
    b.command("switchToRecentTab", &crate::payload("id", first))
}
