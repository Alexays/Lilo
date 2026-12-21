mod keyboard;
pub mod relaunch;
use super::{Browser, Result, Value, WAIT, WindowApp, json};
use std::{fs, path::Path};

pub fn exercise(browser: &Browser<'_>, app: &WindowApp, dir: &Path) -> Result<()> {
    browser.command("openExtensionPopup", &json::parse(br#"{"id":"unknown"}"#)?)?;
    assert!(browser.extension_view().is_none());
    let restricted = dir.join("Restricted");
    fs::create_dir(&restricted)?;
    for request in [
        r#""host_permissions":["https://example.com/*"]"#,
        r#""permissions":["activeTab"]"#,
        r#""content_scripts":[{"matches":["<all_urls>"],"js":["test.js"]}]"#,
    ] {
        fs::write(
            restricted.join("manifest.json"),
            format!(
                r#"{{"manifest_version":3,"name":"Restricted","version":"1.0","action":{{"default_popup":"index.html"}},{request}}}"#
            ),
        )?;
        assert!(browser.load_unpacked(&restricted).is_err());
    }
    relaunch::install(browser, app, dir)?;
    relaunch::surfaces(browser, app, false)?;
    relaunch::change(dir)
}
