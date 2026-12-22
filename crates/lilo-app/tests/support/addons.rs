mod commands;
mod keyboard;
pub mod relaunch;
use super::{Browser, Result, Value, WAIT, WindowApp, json};
use std::{fs, path::Path};

pub fn exercise(browser: &Browser, app: &WindowApp, dir: &Path) -> Result<()> {
    browser.command("openExtensionPopup", &json::parse(br#"{"id":"unknown"}"#)?)?;
    assert!(browser.extension_view().is_none());
    let old = dir.join("Old");
    fs::create_dir(&old)?;
    fs::write(
        old.join("manifest.json"),
        r#"{"manifest_version":2,"name":"Old","version":"1.0"}"#,
    )?;
    assert!(browser.load_unpacked(&old).is_err());
    relaunch::install(browser, app, dir)?;
    relaunch::surfaces(browser, app, false)?;
    commands::exercise(browser, app, dir)?;
    relaunch::change(dir)
}
