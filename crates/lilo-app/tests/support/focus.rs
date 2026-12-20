use super::{Browser, Result, Value, WAIT, WindowApp, json};
use lilo_core::handler::tabs::format_id;
use lilo_store::tabs::Id;
use std::time::Duration;

pub fn exercise(b: &Browser<'_>, app: &WindowApp, url: &str) -> Result<Id> {
    let first = b.active().unwrap();
    let view = b.view().unwrap();
    let settle = |ms| app.run_until(Duration::from_millis(ms), || false);
    let key = |code, text: &str| b.window().dispatch_ui_key_text(b.child(), code, text);
    let (w, h) = b.window().content_size();
    settle(300);
    b.window()
        .dispatch_ui_mouse_click(b.child(), w * 0.7, h * 0.5)?;
    let frame = || super::frame(view);
    assert!(app.run_until(WAIT, || frame() > 1), "click missed page");
    key(0, "a")?;
    assert!(
        app.run_until(WAIT, || frame() >= 1_000_000),
        "click did not focus the textarea"
    );
    b.command("address", &Value::Null)?;
    settle(350);
    key(0, "a")?;
    let edited = || frame() >= 2_000_000;
    assert!(
        !app.run_until(Duration::from_millis(150), edited),
        "address input leaked"
    );
    key(53, "\u{1b}")?;
    settle(150);
    key(0, "a")?;
    assert!(
        app.run_until(WAIT, edited),
        "Escape did not restore page input"
    );
    b.command("createTab", &json::parse(&format!(r#"{{"url":"{url}"}}"#))?)?;
    let next = b.view().unwrap();
    assert_ne!(next, view);
    assert!(app.run_until(WAIT, || next.state().is_ok_and(|s| s.title() == "Loaded")));
    key(0, "a")?;
    assert!(
        app.run_until(WAIT, || next.state().is_ok_and(|s| s.title() == "a")),
        "new tab did not receive keys"
    );
    settle(150);
    let paused = frame();
    settle(300);
    assert_eq!(frame(), paused, "hidden page animated");
    let second = b.active().unwrap();
    assert_ne!(first, second);
    let select = |id| format!(r#"{{"id":"{}"}}"#, format_id(id));
    b.command("switchTab", &json::parse(&select(first))?)?;
    b.command("switchTab", &json::parse(&select(first))?)?;
    assert_eq!(b.view(), Some(view));
    assert!(
        app.run_until(WAIT, || frame() > paused),
        "page stayed frozen"
    );
    key(0, "a")?;
    assert!(
        app.run_until(WAIT, || frame() >= 3_000_000),
        "switch did not restore textarea focus"
    );
    Ok(second)
}
