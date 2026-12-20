pub mod address;
pub mod layout;
mod resize;
mod shell;
mod site;
use super::{Browser, Result, Value, WAIT, WindowApp, json};
use crate::payload;

pub fn exercise(browser: &Browser<'_>, app: &WindowApp, url: &str) -> Result<()> {
    let first = browser.active().unwrap();
    browser.command(
        "createTab",
        &json::parse(&format!(r#"{{"url":"{url}#metrics"}}"#))?,
    )?;
    let view = browser.view().unwrap();
    let initial = layout::check(browser, app, view)?;
    browser.command("zoomIn", &Value::Null)?;
    layout::check_zoom(browser, app, initial, 110);
    resize::exercise(browser, app, first, initial)?;
    site::check(browser, app, url, initial)?;
    address::check(browser, app, url)?;
    browser.command("closeTab", &Value::Null)?;
    assert_eq!(browser.active(), Some(first));
    Ok(())
}
