use super::{Browser, Result, Value, WAIT, WindowApp, format_id, json};
use lilo_core::{handler::tabs::parse_id, page};
use std::time::Duration;

fn width(b: &Browser<'_>) -> Option<u32> {
    let state = b.view()?.state().ok()?;
    state.title().split_once(':')?.0.parse().ok()
}

fn select(b: &Browser<'_>, id: &str) -> Result<()> {
    b.command("switchTab", &json::parse(&format!(r#"{{"id":"{id}"}}"#))?)
}

/// Relaunch with a bookmarked tab in the background and a different tab selected.
pub fn relaunch(b: Browser<'_>, app: &WindowApp, url: &str) -> Result<()> {
    let first = format_id(b.active().unwrap());
    b.command(
        "createTab",
        &json::parse(&format!(r#"{{"url":"{url}saved#metrics"}}"#))?,
    )?;
    let saved = format_id(b.active().unwrap());
    b.command(
        "bookmarkTab",
        &json::parse(&format!(r#"{{"id":"{saved}"}}"#))?,
    )?;
    assert!(app.run_until(WAIT, || width(&b).is_some()));
    app.run_until(Duration::from_millis(250), || false);
    let initial = width(&b).unwrap();
    b.command("zoomIn", &Value::Null)?;
    assert!(app.run_until(WAIT, || width(&b).is_some_and(|w| w < initial)));
    let enlarged = width(&b).unwrap();
    select(&b, &first)?;
    drop(b);

    let status = std::process::Command::new(std::env::current_exe()?)
        .env("LILO_TEST_PARENT", std::process::id().to_string())
        .env("LILO_TEST_TAB", first)
        .env("LILO_TEST_SAVED", saved)
        .env("LILO_TEST_WIDTH", enlarged.to_string())
        .env("LILO_TEST_DEFAULT", initial.to_string())
        .status()?;
    assert!(status.success(), "relaunch failed: {status}");
    Ok(())
}

pub fn check(b: &Browser<'_>, app: &WindowApp) -> Result<()> {
    let saved = std::env::var("LILO_TEST_SAVED")?;
    let id = parse_id(&saved).unwrap();
    assert!(
        page::view(id).is_none(),
        "restored a background renderer eagerly"
    );
    let enlarged = std::env::var("LILO_TEST_WIDTH")?.parse::<u32>()?;
    let initial = std::env::var("LILO_TEST_DEFAULT")?.parse::<u32>()?;
    select(b, &saved)?;
    assert_eq!(b.active(), Some(id));
    assert!(
        app.run_until(WAIT, || width(b) == Some(enlarged)),
        "saved site zoom was lost"
    );
    b.command("zoomReset", &Value::Null)?;
    assert!(app.run_until(WAIT, || width(b) == Some(initial)));
    Ok(())
}
