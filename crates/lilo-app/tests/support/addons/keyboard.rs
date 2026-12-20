use super::{Browser, Result, Value, WAIT, WindowApp};
use stitch_sdk::ViewHandle;

pub(super) fn fixture(path: &std::path::Path, name: &str) -> Result<()> {
    use std::fs;
    fs::write(path.join("index.html"), "<script src=key.js></script>")?;
    let script = format!("document.onkeydown=e=>document.title=e.key;document.title='{name}'");
    fs::write(path.join("key.js"), script)?;
    Ok(())
}

pub(super) fn check(
    browser: &Browser<'_>,
    app: &WindowApp,
    tab: ViewHandle,
    surface: ViewHandle,
) -> Result<()> {
    assert_eq!(browser.view(), Some(tab));
    let window = browser.window();
    let key = || window.dispatch_ui_key_text(browser.child(), 0, "a");
    let edits = || super::super::frame(tab) / 1_000_000;
    let name = surface.state()?.title().to_owned();
    let before = edits();
    key()?;
    assert!(
        app.run_until(WAIT, || surface.state().is_ok_and(|s| s.title() == "a")),
        "new extension surface did not receive the first key"
    );
    assert_eq!(edits(), before, "extension key leaked to page");
    browser.command("closeTab", &Value::Null)?;
    assert!(browser.extension_view().is_none());
    assert_eq!(browser.view(), Some(tab));
    key()?;
    assert!(
        app.run_until(WAIT, || edits() == before + 1),
        "after closing {name}, expected one textarea edit, before={before} after={}",
        edits()
    );
    Ok(())
}
