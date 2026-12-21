use super::{Browser, Result, payload};
use lilo_store::tabs::{Field, Tabs};
use std::path::Path;

pub fn bookmark_redirect(browser: &Browser<'_>, dir: &Path) -> Result<()> {
    let id = browser.active().unwrap();
    let request = payload("id", id);
    let state = browser.view().unwrap().state()?;
    let check = |url, title| -> Result<()> {
        lilo_store::drain();
        let tabs = Tabs::open(dir, 0)?;
        let saved = tabs.node(id).unwrap().tab().unwrap();
        assert_eq!(saved.get(url), Some(state.url()));
        assert_eq!(saved.get(title), Some(state.title()));
        Ok(())
    };
    check(Field::Url, Field::Title)?;
    browser.command("bookmarkTab", &request)?;
    check(Field::HomeUrl, Field::HomeTitle)?;
    browser.command("unbookmarkTab", &request)
}
