use super::{Browser, Result, Value, WAIT, WindowApp, json};
use crate::payload;
use lilo_core::page;

pub fn exercise(b: &Browser<'_>, app: &WindowApp, second: lilo_store::tabs::Id) -> Result<()> {
    let view = b.view();
    let first = b.active().unwrap();
    let saved = payload("id", second);
    let original = page::view(second).unwrap();
    b.command("bookmarkTab", &saved)?;
    let glance = payload("tabId", second);
    b.command("showTabGlance", &glance)?;
    b.command("hideTabGlance", &Value::Null)?;
    assert_eq!(page::view(second), Some(original));
    assert!(original.state().is_ok());
    b.command("closeTab", &saved)?;
    assert!(page::view(second).is_none() && original.state().is_err());
    b.command("showTabGlance", &glance)?;
    let dismissed = page::view(second).unwrap();
    b.command("hideTabGlance", &Value::Null)?;
    assert!(page::view(second).is_none() && dismissed.state().is_err());
    let create = json::parse(br#"{"url":"about:blank"}"#)?;
    b.command("showTabGlance", &glance)?;
    let temporary = page::view(second).unwrap();
    b.command("switchTab", &payload("id", first))?;
    assert_eq!(page::view(second), Some(temporary));
    b.command("createTab", &create)?;
    let third = b.active().unwrap();
    assert_ne!(third, first);
    assert!(
        temporary.state().is_err(),
        "foreground creation retained the closed favorite"
    );
    assert!(page::view(second).is_none());
    b.command("showTabGlance", &glance)?;
    let temporary = page::view(second).unwrap();
    b.command("switchTab", &payload("id", first))?;
    assert!(
        temporary.state().is_err(),
        "switch retained an unrelated preview"
    );
    b.command("showTabGlance", &glance)?;
    let held = page::view(second).unwrap();
    b.command("closeTab", &payload("id", third))?;
    assert_eq!(
        page::view(second),
        Some(held),
        "background close dismissed the preview"
    );
    assert_eq!(b.view(), view);
    let preview = held;
    b.command("switchTab", &saved)?;
    b.command("hideTabGlance", &Value::Null)?;
    assert_eq!(b.view(), Some(preview));
    assert!(app.run_until(WAIT, || {
        preview.state().is_ok_and(|s| s.title() == "Loaded")
    }));
    b.command("unbookmarkTab", &saved)?;
    b.command("switchTab", &payload("id", first))?;
    b.command("closeTab", &saved)?;
    assert!(page::view(second).is_none() && preview.state().is_err());
    assert_eq!(b.active(), Some(first));
    Ok(())
}
