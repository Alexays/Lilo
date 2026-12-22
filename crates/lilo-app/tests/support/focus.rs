use super::{Browser, Result, Value, WAIT, WindowApp, json};
use crate::payload;
use lilo_store::tabs::Id;
use std::time::Duration;

pub fn exercise(b: &Browser, app: &WindowApp, url: &str) -> Result<Id> {
    let (first, view) = (b.active().unwrap(), b.view().unwrap());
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
    b.command("address", &Value::Null)?;
    settle(350);
    b.command("focusPage", &Value::Null)?;
    key(0, "a")?;
    let edited = || frame() >= 3_000_000;
    assert!(app.run_until(WAIT, edited), "the address kept the keys");
    b.command("createTab", &json::parse(&format!(r#"{{"url":"{url}"}}"#))?)?;
    let (second, next) = (b.active().unwrap(), b.view().unwrap());
    assert_ne!(next, view);
    let title = |want: &str| app.run_until(WAIT, || next.state().is_ok_and(|s| s.title() == want));
    assert!(title("Loaded"));
    key(0, "a")?;
    assert!(title("a"), "new tab did not receive keys");
    let frozen = || {
        settle(150);
        let at = frame();
        settle(300);
        assert_eq!(frame(), at, "hidden page animated");
        at
    };
    let resume = |at| -> Result<()> {
        assert_eq!(b.view(), Some(view));
        assert!(app.run_until(WAIT, || frame() > at), "page stayed frozen");
        key(0, "a")?;
        let edited = || frame() / 1_000_000 == at / 1_000_000 + 1;
        assert!(app.run_until(WAIT, edited), "lost field focus");
        Ok(())
    };
    assert_ne!(first, second);
    let paused = frozen();
    assert!(b.window().ui_page_visible(b.child())?);
    let select = payload("id", first);
    b.command("switchTab", &select)?;
    b.command("switchTab", &select)?;
    resume(paused)?;
    b.window().hide();
    let hidden = frozen();
    assert!(!b.window().ui_page_visible(b.child())?);
    b.window().focus();
    resume(hidden)?;
    assert!(b.window().ui_page_visible(b.child())?);
    Ok(second)
}
