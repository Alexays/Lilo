use super::{Browser, Result, WAIT, WindowApp, json, menus::filled, visibility::address};
use lilo_core::page;
use std::time::Duration;

/// A page loaded before it is asked for, and one woken before its space shows.
pub fn exercise(b: &Browser, app: &WindowApp, url: &str) -> Result<()> {
    let run = |action: &str, payload: &str| b.command(action, &json::parse(payload)?);
    let first = b.active().unwrap();
    run("createTab", "{}")?;
    let tab = b.active().unwrap();
    let early = format!(r#"{{"url":"{url}early"}}"#);
    run("preloadTopHit", &early)?;
    assert_eq!(b.view(), None);
    app.run_until(Duration::from_secs(1), || false);
    // Through the command bar a blank tab opens, which closes with it.
    address::type_text(b, &format!("{url}early"))?;
    address::submit(b)?;
    assert!(app.run_until(WAIT, || b.view().is_some()), "no page");
    assert_eq!(b.active(), Some(tab));
    let state = b.view().unwrap().state()?;
    assert!(!state.loading() && state.url().ends_with("/early"));
    super::loaded(b, app, "/early", "Loaded");
    let known = || {
        let visited = filled(b, "recentlyVisited");
        visited.iter().any(|item| item.1.contains("/early"))
    };
    assert!(app.run_until(WAIT, known), "the visit is lost");
    // Not on a blank tab, the site is only connected to; an empty address lets go of it.
    run("preloadTopHit", &early)?;
    run("preloadTopHit", r#"{"url":""}"#)?;

    // This page counts in its title while it runs.
    run("navigate", &format!(r#"{{"url":"{url}#metrics"}}"#))?;
    let title = || page::view(tab).unwrap().state().unwrap().title().to_owned();
    assert!(app.run_until(WAIT, || title().contains(':')));
    let spaces = || filled(b, "spaces").into_iter().find(|item| item.2).unwrap();
    let id = |command: &str| {
        let id = command.split('"').find(|part| part.len() == 36);
        id.unwrap().to_owned()
    };
    let home = id(&spaces().1);
    run("createSpace", r#"{"name":"Slide","icon":"star"}"#)?;
    let other = id(&spaces().1);
    let runs = || {
        app.run_until(Duration::from_millis(300), || false);
        let before = title();
        app.run_until(Duration::from_millis(500), || title() != before)
    };
    assert!(!runs());
    run("prepareSpaceSwitch", &format!(r#"{{"id":"{home}"}}"#))?;
    assert!(runs(), "the page of the next space sleeps");
    run("prepareSpaceSwitch", r#"{"id":""}"#)?;
    assert!(!runs());
    run("switchSpace", &format!(r#"{{"id":"{home}"}}"#))?;
    assert_eq!(b.active(), Some(tab));
    run("deleteSpace", &format!(r#"{{"id":"{other}"}}"#))?;
    b.command("closeTab", &crate::payload("id", tab))?;
    b.command("switchTab", &crate::payload("id", first))?;
    assert_eq!(b.active(), Some(first));
    Ok(())
}
