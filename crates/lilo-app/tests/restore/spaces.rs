use super::{Browser, Result, WAIT, WindowApp, json, payload};
use lilo_core::{handler::tabs::parse_id, page};
use lilo_store::tabs::Id;

pub fn create(b: &Browser<'_>, app: &WindowApp, url: &str) -> Result<Id> {
    let home = b.active().unwrap();
    let view = b.view().unwrap();
    b.command(
        "createSpace",
        &json::parse(br#"{"name":"Travel","material":"glass"}"#)?,
    )?;
    assert_eq!(b.active(), None, "new space inherited the previous tab");
    assert_eq!(b.view(), None);
    b.command("createTab", &json::parse(&format!(r#"{{"url":"{url}"}}"#))?)?;
    let selected = b.view().unwrap();
    assert_ne!(selected, view);
    assert!(app.run_until(WAIT, || {
        selected.state().is_ok_and(|s| s.title() == "Loaded")
    }));
    for action in ["switchTab", "closeTab"] {
        b.command(action, &payload("id", home))?;
        assert_eq!(b.view(), Some(selected));
        assert_eq!(page::view(home), Some(view));
    }
    crate::support::follow_redirect(b, app, url)?;
    Ok(home)
}

pub fn return_home(b: &Browser<'_>, app: &WindowApp) -> Result<()> {
    let home = parse_id(&std::env::var("LILO_TEST_HOME")?).unwrap();
    assert!(page::view(home).is_none());
    let saved = b.view().unwrap();
    b.command("switchSpace", &payload("id", 1))?;
    assert_eq!(b.active(), Some(home));
    assert_ne!(b.view(), Some(saved));
    assert!(app.run_until(WAIT, || {
        b.view()
            .is_some_and(|v| v.state().is_ok_and(|s| s.title() == "Loaded"))
    }));
    Ok(())
}
