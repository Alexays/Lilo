use super::{Browser, Result, Value, WAIT, WindowApp, json, loaded};

/// Little windows, links of other apps, the Process Manager and a Peek that becomes a tab.
pub fn exercise(b: &Browser, app: &WindowApp, url: &str) -> Result<()> {
    let start = b.active();

    // The start card opens on the command bar, and a navigation turns it into the page's window.
    b.choose("newLittleWindow");
    assert_eq!(b.littles(), [None]);
    b.post_little(&format!(
        r#"{{"action":"navigate","payload":{{"url":"{url}little"}}}}"#
    ));
    let little = || b.littles().pop().flatten();
    let shows = |suffix: &str| {
        little().is_some_and(|view| {
            view.state()
                .is_ok_and(|s| !s.loading() && s.url().ends_with(suffix))
        })
    };
    assert!(app.run_until(WAIT, || shows("/little")), "Little page");
    assert_eq!(b.active(), start, "a Little window is no tab");

    // Its live page becomes the active tab.
    let page = little();
    b.post_little(r#"{"action":"littleOpenInSpace"}"#);
    assert_eq!(b.view(), page);
    assert!(app.run_until(WAIT, || b.littles().is_empty()));
    let adopted = b.active().unwrap();
    assert_ne!(Some(adopted), start);

    // Closed instead, it is the last tab to reopen.
    b.post(
        "core",
        r#"{"action":"setSetting","payload":{"key":"externalLinkDefault","value":"little"}}"#,
    );
    b.open_link(&format!("{url}closed"))?;
    assert!(app.run_until(WAIT, || shows("/closed")), "link in a Little");
    b.post_little(r#"{"action":"littleClose"}"#);
    assert!(app.run_until(WAIT, || b.littles().is_empty()));
    b.command("restoreClosedTab", &Value::Null)?;
    loaded(b, app, "/closed", "Loaded");

    // Without a rule, a link opens in the space on screen, in a blank tab when there is one.
    b.post(
        "core",
        r#"{"action":"setSetting","payload":{"key":"externalLinkDefault","value":""}}"#,
    );
    b.command("createTab", &Value::Null)?;
    let blank = b.active();
    b.open_link(&format!("{url}outside"))?;
    assert_eq!(b.active(), blank);
    loaded(b, app, "/outside", "Loaded");
    b.open_link("javascript:alert(1)")?;
    assert_eq!(b.active(), blank);

    let tab = |id| -> Result<Value<'static>> {
        let id = lilo_core::handler::tabs::format_id(id);
        Ok(json::parse(&format!(r#"{{"tabId":"{id}"}}"#))?.into_owned())
    };
    b.command("getProcessSnapshot", &Value::Null)?;
    b.command("getPageMetrics", &Value::Null)?;
    b.command("requestBrowserStateSync", &Value::Null)?;
    b.command("focusProcessTab", &tab(adopted)?)?;
    assert_eq!(b.active(), Some(adopted));
    b.command("reloadProcessTab", &tab(adopted)?)?;
    loaded(b, app, "/little", "Loaded");
    b.command("closeProcessTab", &tab(adopted)?)?;
    assert_ne!(b.active(), Some(adopted));

    // A Peek opened as a tab keeps its page.
    let link = json::parse(&format!(r#"{{"url":"{url}peek"}}"#))?.into_owned();
    b.command("peekURL", &link)?;
    let peek = || {
        let state = b.peek().and_then(|view| view.state().ok());
        state.is_some_and(|s| !s.loading() && s.title() == "Loaded")
    };
    assert!(app.run_until(WAIT, peek), "Peek");
    let view = b.peek();
    b.command("openPeek", &Value::Null)?;
    assert_eq!(b.view(), view);
    Ok(())
}
