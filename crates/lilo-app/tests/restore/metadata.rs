use super::{Browser, Result, WindowApp, payload};
use lilo_store::tabs::{Field, Tabs};
use std::path::Path;

pub fn bookmark_redirect(browser: &Browser<'_>, app: &WindowApp, dir: &Path) -> Result<()> {
    let id = browser.active().unwrap();
    let request = payload("id", id);
    let check = |url, title| -> Result<()> {
        let state = browser.view().unwrap().state()?;
        lilo_store::drain();
        let tabs = Tabs::open(dir, 0)?;
        let saved = tabs.node(id).unwrap().tab().unwrap();
        assert_eq!(saved.get(url), Some(state.url()));
        assert_eq!(saved.get(title), Some(state.title()));
        Ok(())
    };
    check(Field::Url, Field::Title)?;
    browser
        .window()
        .dispatch_ui_key_text(browser.child(), 0, "a")?;
    crate::support::loaded(browser, app, "/final", "a");
    check(Field::Url, Field::Title)?;
    browser.command("bookmarkTab", &request)?;
    check(Field::HomeUrl, Field::HomeTitle)?;
    browser.command("unbookmarkTab", &request)
}
