//! Chromium's `DevTools` on a page, from the Develop menu. Needs `make devtools-frontend`.
use super::{Browser, Result, WAIT, WindowApp, desk, fixture, tools};
use desk::{Desk, text};
use std::time::Duration;
use stitch_sdk::{Context, ViewHandle};

const PAGE: &str =
    "<!doctype html><title>Inspected</title><body onclick='document.title=\"Clicked\"'>
<main id='picked' style='position:fixed;inset:0'></main></body>";

/// Looks for `selector` in the front end, through its shadow trees, and gives what `read` says of each match.
fn front(selector: &str, read: &str) -> String {
    format!(
        "(() => {{ const found = []; const walk = (root) => {{
found.push(...root.querySelectorAll({selector:?}));
for (const e of root.querySelectorAll('*')) if (e.shadowRoot) walk(e.shadowRoot); }};
walk(document); return found.map((e) => {read}).join(' '); }})()"
    )
}

fn shows(app: &WindowApp, view: ViewHandle, script: &str, wanted: &str) -> Result<()> {
    let mut last = String::new();
    for _ in 0..100 {
        // The front end that a navigation ends does not answer.
        last = tools::ask(app, view, script).unwrap_or_default();
        if last.contains(wanted) {
            return Ok(());
        }
        app.run_until(Duration::from_millis(100), || false);
    }
    Err(format!("DevTools shows {last}, not {wanted}").into())
}

pub fn exercise(b: &Browser, app: &WindowApp) -> Result<()> {
    let context = Context::new()?;
    let desk = Desk::new(b, app, &context)?;
    let package = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Vendor");
    assert!(
        package.join("devtools-frontend/devtools_app.html").exists(),
        "make devtools-frontend has not run"
    );
    desk.open(&fixture::serve(PAGE.as_bytes())?, "Inspected")?;
    let page = b.view().unwrap();

    let panel = front("[role=tab][aria-selected=true]", "e.id");
    for (command, tab) in [
        ("showInspector", "tab-elements"),
        ("showConsole", "tab-console"),
        ("showSources", "tab-sources"),
        ("profilePage", "tab-timeline"),
    ] {
        assert!(b.menu_state(command).unwrap().enabled, "{command}");
        b.choose(command);
        let [tools] = b.devtools()[..] else {
            panic!("{command}: one window for one page")
        };
        shows(app, tools, &panel, tab)?;
    }
    let [tools] = b.devtools()[..] else { panic!() };
    let connected = || {
        let state = tools.state();
        state.is_ok_and(|state| state.title().starts_with("DevTools - 127.0.0.1"))
    };
    assert!(app.run_until(WAIT, connected), "{}", super::told(tools));

    // The next click picks an element, and the page does not hear it.
    b.choose("inspectElement");
    tools::answers(app, page, "!!globalThis.liloPick", "true")?;
    shows(app, tools, &panel, "tab-elements")?;
    let selected = front(".elements-disclosure li.selected", "e.textContent");
    shows(app, tools, &selected, "<")?;
    desk.click(0.6, 0.5)?;
    shows(app, tools, &selected, "picked")?;
    assert_eq!(page.state()?.title(), "Inspected");

    // They go with their page.
    desk.run("closeTab", "null")?;
    assert!(app.run_until(WAIT, || b.devtools().is_empty()));

    // Unlocked, the menu bar has the developer's own items (menus/tests.rs).
    desk.run("unlockDeveloperTools", "null")?;
    b.post("core", r#"{"action":"getSettings"}"#);
    desk.hears("settingsLoaded", |e| {
        text(e.get("settings").unwrap(), "developerToolsUnlocked") == "true"
    });
    b.choose(r#"{"event":"openProcessManager"}"#);
    desk.hears("openProcessManager", |_| true);
    desk.idle();
    Ok(())
}
