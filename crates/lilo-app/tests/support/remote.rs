use super::{Browser, Result, Value, WAIT, WindowApp, json};
use stitch_sdk::PageStateExt as _;

pub fn check(browser: &Browser<'_>, app: &WindowApp) -> Result<()> {
    if std::env::var_os("LILO_TEST_REMOTE").is_none() {
        return Ok(());
    }
    browser.command(
        "createTab",
        &json::parse(br#"{"url":"https://example.com/"}"#)?,
    )?;
    let view = browser.view().unwrap();
    assert!(
        app.run_until(WAIT, || view
            .state()
            .is_ok_and(|s| s.title() == "Example Domain")),
        "HTTPS page unavailable: {:?}",
        view.state()?.failure()
    );
    browser.command("closeTab", &Value::Null)
}
