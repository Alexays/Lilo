use super::{Browser, Result, Value, WAIT, WindowApp, json, layout};
use std::time::Duration;

/// A second document changes the same site's zoom while the original is frozen.
pub fn check(b: &Browser<'_>, app: &WindowApp, url: &str, initial: u32) -> Result<()> {
    let first = b.view().unwrap();
    b.command(
        "createTab",
        &json::parse(&format!(r#"{{"url":"{url}second#metrics"}}"#))?,
    )?;
    let width = || layout::width(b);
    assert!(app.run_until(WAIT, || width().is_some_and(|w| w < initial)));
    app.run_until(Duration::from_millis(250), || false);
    let inherited = width().unwrap();
    b.command("zoomIn", &Value::Null)?;
    assert!(app.run_until(WAIT, || width().is_some_and(|w| w < inherited)));
    let enlarged = width().unwrap();
    b.command("closeTab", &Value::Null)?;
    assert_eq!(b.view(), Some(first));
    assert!(
        app.run_until(WAIT, || width() == Some(enlarged)),
        "frozen tab kept its own zoom instead of the site's"
    );
    b.command("resetZoomLevel", &json::parse(br#"{"host":"127.0.0.1"}"#)?)?;
    assert!(
        app.run_until(WAIT, || width() == Some(initial)),
        "settings did not reset the live document"
    );
    Ok(())
}
