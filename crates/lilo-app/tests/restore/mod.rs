mod closed;
mod departure;
mod metadata;
mod pending;
mod spaces;
use super::{Browser, Result, Value, WAIT, WindowApp, json, payload};
use crate::support::visibility::layout::{narrow, sidebar_width, width};
use lilo_core::{handler::tabs::parse_id, page};

/// Relaunch with a bookmarked tab in the background and a different tab selected.
pub fn relaunch(b: Browser<'_>, app: &WindowApp, url: &str, dir: &std::path::Path) -> Result<()> {
    let home = spaces::create(&b, app, url)?;
    let first = b.active().unwrap();
    metadata::bookmark_redirect(&b, dir)?;
    closed::prepare(&b, app, url, dir)?;
    let saved_url = format!(r#"{{"url":"{url}saved#metrics"}}"#);
    b.command("createTab", &json::parse(&saved_url)?)?;
    let saved = b.active().unwrap();
    b.command("bookmarkTab", &payload("id", saved))?;
    let initial = sidebar_width(&b, app);
    let original = narrow(&b, 48)?;
    assert!(app.run_until(WAIT, || width(&b) == Some(initial - 48)));
    b.window().set_frame(original)?;
    b.command("zoomIn", &Value::Null)?;
    assert!(app.run_until(WAIT, || width(&b).is_some_and(|w| w < initial)));
    let enlarged = width(&b).unwrap();
    b.command("switchTab", &payload("id", first))?;
    drop(b);

    pending::run(dir, home, first, saved, initial, enlarged)
}

pub fn check(b: &Browser<'_>, app: &WindowApp) -> Result<()> {
    closed::check(b, app)?;
    crate::support::history::check_history(b, app)?;
    let id = parse_id(&std::env::var("LILO_TEST_SAVED")?).unwrap();
    assert!(page::view(id).is_none(), "eager background renderer");
    let enlarged = std::env::var("LILO_TEST_WIDTH")?.parse::<u32>()?;
    let initial = std::env::var("LILO_TEST_DEFAULT")?.parse::<u32>()?;
    b.command("switchTab", &payload("id", id))?;
    assert_eq!(b.active(), Some(id));
    assert!(app.run_until(WAIT, || width(b) == Some(enlarged)));
    b.command("zoomReset", &Value::Null)?;
    assert!(app.run_until(WAIT, || width(b) == Some(initial)));
    spaces::return_home(b, app)?;
    pending::navigate(b)
}
