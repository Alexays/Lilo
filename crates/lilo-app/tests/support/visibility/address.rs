use super::{Browser, Result, Value, WAIT, WindowApp, layout, shell};
use std::time::Duration;

pub fn edit(browser: &Browser<'_>, app: &WindowApp, query: &str) -> Result<()> {
    browser.command("address", &Value::Null)?;
    app.run_until(Duration::from_millis(350), || false);
    type_text(browser, query)
}

fn key(browser: &Browser<'_>, code: u16, text: &str) -> stitch_sdk::Result<()> {
    browser
        .window()
        .dispatch_ui_key_text(browser.child(), code, text)
}

pub fn type_text(browser: &Browser<'_>, query: &str) -> Result<()> {
    for c in query.chars() {
        key(browser, 0, &c.to_string())?;
    }
    Ok(())
}

pub fn submit(browser: &Browser<'_>) -> Result<()> {
    key(browser, 36, "\r").map_err(Into::into)
}

pub(super) fn check(browser: &Browser<'_>, app: &WindowApp, url: &str) -> Result<()> {
    let tab = browser.active();
    let view = browser.view().unwrap();
    let goal = format!("{url}edited#metrics");
    edit(browser, app, &goal)?;
    edit(browser, app, "")?;
    submit(browser)?;
    assert!(
        app.run_until(WAIT, || {
            view.state().is_ok_and(|s| s.url() == goal && !s.loading())
                && layout::metrics(view).is_some()
        }),
        "repeating Open Location overwrote the edited address"
    );
    assert_eq!(browser.active(), tab);
    assert_eq!(browser.view(), Some(view));

    shell::palette(browser, app, ":settings")?;
    assert!(app.run_until(WAIT, || browser.view().is_none()));
    edit(browser, app, "")?;
    assert!(
        browser.view().is_none(),
        "opening the address woke the covered page"
    );
    submit(browser)?;
    assert!(
        app.run_until(WAIT, || browser.view() == Some(view)),
        "covered tab lost its address"
    );
    assert_eq!(browser.active(), tab);
    assert_eq!(view.state()?.url(), goal);
    Ok(())
}
