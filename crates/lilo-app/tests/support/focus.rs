use super::{Browser, Result, Value, WAIT, WindowApp, json};
use crate::payload;
use lilo_store::tabs::Id;
use std::time::Duration;

pub fn exercise(b: &Browser<'_>, app: &WindowApp, url: &str) -> Result<Id> {
    let first = b.active().unwrap();
    let view = b.view().unwrap();
    let settle = |ms| app.run_until(Duration::from_millis(ms), || false);
    let key = |code, text: &str| b.window().dispatch_ui_key_text(b.child(), code, text);
    super::click_and_type(b, app, view, 0.7)?;
    let frame = || super::frame(view);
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
    assert!(app.run_until(WAIT, edited), "Escape lost page focus");
    b.command("createTab", &json::parse(&format!(r#"{{"url":"{url}"}}"#))?)?;
    let next = b.view().unwrap();
    assert_ne!(next, view);
    let title = |want: &str| app.run_until(WAIT, || next.state().is_ok_and(|s| s.title() == want));
    assert!(title("Loaded"));
    key(0, "a")?;
    assert!(title("a"), "new tab did not receive keys");
    settle(150);
    let paused = frame();
    settle(300);
    assert_eq!(frame(), paused, "hidden page animated");
    let second = b.active().unwrap();
    assert_ne!(first, second);
    let select = payload("id", first);
    b.command("switchTab", &select)?;
    b.command("switchTab", &select)?;
    assert_eq!(b.view(), Some(view));
    let resumed = || frame() > paused;
    assert!(app.run_until(WAIT, resumed), "page stayed frozen");
    key(0, "a")?;
    let restored = || frame() >= 3_000_000;
    assert!(app.run_until(WAIT, restored), "switch lost field focus");
    Ok(second)
}
