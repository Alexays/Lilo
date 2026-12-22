//! Stands for Lilo in a copy of its package, out of sight: examples/packaged.mjs.
use lilo_app::{ALERT, Browser, Result};
use std::{path::PathBuf, rc::Rc, time::Duration};
use stitch_sdk::{
    Context, json,
    window::{ActivationPolicy, Window, WindowApp, WindowConfig},
};

const WAIT: Duration = Duration::from_secs(30);

/// A window out of sight takes no name to save its frame under.
fn offscreen(config: &WindowConfig) -> stitch_sdk::Result<Window> {
    Window::new_offscreen(&WindowConfig {
        frame_name: None,
        ..config.clone()
    })
}

fn main() -> Result<()> {
    let _ = ALERT.set(|text| panic!("Lilo shows an alert: {text}"));
    let dir = PathBuf::from(std::env::var("LILO_PROFILE")?);
    let url = std::env::var("PACKAGED_URL")?;
    let app = Rc::new(WindowApp::new(ActivationPolicy::Accessory)?);
    let context = Box::leak(Box::new(Context::new()?));
    let browser = Browser::open(&app, context, &dir, offscreen, |_| Ok([42; 32]), None)?;
    assert!(app.run_until(WAIT, || browser.ready()), "no interface");
    browser.command("completeOnboarding", &json::Value::Null)?;
    browser.command("createTab", &json::parse(&format!(r#"{{"url":"{url}"}}"#))?)?;
    let page = browser.view().ok_or("no page")?;
    let titled = |view: stitch_sdk::ViewHandle, start: &str, end: &str| {
        let title = || view.state().map(|state| state.title().to_owned());
        let shown = || title().is_ok_and(|title| title.starts_with(start) && title.ends_with(end));
        assert!(app.run_until(WAIT, shown), "no {start} in {:?}", title());
    };
    titled(page, "Packaged", "");

    browser.choose("showInspector");
    let tools = *browser.devtools().first().ok_or("no DevTools")?;
    // It names the page it is connected to.
    titled(tools, "DevTools", "/page");
    let (send, receive) = std::sync::mpsc::channel();
    tools.evaluate("!!document.querySelector('.root-view')", move |drawn| {
        let _ = send.send(drawn.is_ok_and(|drawn| drawn == "true"));
    })?;
    let mut drawn = None;
    assert!(app.run_until(WAIT, || {
        drawn = drawn.or_else(|| receive.try_recv().ok());
        drawn.is_some()
    }));
    assert_eq!(drawn, Some(true), "DevTools is blank");

    browser.command(
        "runInTerminal",
        &json::parse(r#"{"command":"echo $precmd_functions","split":true}"#)?,
    )?;
    let terminal = browser.active().ok_or("no terminal")?;
    let ran = || {
        let text = browser.terminal_text(terminal);
        text.is_some_and(|text| text.contains("_lilo_precmd"))
    };
    let integrated = app.run_until(WAIT, ran);
    assert!(integrated, "{:?}", browser.terminal_text(terminal));
    browser.post(
        "core",
        r#"{"action":"setSetting","payload":{"key":"agentControlEnabled","value":"true"}}"#,
    );
    Ok(())
}
