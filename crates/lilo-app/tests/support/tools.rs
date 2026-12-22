use super::{Browser, Result, Value, WAIT, WindowApp, fixture, json, loaded};
use crate::restore::probe;
use lilo_core::{handler::tabs::format_id, page};
use std::{sync::mpsc, time::Duration};
use stitch_sdk::{Context, ViewHandle};

/// An article whose click opens a window, and which tries to open one alone on /asks.
const PAGE: &str = concat!(
    "<!doctype html><title>Loaded</title><body style='margin:0;min-height:100vh'><article><h1>Rivers</h1>",
    "<p>A river gathers the rain of a whole valley, and carries it slowly down to the plain, where it bends, ",
    "widens, and leaves the sand it brought from the hills on its inner banks, year after year.</p>",
    "<p>In spring the snow of the summits melts, and the water rises over the meadows, which keep part of it ",
    "for the summer, when the stream is low, and the herons walk between the stones to fish.</p>",
    "<p>People built mills along it, then bridges, then towns, and every one of them learned the same thing: ",
    "a river does not stay where it is put, and it is wiser to leave it some room, and to wait.</p></article>",
    "<script>onclick=()=>open('/opened');if(opener)document.title='Opened';",
    "if(location.pathname==='/asks')setTimeout(()=>open('/unasked'),50)</script></body>"
);

/// The page's answer to `script`, as JSON.
pub fn ask(app: &WindowApp, view: ViewHandle, script: &str) -> Result<String> {
    let (tell, told) = mpsc::channel();
    view.evaluate(script, move |answer| {
        let _ = tell.send(answer);
    })?;
    let mut answer = None;
    app.run_until(WAIT, || {
        answer = told.try_recv().ok();
        answer.is_some()
    });
    Ok(answer.ok_or("the page does not answer")??)
}

fn answers(app: &WindowApp, view: ViewHandle, script: &str, expected: &str) -> Result<()> {
    let mut last = String::new();
    for _ in 0..50 {
        last = ask(app, view, script)?;
        if last == expected {
            return Ok(());
        }
        app.run_until(Duration::from_millis(100), || false);
    }
    Err(format!("{script}: {last}, expected {expected}").into())
}

