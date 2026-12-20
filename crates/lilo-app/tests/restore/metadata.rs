use super::{Browser, Result, payload};
use lilo_store::tabs::{Field, Tabs};
use std::path::Path;

pub fn bookmark_redirect(browser: &Browser<'_>, dir: &Path) -> Result<()> {
    let id = browser.active().unwrap();
    let request = payload("id", id);
    let state = browser.view().unwrap().state()?;
    assert!(state.url().ends_with("/final"));
    assert_eq!(state.title(), "Loaded");
    browser.command("bookmarkTab", &request)?;
    lilo_store::drain();
    let tabs = Tabs::open(dir, 0)?;
    let saved = tabs.node(id).unwrap().tab().unwrap();
    assert_eq!(saved.get(Field::HomeUrl), Some(state.url()));
    assert_eq!(saved.get(Field::HomeTitle), Some(state.title()));
    browser.command("unbookmarkTab", &request)
}
