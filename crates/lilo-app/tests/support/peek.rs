use super::{Browser, Result, Value, WAIT, WindowApp, json};

pub fn exercise(b: &Browser, app: &WindowApp, url: &str) -> Result<()> {
    let (tab, page) = (b.active().unwrap(), b.view().unwrap());
    let payload = json::parse(&format!(r#"{{"url":"{url}peek"}}"#))?.into_owned();
    let shell = |open| Value::Object(vec![("open".into(), Value::Bool(open))]);
    let cmd = |action| b.command(action, &Value::Null);
    for covered in [false, true] {
        b.command("pageShellChanged", &shell(covered))?;
        b.command("peekURL", &payload)?;
        assert_eq!(b.active(), Some(tab));
        assert_eq!(b.view(), (!covered).then_some(page));
        let peek = b.peek().unwrap();
        let loaded = || peek.state().is_ok_and(|s| s.title() == "Loaded");
        assert!(app.run_until(WAIT, loaded));
        if !covered {
            b.command("focusPage", &Value::Null)?;
        }
        b.command("focusPeek", &Value::Null)?;
        b.window().dispatch_ui_key_text(b.child(), 0, "a")?;
        let typed = || peek.state().is_ok_and(|s| s.title() == "a");
        assert!(app.run_until(WAIT, typed), "the Peek has no focus");
        let before = super::click_and_type(b, app, peek, 0.6)?;
        cmd("openPeek")?;
        let promoted = b.active().unwrap();
        assert_ne!(promoted, tab);
        cmd("closePeek")?;
        let state = peek.state().expect("late close destroyed promoted Peek");
        assert!(state.url().ends_with("/peek"));
        b.command("pageShellChanged", &shell(false))?;
        assert_eq!((b.view(), b.peek()), (Some(peek), None));
        assert!(app.run_until(WAIT, || super::frame(peek) > before));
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
