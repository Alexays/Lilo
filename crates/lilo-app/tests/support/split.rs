use super::{Browser, Result, WAIT, WindowApp, frame, json};
use crate::payload;
use lilo_core::page;
use std::time::Duration;

pub fn exercise(b: &Browser<'_>, app: &WindowApp, url: &str) -> Result<()> {
    let first = b.active().unwrap();
    let left = b.view().unwrap();
    let data = format!(r#"{{"url":"{url}pane","side":"right"}}"#);
    b.command("splitURL", &json::parse(&data)?)?;
    let second = b.active().unwrap();
    assert_ne!(first, second, "new pane was not selected");
    super::loaded(b, app, "/pane", "Loaded");
    let right = b.view().unwrap();
    assert_ne!(left, right);
    let click = |fraction| {
        let (w, h) = b.window().content_size();
        b.window()
            .dispatch_ui_mouse_click(b.child(), w * fraction, h * 0.5)
    };
    click(0.85)?;
    assert!(
        app.run_until(WAIT, || frame(right) > 1),
        "right pane missed the press"
    );
    click(0.42)?;
    assert!(
        app.run_until(WAIT, || frame(left) > 1),
        "left pane missed the press"
    );
    assert!(
        app.run_until(WAIT, || b.active() == Some(first)),
        "pane focus did not follow the click"
    );
    assert_eq!(b.view(), Some(left));
    let before = frame(right);
    b.window().dispatch_ui_key_text(b.child(), 0, "a")?;
    assert!(app.run_until(WAIT, || frame(left) >= 1_000_000 && frame(right) > before));
    assert!(frame(right) < 1_000_000);
    b.command("switchTab", &payload("id", second))?;
    assert_eq!(b.view(), Some(right));
    b.command("closeTab", &payload("id", second))?;
    assert_eq!(b.view(), Some(left));
    assert!(page::view(second).is_none());
    app.run_until(Duration::from_millis(150), || false);
    click(0.85)?;
    let count = frame(left) / 1_000_000;
    b.window().dispatch_ui_key_text(b.child(), 0, "a")?;
    assert!(
        app.run_until(WAIT, || frame(left) / 1_000_000 > count),
        "remaining pane did not expand"
    );
    Ok(())
}
