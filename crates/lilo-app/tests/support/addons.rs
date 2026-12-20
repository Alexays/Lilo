use super::{Browser, Result, Value, WAIT, WindowApp, json};
use std::{fs, path::Path};

pub fn exercise(browser: &Browser<'_>, app: &WindowApp, dir: &Path) -> Result<()> {
    let tab = browser.view().unwrap();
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
    for (name, entry) in [
        ("Popup", r#""action":{"default_popup":"index.html"}"#),
        (
            "Panel",
            r#""permissions":["sidePanel"],"side_panel":{"default_path":"index.html"}"#,
        ),
    ] {
        let path = dir.join(name);
        fs::create_dir(&path)?;
        fs::write(
            path.join("manifest.json"),
            format!(r#"{{"manifest_version":3,"name":"{name}","version":"1.0",{entry}}}"#),
        )?;
        fs::write(
            path.join("index.html"),
            format!("<title>{name}</title><button>OK</button>"),
        )?;
        let id = browser.load_unpacked(&path)?;
        assert!(
            app.run_until(WAIT, || browser.extension_ready(&id)),
            "extension load failed for {name}"
        );
        let request = format!(r#"{{"id":"{id}"}}"#);
        browser.command("openExtensionPopup", &json::parse(&request)?)?;
        let surface = browser.extension_view().expect("missing extension surface");
        assert!(app.run_until(WAIT, || surface.state().is_ok_and(|s| s.title() == name)));
        assert!(surface.state()?.url().starts_with("chrome-extension://"));
        assert_eq!(browser.view(), Some(tab));
        browser.command("closeExtensionSurface", &Value::Null)?;
        assert!(browser.extension_view().is_none());
        assert_eq!(browser.view(), Some(tab));
    }
    Ok(())
}
