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
    let frames = || super::frame(preview);
    assert!(app.run_until(WAIT, || frames() > 0), "click missed Peek");
    let before = frames();
    browser.command("openPeek", &Value::Null)?;
    assert_eq!(browser.view(), Some(preview));
    assert!(browser.peek().is_none());
    let promoted = browser.active().unwrap();
    assert_ne!(promoted, tab);
    assert!(app.run_until(WAIT, || {
        preview
            .state()
            .is_ok_and(|s| s.url().ends_with("/peek") && frames() > before)
    }));
    browser.command("closePeek", &Value::Null)?;
    assert_eq!(browser.view(), Some(preview));
    browser.command("closeTab", &Value::Null)?;
    assert_eq!(browser.view(), Some(page));
    browser.command("peekURL", &payload)?;
    let peek = browser.peek().unwrap();
    browser.command("switchTab", &crate::payload("id", promoted))?;
    assert_eq!(browser.peek(), Some(peek));
    browser.command("closeTab", &Value::Null)?;
    assert_eq!(browser.active(), Some(tab));
    assert_eq!(browser.view(), Some(page));
    Ok(())
}
