pub mod access;
pub mod addons;
pub mod agents;
pub mod around;
pub mod captures;
pub mod choices;
pub mod control;
pub mod cursor;
pub mod desk;
pub mod devtools;
pub mod editor;
pub mod events;
pub mod extensions;
pub mod files;
pub mod fixture;
pub mod focus;
pub mod glance;
pub mod guard;
pub mod hang;
pub mod history;
pub mod intents;
pub mod keys;
pub mod little;
pub mod locks;
pub mod menus;
pub mod onboarding;
pub mod pages;
pub mod peek;
pub mod quit;
pub mod remote;
pub mod services;
pub mod settings;
pub mod share;
pub mod shell;
pub mod sleep;
pub mod split;
pub mod store;
pub mod system;
pub mod talk;
pub mod terminal;
pub mod terminals;
pub mod tools;
pub mod visibility;
use super::{Browser, Result, WAIT};
use stitch_sdk::{
    ViewHandle,
    json::{self, Value},
    window::WindowApp,
};

pub fn frame(view: ViewHandle) -> u32 {
    let Ok(s) = view.state() else { return 0 };
    s.title().parse().unwrap_or_default()
}

pub fn click_and_type(b: &Browser, app: &WindowApp, view: ViewHandle, x: f64) -> Result<u32> {
    let edits = frame(view) / 1_000_000;
    let (width, height) = b.window().content_size();
    b.window()
        .dispatch_ui_mouse_click(b.child(), width * x, height * 0.5)?;
    if !app.run_until(WAIT, || frame(view) > 1) {
        let s = view.state()?;
        return Err(format!("click stalled at {} on {}", s.title(), s.url()).into());
    }
    b.window().dispatch_ui_key_text(b.child(), 0, "a")?;
    let edited = || frame(view) / 1_000_000 > edits;
    assert!(app.run_until(WAIT, edited), "edit missing after click");
    Ok(frame(view))
}

/// What a page shows, for a check that fails.
pub fn told(view: ViewHandle) -> String {
    view.state().map_or_else(
        |error| error.to_string(),
        |s| {
            let (error, code) = (s.error_domain(), s.error_code());
            let (title, url, loading) = (s.title(), s.url(), s.loading());
            format!("{title:?} at {url}, loading {loading}, error {error} {code}")
        },
    )
}

pub fn loaded(b: &Browser, app: &WindowApp, suffix: &str, title: &str) {
    let ready = || {
        b.view().is_some_and(|v| {
            v.state()
                .is_ok_and(|s| !s.loading() && s.title() == title && s.url().ends_with(suffix))
        })
    };
    let done = app.run_until(WAIT, ready);
    let found = b.view().map(told);
    assert!(done, "expected {title} at {suffix}, found {found:?}");
}

pub fn server() -> Result<String> {
    fixture::serve(concat!(
        "<body style='margin:0'><textarea style='width:100%;height:100vh'></textarea>",
        "<script>const field=document.querySelector('textarea');let n=0;function tick(){document.title=String(++n);requestAnimationFrame(tick)}",
        "if(location.pathname==='/destination'){localStorage.setItem('saved','yes');document.cookie='fixture=ok; Max-Age=3600; Path=/';document.cookie='session=ok; Path=/'}",
        "const restored=location.pathname==='/final' && localStorage.getItem('saved')==='yes' && document.cookie.includes('fixture=ok') && document.cookie.includes('session=ok');",
        "if(location.hash==='#metrics')setInterval(()=>document.title=innerWidth+':'+(++n),30);",
        "document.onkeydown=e=>{if(!n&&e.key==='a')document.title=e.key};",
        "field.onpointerdown=()=>document.title='down';field.onpointerup=()=>document.title='up';",
        "field.onclick=()=>{if(location.pathname==='/left')n+=100000;if(document.activeElement===field)tick();else document.title='unfocused'};",
        "field.oninput=()=>document.title=String(n+=1000000);requestAnimationFrame(()=>{if(!n)document.title=restored?'Restored':'Loaded'});</script></body>"
    ).as_bytes())
}

pub fn follow_redirect(b: &Browser, app: &WindowApp, url: &str) -> Result<()> {
    let view = b.view().unwrap();
    b.command(
        "navigate",
        &json::parse(&format!(r#"{{"url":"{url}go"}}"#))?,
    )?;
    loaded(b, app, "/final", "Loaded");
    assert!(view.state()?.history_count() > 1);
    Ok(())
}
