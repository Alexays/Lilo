use super::{Browser, Result, Value, WAIT, WindowApp};
use stitch_sdk::ViewHandle;

pub(super) fn fixture(path: &std::path::Path, name: &str) -> Result<()> {
    use std::fs;
    fs::write(
        path.join("index.html"),
        format!("<title>{name}</title><script src=key.js></script>"),
    )?;
    fs::write(
        path.join("key.js"),
        "document.onkeydown=e=>document.title=e.key",
    )?;
    Ok(())
}

pub(super) fn check(
    browser: &Browser<'_>,
    app: &WindowApp,
    tab: ViewHandle,
    surface: ViewHandle,
) -> Result<()> {
    assert_eq!(browser.view(), Some(tab));
    let key = || {
        browser
            .window()
            .dispatch_ui_key_text(browser.child(), 0, "a")
    };
    browser.command("focusExtensionSurface", &Value::Null)?;
    let edits = || super::super::frame(tab) / 1_000_000;
    let before = edits();
    key()?;
    assert!(
        app.run_until(WAIT, || surface.state().is_ok_and(|s| s.title() == "a")),
        "focused extension did not receive input"
    );
    assert_eq!(edits(), before, "extension key leaked to page");
    browser.command("closeTab", &Value::Null)?;
    assert!(browser.extension_view().is_none());
    assert_eq!(browser.view(), Some(tab));
    key()?;
    assert!(
        app.run_until(WAIT, || edits() == before + 1),
        "closing the extension did not restore textarea focus"
    );
    Ok(())
}
