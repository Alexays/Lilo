use super::{Browser, Result, Value, WAIT, WindowApp, json};
use stitch_sdk::Navigate;

fn loaded(b: &Browser<'_>, app: &WindowApp, suffix: &str) -> bool {
    app.run_until(WAIT, || {
        b.view().is_some_and(|view| {
            view.state()
                .is_ok_and(|s| !s.loading() && s.url().ends_with(suffix) && s.title() == "Loaded")
        })
    })
}

pub fn prepare(b: &Browser<'_>, app: &WindowApp, url: &str) -> Result<()> {
    let source = b.active();
    b.command(
        "createTab",
        &json::parse(&format!(r#"{{"url":"{url}entry"}}"#))?,
    )?;
    assert!(loaded(b, app, "/entry"));
    let view = b.view().unwrap();
    // A navigation that did not come through the chrome's address command.
    view.navigate(Navigate::Load {
        url: &format!("{url}destination"),
        replace: false,
    })?;
    assert!(loaded(b, app, "/destination"));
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
    assert!(loaded(b, app, "/destination"), "reopened the stale address");
    b.command("closeTab", &Value::Null)?;
    assert_eq!(b.active(), source);
    assert_eq!(b.view(), original);
    Ok(())
}
