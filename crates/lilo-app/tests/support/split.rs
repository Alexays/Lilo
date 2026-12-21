use super::{Browser, Result, WAIT, WindowApp, frame, json};
use crate::payload;
use lilo_core::page;
use std::time::Duration;

pub fn exercise(b: &Browser<'_>, app: &WindowApp, url: &str, dir: &std::path::Path) -> Result<()> {
    let original = b.active();
    b.command(
        "createTab",
        &json::parse(&format!(r#"{{"url":"{url}left"}}"#))?,
    )?;
    super::loaded(b, app, "/left", "Loaded");
    let first = b.active().unwrap();
    let left = b.view().unwrap();
    let data = format!(r#"{{"url":"{url}pane","side":"right"}}"#);
    b.command("splitURL", &json::parse(&data)?)?;
    let second = b.active().unwrap();
    assert_ne!(first, second, "new pane was not selected");
    super::loaded(b, app, "/pane", "Loaded");
    let right = b.view().unwrap();
    assert_ne!(left, right);
    crate::restore::checkpoint::snapshot::panes::restart(b, dir, first, second)?;
    let before = super::click_and_type(b, app, right, 0.85)?;
    super::click_and_type(b, app, left, 0.42)?;
    assert!(app.run_until(WAIT, || b.active() == Some(first) && frame(right) > before));
    assert_eq!(b.view(), Some(left));
    assert_eq!(frame(right) / 1_000_000, 1);
    b.command("switchTab", &payload("id", second))?;
    assert_eq!(b.view(), Some(right));
    b.command("closeTab", &payload("id", second))?;
    assert_eq!(b.view(), Some(left));
    assert!(page::view(second).is_none());
    app.run_until(Duration::from_millis(150), || false);
    let (w, h) = b.window().content_size();
    b.window()
        .dispatch_ui_mouse_click(b.child(), w * 0.85, h * 0.5)?;
    assert!(
        app.run_until(WAIT, || frame(left) >= 1_200_000),
        "remaining pane did not expand"
    );
    b.window().dispatch_ui_key_text(b.child(), 0, "a")?;
    assert!(app.run_until(WAIT, || frame(left) >= 2_200_000));
    b.command("closeTab", &payload("id", first))?;
    assert_eq!(b.active(), original);
    Ok(())
}
