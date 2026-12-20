use super::{Browser, Result, payload};
use lilo_store::tabs::{Field, Id, Tabs};
use std::path::Path;

pub fn check(browser: &Browser<'_>, dir: &Path, previous: Id) -> Result<()> {
    let current = browser.active().unwrap();
    let view = browser.view().unwrap();
    let state = view.state()?;
    assert!(state.url().ends_with("/destination"));
    browser.command("switchTab", &payload("id", previous))?;
    assert_eq!(browser.active(), Some(previous));
    lilo_store::drain();
    let tabs = Tabs::open(dir, 0)?;
    let saved = tabs.node(current).unwrap().tab().unwrap();
    assert_eq!(saved.get(Field::Url), Some(state.url()));
    assert_eq!(saved.get(Field::Title), Some(state.title()));
    browser.command("switchTab", &payload("id", current))?;
    assert_eq!(browser.view(), Some(view));
    Ok(())
}
