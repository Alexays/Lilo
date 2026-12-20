mod layout;
mod resize;
mod shell;
mod site;
use super::{Browser, Result, Value, WAIT, WindowApp, json};
use crate::payload;
use std::time::Duration;

pub fn exercise(browser: &Browser<'_>, app: &WindowApp, url: &str) -> Result<()> {
    let first = browser.active().unwrap();
    browser.command(
        "createTab",
        &json::parse(&format!(r#"{{"url":"{url}#metrics"}}"#))?,
    )?;
    let view = browser.view().unwrap();
    let metrics = || layout::metrics(view);
    let settle = |ms| app.run_until(Duration::from_millis(ms), || false);
    let initial = layout::check(browser, app, view)?;
    browser.command("zoomIn", &Value::Null)?;
    assert!(app.run_until(WAIT, || metrics().is_some_and(|(width, _)| width < initial)));
    settle(200);
    let zoomed = metrics().unwrap().0;
    resize::exercise(browser, app, first, zoomed)?;
    site::check(browser, app, url, initial)?;
    browser.command("closeTab", &Value::Null)?;
    assert_eq!(browser.active(), Some(first));
    Ok(())
}
