//! Chromium's `DevTools` on a page, from the Develop menu. Needs `make devtools-frontend`.
use super::{Browser, Result, WAIT, WindowApp, desk, fixture, tools};
use desk::{Desk, text};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};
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

/// An extension with a panel of its own, which hears when it shows and hides.
fn panels(dir: &Path) -> Result<PathBuf> {
    let folder = dir.join("Panels");
    fs::create_dir(&folder)?;
    for (file, content) in [
        (
            "manifest.json",
            r#"{"manifest_version":3,"name":"Panels","version":"1.0","devtools_page":"tools.html"}"#,
        ),
        ("tools.html", "<script src=tools.js></script>"),
        (
            "tools.js",
            r#"chrome.devtools.panels.create("Mine", "", "panel.html", panel => {
  let shown = 0;
  panel.onShown.addListener(() => localStorage.shown = ++shown);
  panel.onHidden.addListener(() => localStorage.hidden = shown);
});"#,
        ),
        (
            "panel.html",
            "<title>A panel</title><script src=panel.js></script>",
        ),
        (
            "panel.js",
            r#"chrome.devtools.inspectedWindow.eval("document.title", title => document.title = "On " + title);"#,
        ),
    ] {
        fs::write(folder.join(file), content)?;
    }
    Ok(folder)
}

pub fn exercise(b: &Browser, app: &WindowApp, dir: &Path) -> Result<()> {
    let context = Context::new()?;
    let desk = Desk::new(b, app, &context)?;
    let package = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Vendor");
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

    // An extension that starts adds its panel to what is open, beside the front end.
    assert!(b.devtools_panel().is_none());
    desk.pick(panels(dir)?.to_str());
    desk.say(true);
    b.choose("loadUnpackedExtension");
    desk.takes("confirm");
    let bar = || b.devtools_panel();
    assert!(app.run_until(WAIT, || bar().is_some()), "no panel");
    let (window, child, panel) = bar().unwrap();
    assert!(panel.is_none(), "the front end stays");
    // The bar names its panels in a frame of its own.
    app.run_until(Duration::from_millis(400), || false);
    let choose = |at: f64| window.dispatch_ui_mouse_click(child, at, 14.);
    choose(100.)?;
    let page_of = || bar().and_then(|(_, _, panel)| panel);
    let titled = || {
        let state = page_of().and_then(|panel| panel.state().ok());
        state.is_some_and(|state| state.title() == "On Inspected")
    };
    assert!(
        app.run_until(WAIT, titled),
        "{:?}",
        page_of().map(super::told)
    );
    let panel = page_of().unwrap();
    shows(app, panel, "localStorage.shown", "1")?;
    choose(30.)?;
    assert!(app.run_until(WAIT, || page_of().is_none()));
    shows(app, tools, &selected, "picked")?;
    // The same page comes back, then a command shows the front end again.
    choose(100.)?;
    assert!(app.run_until(WAIT, || page_of() == Some(panel)));
    shows(app, panel, "localStorage.hidden + localStorage.shown", "12")?;
    b.choose("showConsole");
    assert!(page_of().is_none());
    // The bar goes with the extension.
    let id = (1..50).map(|n| format!("unpacked-{n}"));
    let own = |id: &String| {
        let row = b.extension_row(id);
        row.is_some_and(|row| row.contains(r#""name":"Panels""#))
    };
    let id = id.into_iter().find(own).unwrap();
    desk.run("uninstallExtension", &format!(r#"{{"id":"{id}"}}"#))?;
    assert!(app.run_until(WAIT, || bar().is_none()));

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
