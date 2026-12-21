use super::{Browser, Result, Value, WAIT, WindowApp, json};
use crate::payload;
use lilo_core::page;

pub fn exercise(b: &Browser<'_>, app: &WindowApp, second: lilo_store::tabs::Id) -> Result<()> {
    let (view, first) = (b.view(), b.active().unwrap());
    let saved = payload("id", second);
    let original = page::view(second).unwrap();
    b.command("bookmarkTab", &saved)?;
    let show = |id| -> Result<_> {
        b.command("showTabGlance", &payload("tabId", id))?;
        Ok(page::view(id).unwrap())
    };
    assert_eq!(show(second)?, original);
    b.command("hideTabGlance", &Value::Null)?;
    assert!(page::view(second) == Some(original) && original.state().is_ok());
    super::visibility::address::edit(b, app, ":settings")?;
    super::visibility::address::submit(b)?;
    assert!(app.run_until(WAIT, || b.view().is_none()));
    assert_eq!(show(second)?, original);
    b.command("closeTab", &saved)?;
    assert!(!app.run_until(std::time::Duration::from_millis(500), || b.view().is_some()));
    b.command("hideTabGlance", &Value::Null)?;
    b.command("closeTab", &Value::Null)?;
    assert!(app.run_until(WAIT, || b.view() == view));
    assert!(page::view(second).is_none() && original.state().is_err());
    let dismissed = show(second)?;
    b.command("hideTabGlance", &Value::Null)?;
    assert!(page::view(second).is_none() && dismissed.state().is_err());
    let temporary = show(second)?;
    b.command("switchTab", &payload("id", first))?;
    assert_eq!(page::view(second), Some(temporary));
    b.command("createTab", &json::parse(br#"{"url":"about:blank"}"#)?)?;
    let third = b.active().unwrap();
    assert_ne!(third, first);
    b.command("bookmarkTab", &payload("id", third))?;
    assert!(page::view(second).is_none() && temporary.state().is_err());
    let temporary = show(second)?;
    b.command("switchTab", &payload("id", first))?;
    assert!(temporary.state().is_err(), "switch retained a preview");
    let held = show(second)?;
    b.command("closeTab", &payload("id", third))?;
    assert_eq!(page::view(second), Some(held), "lost preview");
    assert_eq!(b.view(), view);
    b.command("switchTab", &saved)?;
    b.command("hideTabGlance", &Value::Null)?;
    assert_eq!(b.view(), Some(held));
    assert!(app.run_until(WAIT, || held.state().is_ok_and(|s| s.title() == "Loaded")));
    let removed = show(third)?;
    b.command("unbookmarkTab", &payload("id", third))?;
    assert!(page::view(third).is_none() && removed.state().is_err());
    b.command("unbookmarkTab", &saved)?;
    b.command("switchTab", &payload("id", first))?;
    b.command("closeTab", &saved)?;
    assert!(page::view(second).is_none() && held.state().is_err());
    assert_eq!(b.active(), Some(first));
    Ok(())
}
