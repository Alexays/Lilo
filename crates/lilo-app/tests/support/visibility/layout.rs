use super::{Browser, Result, Value, WAIT, WindowApp};
use std::time::Duration;
use stitch_sdk::ViewHandle;

pub(super) fn metrics(view: ViewHandle) -> Option<(u32, u32)> {
    let state = view.state().ok()?;
    let (width, ticks) = state.title().split_once(':')?;
    Some((width.parse().ok()?, ticks.parse().ok()?))
}

pub(super) fn check(browser: &Browser<'_>, app: &WindowApp, view: ViewHandle) -> Result<u32> {
    let width = || metrics(view).map(|(width, _)| width);
    let (window, _) = browser.window().content_size();
    assert!(app.run_until(WAIT, || {
        width().is_some_and(|w| f64::from(w) < window - 150.)
    }));
    let initial = width().unwrap();
    let move_tabs = |edge: &str| -> Result<()> {
        browser.command("address", &Value::Null)?;
        app.run_until(Duration::from_millis(350), || false);
        let key = |code, text: &str| {
            browser
                .window()
                .dispatch_ui_key_text(browser.child(), code, text)
        };
        for ch in format!(":tabs {edge}").chars() {
            key(0, &ch.to_string())?;
        }
        app.run_until(Duration::from_millis(200), || false);
        key(36, "\r").map_err(Into::into)
    };
    move_tabs("top")?;
    assert!(
        app.run_until(WAIT, || width().is_some_and(|w| w > initial + 150)),
        "moving the strip to the top did not expand the page"
    );
    assert_eq!(browser.view(), Some(view));
    move_tabs("left")?;
    assert!(
        app.run_until(WAIT, || width() == Some(initial)),
        "returning the sidebar did not restore the page width"
    );
    assert_eq!(browser.view(), Some(view));
    Ok(initial)
}
