use super::{Browser, Result, Value, WAIT, WindowApp, layout, payload};
use std::time::Duration;

pub(super) fn palette(browser: &Browser<'_>, app: &WindowApp, query: &str) -> Result<()> {
    browser.command("address", &Value::Null)?;
    app.run_until(Duration::from_millis(350), || false);
    let key = |code, text: &str| {
        browser
            .window()
            .dispatch_ui_key_text(browser.child(), code, text)
    };
    for ch in query.chars() {
        key(0, &ch.to_string())?;
    }
    app.run_until(Duration::from_millis(200), || false);
    key(36, "\r").map_err(Into::into)
}

pub(super) fn check(browser: &Browser<'_>, app: &WindowApp) -> Result<()> {
    let tab = browser.active().unwrap();
    let view = browser.view().unwrap();
    palette(browser, app, ":settings")?;
    let settle = |ms| app.run_until(Duration::from_millis(ms), || false);
    settle(600);
    let frozen = layout::metrics(view).unwrap();
    settle(500);
    let covered = layout::metrics(view);
    browser.command("closeTab", &Value::Null)?;
    assert_eq!(
        browser.active(),
        Some(tab),
        "Cmd+W closed the tab behind Settings"
    );
    assert_eq!(covered, Some(frozen), "covered page ran timers");
    assert!(app.run_until(WAIT, || browser.view() == Some(view)
        && layout::metrics(view).is_some_and(|(_, ticks)| ticks > frozen.1)));
    palette(browser, app, ":settings")?;
    assert!(app.run_until(WAIT, || browser.view().is_none()));
    browser.command(
        "createTab",
        &stitch_sdk::json::parse(br#"{"url":"about:blank"}"#)?,
    )?;
    assert!(app.run_until(WAIT, || browser.view().is_some_and(|v| v != view)));
    let other = browser.active().unwrap();
    browser.command("switchTab", &payload("id", tab))?;
    assert_eq!(browser.view(), Some(view));
    browser.command("closeTab", &payload("id", other))?;
    Ok(())
}
