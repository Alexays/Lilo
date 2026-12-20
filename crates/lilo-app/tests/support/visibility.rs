use super::{Browser, Result, Value, WAIT, WindowApp, json};
use lilo_core::handler::tabs::format_id;
use std::time::Duration;

pub fn exercise(browser: &Browser<'_>, app: &WindowApp, url: &str) -> Result<()> {
    let first = browser.active().unwrap();
    browser.command(
        "createTab",
        &json::parse(&format!(r#"{{"url":"{url}#metrics"}}"#))?,
    )?;
    let id = browser.active().unwrap();
    let view = browser.view().unwrap();
    let metrics = || {
        let state = view.state().ok()?;
        let (width, ticks) = state.title().split_once(':')?;
        Some((width.parse::<u32>().ok()?, ticks.parse::<u32>().ok()?))
    };
    let settle = |ms| app.run_until(Duration::from_millis(ms), || false);
    assert!(app.run_until(WAIT, || metrics().is_some()));
    settle(300);
    let initial = metrics().unwrap().0;
    browser.command("zoomIn", &Value::Null)?;
    assert!(
        app.run_until(WAIT, || metrics().is_some_and(|(width, _)| width < initial)),
        "zoom did not affect layout"
    );
    settle(200);
    let zoomed = metrics().unwrap().0;
    let select = |id| {
        browser.command(
            "switchTab",
            &json::parse(&format!(r#"{{"id":"{}"}}"#, format_id(id)))?,
        )
    };
    select(first)?;
    settle(200);
    let frozen = metrics().unwrap();
    settle(1300);
    assert_eq!(metrics(), Some(frozen), "hidden timer ran");
    select(id)?;
    assert!(
        app.run_until(WAIT, || metrics()
            .is_some_and(|(_, ticks)| ticks > frozen.1)),
        "timer did not resume"
    );
    settle(300);
    assert_eq!(metrics().unwrap().0, zoomed, "switch reset page zoom");
    browser.command("zoomReset", &Value::Null)?;
    browser.command("closeTab", &Value::Null)?;
    assert_eq!(browser.active(), Some(first));
    Ok(())
}
