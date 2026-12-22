use super::{Browser, Result, Value, WAIT, WindowApp, json};
use stitch_sdk::ViewHandle;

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
        let done = app.run_until(WAIT, loaded);
        assert!(done, "covered {covered}: {}", super::told(peek));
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

/// A page that is one link, clicked as the pointer would through a DevTools session: with Shift down, then plainly in a
/// pinned tab, whose link to another site opens over it unless Settings says otherwise.
pub fn links(b: &Browser, app: &WindowApp) -> Result<()> {
    // The same server under another name is another site.
    let url = super::fixture::serve(
        b"<title>Rose</title><a style='position:fixed;inset:0' href='/to'></a><script>
if(location.pathname=='/out')document.links[0].href=location.href.replace('127.0.0.1','localhost').replace('out','to')</script>",
    )?;
    let address = json::parse(&format!(r#"{{"url":"{url}"}}"#))?.into_owned();
    b.command("createTab", &address)?;
    super::loaded(b, app, "/", "Rose");
    let (tab, page) = (b.active(), b.view().unwrap());
    let session = page.open_inspector(|_| {})?;
    let click = |modifiers: u8| -> Result<()> {
        for (id, kind) in [(1, "mousePressed"), (2, "mouseReleased")] {
            session.send(&format!(
                r#"{{"id":{id},"method":"Input.dispatchMouseEvent","params":{{"type":"{kind}","x":50,"y":50,"button":"left","clickCount":1,"modifiers":{modifiers}}}}}"#
            ))?;
        }
        Ok(())
    };
    click(8)?;
    let shows = |view: Option<ViewHandle>, end: &str| {
        let state = view.and_then(|view| view.state().ok());
        state.is_some_and(|state| !state.loading() && state.url().ends_with(end))
    };
    let peeks = || shows(b.peek(), "/to");
    assert!(app.run_until(WAIT, peeks), "no Peek of the link");
    assert_eq!((b.active(), b.view()), (tab, Some(page)));
    assert!(page.state()?.url().ends_with('/'), "the page left");
    b.command("closePeek", &Value::Null)?;

    let pinned = |on: &str| {
        let set = r#"{"action":"setSetting","payload":{"key":"peekPinnedTabLinks","value":""#;
        b.post("core", &format!(r#"{set}{on}"}}}}"#));
    };
    let out = json::parse(&format!(r#"{{"url":"{url}out"}}"#))?.into_owned();
    b.command("navigate", &out)?;
    super::loaded(b, app, "/out", "Rose");
    b.choose("togglePinActiveTab");
    click(0)?;
    assert!(app.run_until(WAIT, peeks), "no Peek over the pinned tab");
    assert!(page.state()?.url().ends_with("/out"), "the pinned tab left");
    b.command("closePeek", &Value::Null)?;
    pinned("false");
    click(0)?;
    let left = || shows(Some(page), "/to");
    assert!(app.run_until(WAIT, left), "the link did not open in place");
    assert_eq!(b.peek(), None);
    pinned("true");
    b.choose("togglePinActiveTab");
    b.command("closeTab", &Value::Null)
}
