use super::{Browser, Result, Value, WindowApp, json};
use stitch_sdk::Navigate;

pub fn prepare(b: &Browser<'_>, app: &WindowApp, url: &str, dir: &std::path::Path) -> Result<()> {
    let source = b.active();
    let entry = format!(r#"{{"url":"{url}entry"}}"#);
    b.command("createTab", &json::parse(&entry)?)?;
    crate::support::loaded(b, app, "/entry", "Loaded");
    let view = b.view().unwrap();
    // A navigation that did not come through the chrome's address command.
    view.navigate(Navigate::Load {
        url: &format!("{url}destination"),
        replace: false,
    })?;
    crate::support::loaded(b, app, "/destination", "Loaded");
    super::departure::check(b, dir, source.unwrap())?;
    view.navigate(Navigate::Go(-1))?;
    crate::support::loaded(b, app, "/entry", "Loaded");
    b.command("closeTab", &Value::Null)?;
    assert_eq!(b.active(), source);
    assert!(view.state().is_err());
    b.command("createTab", &Value::Null)?;
    b.command("closeTab", &Value::Null)?;
    assert_eq!(b.active(), source);
    Ok(())
}

pub fn check(b: &Browser<'_>, app: &WindowApp) -> Result<()> {
    let source = b.active();
    let original = b.view();
    b.command("restoreClosedTab", &Value::Null)?;
    assert_ne!(b.active(), source, "reopen ignored the closed tab");
    assert!(b.view().is_some(), "a blank tab displaced the closed page");
    crate::support::loaded(b, app, "/entry", "Loaded");
    b.command("closeTab", &Value::Null)?;
    assert_eq!(b.active(), source);
    assert_eq!(b.view(), original);
    Ok(())
}
