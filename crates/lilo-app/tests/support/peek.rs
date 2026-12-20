use super::{Browser, Result, Value, WAIT, WindowApp, json};

pub fn exercise(b: &Browser<'_>, app: &WindowApp, url: &str) -> Result<()> {
    let (tab, page) = (b.active().unwrap(), b.view().unwrap());
    let payload = json::parse(&format!(r#"{{"url":"{url}peek"}}"#))?.into_owned();
    let shell = |open| Value::Object(vec![("open".into(), Value::Bool(open))]);
    let cmd = |action| b.command(action, &Value::Null);
    let window = b.window();
    let (w, h) = window.content_size();
    for covered in [false, true] {
        b.command("pageShellChanged", &shell(covered))?;
        b.command("peekURL", &payload)?;
        assert_eq!(b.active(), Some(tab));
        assert_eq!(b.view(), (!covered).then_some(page));
        let peek = b.peek().unwrap();
        let frames = || super::frame(peek);
        let loaded = || peek.state().is_ok_and(|s| s.title() == "Loaded");
        assert!(app.run_until(WAIT, loaded));
        app.run_until(std::time::Duration::from_millis(300), || false);
        window.dispatch_ui_mouse_click(b.child(), w * 0.6, h * 0.5)?;
        assert!(app.run_until(WAIT, || frames() > 0), "click missed Peek");
        let before = frames();
        cmd("openPeek")?;
        let promoted = b.active().unwrap();
        assert_ne!(promoted, tab);
        cmd("closePeek")?;
        let state = peek.state().expect("late close destroyed promoted Peek");
        assert!(state.url().ends_with("/peek"));
        b.command("pageShellChanged", &shell(false))?;
        assert_eq!((b.view(), b.peek()), (Some(peek), None));
        assert!(app.run_until(WAIT, || frames() > before));
        cmd("closeTab")?;
        assert_eq!(b.view(), Some(page));
        b.command("peekURL", &payload)?;
        let other = b.peek().unwrap();
        b.command("switchTab", &crate::payload("id", promoted))?;
        assert_eq!(b.peek(), Some(other));
        cmd("closeTab")?;
        assert_eq!((b.active(), b.view()), (Some(tab), Some(page)));
    }
    Ok(())
}
