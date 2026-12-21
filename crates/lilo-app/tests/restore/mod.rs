pub mod checkpoint;
mod closed;
mod deletion;
mod metadata;
mod pending;
mod probe;
mod spaces;
mod stats;
use super::{Browser, Result, Value, WindowApp, json, payload};
use crate::support::visibility::layout::{check_zoom, narrow, sidebar_width};
use lilo_core::{handler::tabs::parse_id, page};

/// Relaunch with a bookmarked tab in the background and a different tab selected.
pub fn relaunch(b: Browser<'_>, app: &WindowApp, url: &str, dir: &std::path::Path) -> Result<()> {
    deletion::check(&b, app, url, dir)?;
    let home = spaces::create(&b, app, url)?;
    let first = b.active().unwrap();
    metadata::bookmark_redirect(&b, app, dir)?;
    closed::prepare(&b, app, url, dir)?;
    let saved_url = format!(r#"{{"url":"{url}saved#metrics"}}"#);
    b.command("createTab", &json::parse(&saved_url)?)?;
    let saved = b.active().unwrap();
    b.command("bookmarkTab", &payload("id", saved))?;
    let initial = sidebar_width(&b, app);
    let original = narrow(&b, 48)?;
    check_zoom(&b, app, initial - 48, 100);
    b.window().set_frame(original)?;
    b.command("zoomIn", &Value::Null)?;
    check_zoom(&b, app, initial, 110);
    b.command("switchTab", &payload("id", first))?;
    stats::check(b, 4)?;
    stitch_sdk::wait_for_profile_writes_for_tests();
    pending::run(dir, home, first, saved, initial)
}

pub fn check(b: Browser<'_>, app: &WindowApp) -> Result<()> {
    crate::support::addons::relaunch::surfaces(&b, app, true)?;
    closed::check(&b, app)?;
    crate::support::history::check_history(&b, app)?;
    let id = parse_id(&std::env::var("LILO_TEST_SAVED")?).unwrap();
    assert!(page::view(id).is_none(), "eager background renderer");
    let initial = std::env::var("LILO_TEST_DEFAULT")?.parse::<u32>()?;
    b.command("switchTab", &payload("id", id))?;
    assert_eq!(b.active(), Some(id));
    check_zoom(&b, app, initial, 110);
    b.command("zoomReset", &Value::Null)?;
    check_zoom(&b, app, initial, 100);
    spaces::return_home(&b, app)?;
    let url = std::env::var("LILO_TEST_PENDING")?;
    b.command("navigate", &json::parse(&format!(r#"{{"url":"{url}"}}"#))?)?;
    stats::check(b, 2)
}
