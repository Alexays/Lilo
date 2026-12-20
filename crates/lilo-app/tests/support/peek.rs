use super::{Browser, Result, Value, WAIT, WindowApp, json};

pub fn exercise(browser: &Browser<'_>, app: &WindowApp, url: &str) -> Result<()> {
    let tab = browser.active().unwrap();
    let page = browser.view().unwrap();
    let payload = format!(r#"{{"url":"{url}peek"}}"#);
    let payload = json::parse(&payload)?;
    browser.command("peekURL", &payload)?;
    assert_eq!(browser.active(), Some(tab));
    assert_eq!(browser.view(), Some(page));
    let preview = browser.peek().expect("Peek must mount a live view");
    assert!(app.run_until(WAIT, || {
        preview.state().is_ok_and(|s| s.title() == "Loaded")
    }));
    let (width, height) = browser.window().content_size();
    app.run_until(std::time::Duration::from_millis(300), || false);
    browser
        .window()
        .dispatch_ui_mouse_click(browser.child(), width * 0.6, height * 0.5)?;
    let frames = || {
        preview
            .state()
            .ok()
            .and_then(|s| s.title().parse::<u32>().ok())
            .unwrap_or_default()
    };
    assert!(
        app.run_until(WAIT, || frames() > 0),
        "click did not reach Peek"
    );
    let before = frames();
    browser.command("openPeek", &Value::Null)?;
    assert_eq!(browser.view(), Some(preview));
    assert!(browser.peek().is_none());
    assert_ne!(browser.active(), Some(tab), "Peek did not open a new tab");
    let promoted = browser.view().unwrap();
    assert!(app.run_until(WAIT, || {
        promoted
            .state()
            .is_ok_and(|s| s.url().ends_with("/peek") && frames() > before)
    }));
    browser.command("closePeek", &Value::Null)?;
    assert_eq!(browser.view(), Some(promoted));
    browser.command("closeTab", &Value::Null)?;
    assert_eq!(browser.view(), Some(page));
    browser.command("peekURL", &payload)?;
    browser.command("closeTab", &Value::Null)?;
    assert_eq!(
        browser.active(),
        Some(tab),
        "Close should dismiss Peek first"
    );
    assert_eq!(browser.view(), Some(page));
    Ok(())
}
