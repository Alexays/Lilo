use super::{Browser, Result, Value, WAIT, WindowApp, fixture, json, loaded};
use std::{
    io::{Read as _, Write as _},
    net::TcpListener,
};

/// A page whose click opens a sized window, which closes on /done.
const OPENER: &str = concat!(
    "<!doctype html><title>Opener</title><body style='margin:0;min-height:100vh'><script>",
    "onclick=()=>open('/popup','','width=500,height=400');",
    "if(opener)(onresize=()=>document.title=`Popup ${innerWidth}x${innerHeight}`)();if(location.pathname==='/done')close()</script></body>"
);

/// A sized popup is a Little window of its own, around a page of that size, which its page can close.
fn popup(b: &Browser, app: &WindowApp) -> Result<()> {
    let url = fixture::serve(OPENER.as_bytes())?;
    let address = json::parse(&format!(r#"{{"url":"{url}"}}"#))?.into_owned();
    b.command("createTab", &address)?;
    loaded(b, app, "/", "Opener");
    let tab = b.active();
    let (width, height) = b.window().content_size();
    b.window()
        .dispatch_ui_mouse_click(b.child(), width * 0.6, height * 0.5)?;
    let popup = || b.littles().pop().flatten();
    let opened = || {
        let state = popup().and_then(|view| view.state().ok());
        state.is_some_and(|state| !state.loading() && state.title() == "Popup 500x400")
    };
    assert!(
        app.run_until(WAIT, opened),
        "no popup of its size with its opener"
    );
    assert_eq!(b.active(), tab, "a popup is no tab");
    b.post_little(&format!(
        r#"{{"action":"navigate","payload":{{"url":"{url}done"}}}}"#
    ));
    assert!(app.run_until(WAIT, || b.littles().is_empty()), "popup open");
    b.command("closeTab", &Value::Null)?;
    Ok(())
}

/// The error page's ways past a failure: the copy the cache keeps, and a load without the blocker.
fn past_errors(b: &Browser, app: &WindowApp) -> Result<()> {
    let server = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}/", server.local_addr()?);
    // Stale at once, and titled with how many times it was asked for and when it loaded.
    std::thread::spawn(move || {
        let mut asked = 0;
        for mut stream in server.incoming().flatten() {
            let mut bytes = [0; 2048];
            let _ = stream.read(&mut bytes);
            let page = bytes.starts_with(b"GET / ");
            asked += u32::from(page);
            let status = if page { "200 OK" } else { "404 Not Found" };
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nCache-Control: max-age=0\r\nETag: \"{asked}\"\r\nConnection: close\r\n\r\n\
                <!doctype html><script>document.title='{asked} '+performance.timeOrigin</script>"
            );
        }
    });
    let title = || {
        let state = b.view().and_then(|view| view.state().ok());
        let state = state.filter(|state| !state.loading() && state.url() == url);
        state.map(|state| state.title().to_owned())
    };
    let again = |old: &str, asked: &str| {
        let now = || title().filter(|title| title != old && title.starts_with(asked));
        let done = app.run_until(WAIT, || now().is_some());
        assert!(done, "after {old:?}, found {:?}", title());
        now().unwrap()
    };
    let address = json::parse(&format!(r#"{{"url":"{url}"}}"#))?.into_owned();
    b.command("createTab", &address)?;
    let first = again("", "1 ");
    b.command("showCachedCopy", &Value::Null)?;
    let copy = again(&first, "1 ");
    b.command("loadBypassingContentBlocker", &Value::Null)?;
    again(&copy, "2 ");
    b.command("closeTab", &Value::Null)?;
    Ok(())
}

/// Ends the process of the page on screen, which shows an error until it loads again.
fn end_process(b: &Browser, app: &WindowApp) -> Result<()> {
    let view = b.view().unwrap();
    let pid = view.state()?.helper_pid();
    let end = |confirmed: bool| -> Result<()> {
        let payload = format!(r#"{{"processId":"webContent-{pid}","confirmed":{confirmed}}}"#);
        b.command("terminateProcess", &json::parse(&payload)?)
    };
    let failed = || view.state().is_ok_and(|state| state.error_domain() != 0);
    end(false)?;
    b.command("getPageMetrics", &Value::Null)?;
    assert!(!failed(), "ended without a confirmation");
    end(true)?;
    assert!(app.run_until(WAIT, failed), "the process goes on");
    // It is no longer in the list: nothing is left to end.
    end(true)?;
    b.command("reload", &Value::Null)?;
    // The old title stays under the error.
    assert!(app.run_until(WAIT, || !failed()), "the error stays");
    loaded(b, app, "/little", "Loaded");
    Ok(())
}

/// Little windows, links of other apps, the Process Manager and a Peek that becomes a tab.
pub fn exercise(b: &Browser, app: &WindowApp, url: &str) -> Result<()> {
    popup(b, app)?;
    past_errors(b, app)?;
    let start = b.active();

    // The start card opens on the command bar, and a navigation turns it into the page's window.
    b.choose("newLittleWindow");
    assert_eq!(b.littles(), [None]);
    b.post_little(&format!(
        r#"{{"action":"navigate","payload":{{"url":"{url}little"}}}}"#
    ));
    let little = || b.littles().pop().flatten();
    let shows = |suffix: &str| {
        little().is_some_and(|view| {
            view.state()
                .is_ok_and(|s| !s.loading() && s.url().ends_with(suffix))
        })
    };
    assert!(app.run_until(WAIT, || shows("/little")), "Little page");
    assert_eq!(b.active(), start, "a Little window is no tab");

    // Its live page becomes the active tab.
    let page = little();
    b.post_little(r#"{"action":"littleOpenInSpace"}"#);
    assert_eq!(b.view(), page);
    assert!(app.run_until(WAIT, || b.littles().is_empty()));
    let adopted = b.active().unwrap();
    assert_ne!(Some(adopted), start);

    // Closed instead, it is the last tab to reopen.
    b.post(
        "core",
        r#"{"action":"setSetting","payload":{"key":"externalLinkDefault","value":"little"}}"#,
    );
    b.open_link(&format!("{url}closed"))?;
    assert!(app.run_until(WAIT, || shows("/closed")), "link in a Little");
    b.post_little(r#"{"action":"littleClose"}"#);
    assert!(app.run_until(WAIT, || b.littles().is_empty()));
    b.command("restoreClosedTab", &Value::Null)?;
    loaded(b, app, "/closed", "Loaded");

    // Without a rule, a link opens in the space on screen, in a blank tab when there is one.
    b.post(
        "core",
        r#"{"action":"setSetting","payload":{"key":"externalLinkDefault","value":""}}"#,
    );
    b.command("createTab", &Value::Null)?;
    let blank = b.active();
    b.open_link(&format!("{url}outside"))?;
    assert_eq!(b.active(), blank);
    loaded(b, app, "/outside", "Loaded");
    b.open_link("javascript:alert(1)")?;
    assert_eq!(b.active(), blank);

    let tab = |id| -> Result<Value<'static>> {
        let id = lilo_core::handler::tabs::format_id(id);
        Ok(json::parse(&format!(r#"{{"tabId":"{id}"}}"#))?.into_owned())
    };
    b.command("getProcessSnapshot", &Value::Null)?;
    b.command("requestTabPreview", &tab(adopted)?)?;
    for command in ["getAppIcons", "getRunningApps", "startWindowDrag"] {
        b.command(command, &Value::Null)?;
    }
    b.command(
        "getAppNames",
        &json::parse(r#"{"ids":["com.example.none"]}"#)?,
    )?;
    b.command("getPageMetrics", &Value::Null)?;
    b.command("requestBrowserStateSync", &Value::Null)?;
    b.command("focusProcessTab", &tab(adopted)?)?;
    assert_eq!(b.active(), Some(adopted));
    b.command("reloadProcessTab", &tab(adopted)?)?;
    loaded(b, app, "/little", "Loaded");
    end_process(b, app)?;
    b.command("closeProcessTab", &tab(adopted)?)?;
    assert_ne!(b.active(), Some(adopted));

    // A Peek opened as a tab keeps its page.
    let link = json::parse(&format!(r#"{{"url":"{url}peek"}}"#))?.into_owned();
    b.command("peekURL", &link)?;
    let peek = || {
        let state = b.peek().and_then(|view| view.state().ok());
        state.is_some_and(|s| !s.loading() && s.title() == "Loaded")
    };
    assert!(app.run_until(WAIT, peek), "Peek");
    let view = b.peek();
    b.command("openPeek", &Value::Null)?;
    assert_eq!(b.view(), view);
    Ok(())
}
