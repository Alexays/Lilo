pub mod address;
pub mod layout;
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
    let initial = layout::check(browser, app, view)?;
    browser.command("zoomIn", &Value::Null)?;
    assert!(app.run_until(WAIT, || metrics().is_some_and(|(width, _)| width < initial)));
    app.run_until(Duration::from_millis(200), || false);
    resize::exercise(browser, app, first, metrics().unwrap().0)?;
    site::check(browser, app, url, initial)?;
    address::check(browser, app, url)?;
    browser.command("closeTab", &Value::Null)?;
    assert_eq!(browser.active(), Some(first));
    Ok(())
}
