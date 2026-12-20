use super::{Browser, Result, Value, WAIT, WindowApp, json};
use std::time::Duration;

/// A second document changes the same site's zoom while the original is frozen.
pub fn check(browser: &Browser<'_>, app: &WindowApp, url: &str, initial: u32) -> Result<()> {
    let first = browser.view().unwrap();
    browser.command(
        "createTab",
        &json::parse(&format!(r#"{{"url":"{url}second#metrics"}}"#))?,
    )?;
    let second = browser.view().unwrap();
    let width = |view: stitch_sdk::ViewHandle| {
        let state = view.state().ok()?;
        state.title().split_once(':')?.0.parse::<u32>().ok()
    };
    assert!(app.run_until(WAIT, || width(second).is_some_and(|w| w < initial)));
    app.run_until(Duration::from_millis(250), || false);
    let inherited = width(second).unwrap();
    browser.command("zoomIn", &Value::Null)?;
    assert!(app.run_until(WAIT, || width(second).is_some_and(|w| w < inherited)));
    let enlarged = width(second).unwrap();
    browser.command("closeTab", &Value::Null)?;
    assert_eq!(browser.view(), Some(first));
    assert!(
        app.run_until(WAIT, || width(first) == Some(enlarged)),
        "frozen tab kept its own zoom instead of the site's"
    );
    browser.command("resetZoomLevel", &json::parse(br#"{"host":"127.0.0.1"}"#)?)?;
    assert!(
        app.run_until(WAIT, || width(first) == Some(initial)),
        "settings did not reset the live document"
    );
    Ok(())
}
