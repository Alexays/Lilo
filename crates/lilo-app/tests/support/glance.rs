use super::{Browser, Result, Value, WAIT, WindowApp, json};
use crate::payload;
use lilo_core::page;

pub fn exercise(b: &Browser<'_>, app: &WindowApp, second: lilo_store::tabs::Id) -> Result<()> {
    let (view, first) = (b.view(), b.active().unwrap());
    let saved = payload("id", second);
    let preview = || page::view(second).unwrap();
    let original = preview();
    b.command("bookmarkTab", &saved)?;
    let glance = payload("tabId", second);
    b.command("showTabGlance", &glance)?;
    b.command("hideTabGlance", &Value::Null)?;
    assert_eq!(page::view(second), Some(original));
    assert!(original.state().is_ok());
    super::visibility::address::edit(b, app, ":settings")?;
    super::visibility::address::submit(b)?;
    assert!(app.run_until(WAIT, || b.view().is_none()));
    b.command("showTabGlance", &glance)?;
    b.command("closeTab", &saved)?;
    assert!(!app.run_until(std::time::Duration::from_millis(500), || b.view().is_some()));
    b.command("hideTabGlance", &Value::Null)?;
    b.command("closeTab", &Value::Null)?;
    assert!(app.run_until(WAIT, || b.view() == view));
    assert!(page::view(second).is_none() && original.state().is_err());
    b.command("showTabGlance", &glance)?;
    let dismissed = preview();
    b.command("hideTabGlance", &Value::Null)?;
    assert!(page::view(second).is_none() && dismissed.state().is_err());
    let create = json::parse(br#"{"url":"about:blank"}"#)?;
    b.command("showTabGlance", &glance)?;
    let temporary = preview();
    b.command("switchTab", &payload("id", first))?;
    assert_eq!(page::view(second), Some(temporary));
    b.command("createTab", &create)?;
    let third = b.active().unwrap();
    assert_ne!(third, first);
    assert!(page::view(second).is_none() && temporary.state().is_err());
    b.command("showTabGlance", &glance)?;
    let temporary = preview();
    b.command("switchTab", &payload("id", first))?;
    assert!(temporary.state().is_err(), "switch retained a preview");
    b.command("showTabGlance", &glance)?;
    let held = preview();
    b.command("closeTab", &payload("id", third))?;
    assert_eq!(preview(), held, "background close dismissed the preview");
    assert_eq!(b.view(), view);
    b.command("switchTab", &saved)?;
    b.command("hideTabGlance", &Value::Null)?;
    assert_eq!(b.view(), Some(held));
    assert!(app.run_until(WAIT, || {
        held.state().is_ok_and(|s| s.title() == "Loaded")
    }));
    b.command("unbookmarkTab", &saved)?;
    b.command("switchTab", &payload("id", first))?;
    b.command("closeTab", &saved)?;
    assert!(page::view(second).is_none() && held.state().is_err());
    assert_eq!(b.active(), Some(first));
    Ok(())
}
