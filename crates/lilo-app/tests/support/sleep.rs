use super::{Browser, Result, Value, WindowApp, json, loaded};
use lilo_core::{handler::tabs::format_id, page};

/// Hidden pages sleep on demand but the one kept awake, and load again where they were.
pub fn exercise(b: &Browser, app: &WindowApp, url: &str) -> Result<()> {
    let first = b.active().unwrap();
    let open = |path: &str| -> Result<_> {
        let open = json::parse(&format!(r#"{{"url":"{url}{path}"}}"#))?.into_owned();
        b.command("createTab", &open)?;
        loaded(b, app, path, "Loaded");
        Ok(b.active().unwrap())
    };
    let (asleep, awake) = (open("sleep")?, open("awake")?);
    let on = |tab| format!(r#"{{"id":"{}"}}"#, format_id(tab));
    b.command("toggleNeverSleep", &json::parse(&on(awake))?)?;
    b.command("switchTab", &json::parse(&on(first))?)?;
    b.command("sleepHiddenTabs", &Value::Null)?;
    assert!(page::view(asleep).is_none() && page::view(awake).is_some());
    assert!(page::view(first).is_some());
    b.command("switchTab", &json::parse(&on(asleep))?)?;
    loaded(b, app, "/sleep", "Loaded");
    for tab in [asleep, awake] {
        b.command("closeTab", &json::parse(&on(tab))?)?;
    }
    b.command("switchTab", &json::parse(&on(first))?)?;
    Ok(())
}