/// Captures are not taken here: they replace what the person running this has copied.
pub fn exercise(b: &Browser, app: &WindowApp) -> Result<()> {
    let first = b.active().unwrap();
    let url = fixture::serve(PAGE.as_bytes())?;
    let run = |action: &str, payload: &str| b.command(action, &json::parse(payload)?);
    run("createTab", &format!(r#"{{"url":"{url}read"}}"#))?;
    loaded(b, app, "/read", "Loaded");
    let (tab, view) = (b.active().unwrap(), b.view().unwrap());

    let reading = "document.documentElement.classList.contains('lilo-reader-active')";
    b.command("toggleReader", &Value::Null)?;
    answers(app, view, reading, "true")?;
    b.command("toggleReader", &Value::Null)?;
    let left = || view.state().is_ok_and(|state| state.loading());
    app.run_until(Duration::from_secs(1), left);
    loaded(b, app, "/read", "Loaded");
    answers(app, view, reading, "false")?;

    // What the system's translator would give back is made up here: it could ask for a language's download.
    let script = include_str!("../../src/tools/translate.js");
    let own = ask(app, view, "document.body.innerHTML")?;
    let texts = ask(app, view, script)?;
    assert!(texts.contains(r#""texts":["Rivers","A river"#), "{texts}");
    ask(app, view, "liloTranslation.put(0, ['Fleuves'])")?;
    let title = "document.querySelector('h1').textContent";
    answers(app, view, title, r#""Fleuves""#)?;
    let added = "(document.querySelector('article').append('A late text'), liloTranslation.next())";
    assert_eq!(ask(app, view, added)?, r#"["A late text"]"#);
    ask(app, view, "liloTranslation.put(0, ['Un ajout'])")?;
    b.command("translatePage", &Value::Null)?;
    answers(app, view, title, r#""Rivers""#)?;
    let restored = ask(app, view, "document.body.innerHTML")?;
    assert_eq!(restored.replace("A late text", ""), own);

    let device = "[innerWidth, innerHeight, devicePixelRatio]";
    let before = ask(app, view, device)?;
    let phone = r#"{"width":375,"height":500,"deviceScaleFactor":3}"#;
    run("setResponsiveMode", phone)?;
    answers(app, view, device, "[375,500,3]")?;
    b.command("toggleResponsiveMode", &Value::Null)?;
    answers(app, view, device, &before)?;

    b.command("viewPageSource", &Value::Null)?;
    let shown = app.run_until(WAIT, || b.active() != Some(tab));
    assert!(shown, "no source tab");
    let source = b.view().unwrap();
    let titled = || {
        let state = source.state();
        state.is_ok_and(|state| state.title() == format!("view-source:{url}read"))
    };
    assert!(app.run_until(WAIT, titled), "the source does not show");
    let text = ask(app, source, "document.body.textContent")?;
    assert!(text.contains("<h1>Rivers</h1>"), "{text}");
    b.command("closeTab", &Value::Null)?;
    b.command("switchTab", &crate::payload("id", tab))?;

    let (width, height) = b.window().content_size();
    let window = b.window();
    window.dispatch_ui_mouse_click(b.child(), width * 0.6, height * 0.5)?;
    let opened = app.run_until(WAIT, || b.active() != Some(tab));
    assert!(opened, "the page's window did not open");
    loaded(b, app, "/opened", "Opened");
    b.command("closeTab", &Value::Null)?;
    b.command("switchTab", &crate::payload("id", tab))?;

    run("navigate", &format!(r#"{{"url":"{url}asks"}}"#))?;
    loaded(b, app, "/asks", "Loaded");
    let moved = || b.active() != Some(tab);
    let unasked = app.run_until(Duration::from_secs(1), moved);
    assert!(!unasked, "a window opened without a click");
    b.command("allowPopups", &crate::payload("tabId", tab))?;
    b.command("reload", &Value::Null)?;
    assert!(app.run_until(WAIT, moved), "an allowed window is refused");
    loaded(b, app, "/unasked", "Opened");
    b.command("closeTab", &Value::Null)?;
    b.command("closeTab", &crate::payload("id", tab))?;
    assert!(page::view(tab).is_none());
    b.command("switchTab", &crate::payload("id", first))?;
    Ok(())
}

/// What the interface hears of the shown page's tools.
pub fn check_events(b: &Browser, app: &WindowApp) -> Result<()> {
    let context = Context::new()?;
    let mut observer = probe::watch(&context)?;
    let mut hears = |name: &str, holds: &dyn Fn(&Value<'_>) -> bool| {
        probe::wait(app, &mut observer.page, name, holds);
    };
    let tab = format_id(b.active().unwrap());
    let run = |action: &str, payload: &str| b.command(action, &json::parse(payload)?);
    run("requestTabPreview", &format!(r#"{{"tabId":"{tab}"}}"#))?;
    hears("tabPreviewReady", &|msg| {
        let text = |key| msg.get(key).and_then(Value::as_str);
        let image = text("image").unwrap_or_default();
        text("tabId") == Some(&*tab) && image.starts_with("data:image/jpeg;base64,/9j/")
    });
    run("setWallpaperColorWatch", r#"{"enabled":true}"#)?;
    hears("wallpaperColorChanged", &|msg| msg.get("color").is_some());
    run("setWallpaperColorWatch", r#"{"enabled":false}"#)?;
    let active = |on| move |msg: &Value<'_>| msg.get("active").is_some_and(Value::truthy) == on;
    run("setResponsiveMode", r#"{"width":375,"height":500}"#)?;
    hears("responsiveModeChanged", &active(true));
    b.command("setResponsiveMode", &Value::Null)?;
    hears("responsiveModeChanged", &active(false));
    Ok(())
}
