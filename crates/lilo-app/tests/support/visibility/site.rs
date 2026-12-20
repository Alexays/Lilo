use super::{Browser, Result, Value, WindowApp, json, layout::check_zoom};

/// A second document changes the same site's zoom while the original is frozen.
pub fn check(b: &Browser<'_>, app: &WindowApp, url: &str, initial: u32) -> Result<()> {
    let first = b.view().unwrap();
    b.command(
        "createTab",
        &json::parse(&format!(r#"{{"url":"{url}second#metrics"}}"#))?,
    )?;
    assert_ne!(b.view(), Some(first));
    check_zoom(b, app, initial, 110);
    b.command("zoomIn", &Value::Null)?;
    check_zoom(b, app, initial, 120);
    b.command("closeTab", &Value::Null)?;
    assert_eq!(b.view(), Some(first));
    check_zoom(b, app, initial, 120);
    b.command("resetZoomLevel", &json::parse(br#"{"host":"127.0.0.1"}"#)?)?;
    check_zoom(b, app, initial, 100);
    Ok(())
}
