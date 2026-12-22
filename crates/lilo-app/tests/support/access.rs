//! What the system reads of the terminal and of the changes, and a way through the app with keys alone.
use super::{
    Browser, Result, Value, WAIT, WindowApp, json, loaded,
    terminal::{git, printed},
    terminals::{shell, shows},
    tools::ask,
    visibility::address,
};
use std::{fs, path::Path, sync::mpsc, time::Duration};
use stitch_sdk::ViewHandle;

const TAB: (u16, &str) = (48, "\t");
const ENTER: (u16, &str) = (36, "\r");
const ESCAPE: (u16, &str) = (53, "\u{1b}");

/// Speaks to the page as its developer tools do.
fn inspect(
    app: &WindowApp,
    view: ViewHandle,
    method: &str,
    params: &str,
) -> Result<Value<'static>> {
    let (tell, told) = mpsc::channel();
    let inspector = view.open_inspector(move |message| {
        let _ = tell.send(message.to_owned());
    })?;
    inspector.send(&format!(
        r#"{{"id":1,"method":"{method}","params":{params}}}"#
    ))?;
    let mut reply = None;
    app.run_until(WAIT, || {
        reply = told.try_iter().find_map(|message: String| {
            let message = json::parse(&message).ok()?.into_owned();
            (message.get("id")?.as_i64() == Some(1)).then_some(message)
        });
        reply.is_some()
    });
    let reply = reply.ok_or("no answer")?;
    Ok(reply.get("result").ok_or("refused")?.clone())
}

/// One line for each element the system reads: its role, its name, then what is true of it.
fn tree(app: &WindowApp, view: ViewHandle) -> Result<String> {
    let tree = inspect(app, view, "Accessibility.getFullAXTree", "{}")?;
    let nodes = tree.get("nodes").and_then(Value::as_array).unwrap();
    let mut out = String::new();
    for node in nodes {
        if node.get("ignored").is_some_and(Value::truthy) {
            continue;
        }
        let of = |key| node.get(key).and_then(|v| v.get("value")?.as_str());
        out.push_str(of("role").unwrap_or_default());
        out.push(' ');
        out.push_str(of("name").unwrap_or_default());
        let properties = node.get("properties").and_then(Value::as_array);
        for property in properties.unwrap_or_default() {
            let value = property.get("value").and_then(|v| v.get("value"));
            let on = value.is_some_and(|v| v.truthy() && v.as_str() != Some("false"));
            if let Some(name) = property.get("name").and_then(Value::as_str).filter(|_| on) {
                out.push_str(" +");
                out.push_str(name);
            }
        }
        out.push('\n');
    }
    Ok(out)
}

/// The tree once it has a line that starts with each of `lines`.
fn reads(app: &WindowApp, view: ViewHandle, lines: &[&str]) -> Result<String> {
    let mut last = String::new();
    for _ in 0..50 {
        last = tree(app, view)?;
        let has = |line: &&str| last.lines().any(|known| known.starts_with(*line));
        if lines.iter().all(has) {
            return Ok(last);
        }
        app.run_until(Duration::from_millis(100), || false);
    }
    let gone: Vec<_> = lines
        .iter()
        .filter(|line| !last.lines().any(|known| known.starts_with(**line)))
        .collect();
    Err(format!("no {gone:?} in\n{last}").into())
}

pub fn exercise(b: &Browser, app: &WindowApp, url: &str, root: &Path) -> Result<()> {
    let home = root.join("access");
    let project = home.join("orchard");
    fs::create_dir_all(&project)?;
    fs::write(project.join("a.txt"), "left\nkept\n")?;
    fs::write(project.join("b.txt"), "one\n")?;
    git(&project, &["init", "-q", "-b", "main"])?;
    git(&project, &["add", "a.txt", "b.txt"])?;
    git(&project, &["commit", "-qm", "first"])?;
    fs::write(project.join("a.txt"), "came\nkept\n")?;
    fs::write(project.join("b.txt"), "one\ntwo\n")?;
    b.terminals_in(&shell(&home)?, &project);
    let press = |(code, text): (u16, &str)| b.window().dispatch_ui_key_text(b.child(), code, text);
    let settle = || app.run_until(Duration::from_millis(500), || false);

    // A tab opened from the keyboard, whose page has the keys once it is there.
    let first = b.active();
    b.choose("newTab");
    shows(b, app, "document.hasFocus()", "false")?;
    settle();
    address::type_text(b, &format!("{url}keys"))?;
    address::submit(b)?;
    loaded(b, app, "/keys", "Loaded");
    let (web, page) = (b.active().unwrap(), b.view().unwrap());
    assert_ne!(Some(web), first);
    let titled = |want: &str| {
        let known = || page.state().is_ok_and(|state| state.title() == want);
        assert!(
            app.run_until(WAIT, known),
            "{want}: {:?}",
            page.state().unwrap().title()
        );
    };
    press((0, "a"))?;
    titled("a");

    // Past the page's one field, Tab leaves the page for the interface; the address bar gives the keys back.
    press(TAB)?;
    shows(
        b,
        app,
        "document.activeElement.tagName + document.hasFocus()",
        "\"TEXTAREAtrue\"",
    )?;
    press(TAB)?;
    shows(b, app, "document.hasFocus()", "false")?;
    b.choose("address");
    settle();
    press(ESCAPE)?;
    shows(b, app, "document.hasFocus()", "true")?;

    // Settings, then a dialog, cover the page and leave it as it was.
    b.choose("openSettings");
    assert!(app.run_until(WAIT, || b.view().is_none()));
    settle();
    press(ESCAPE)?;
    assert!(app.run_until(WAIT, || b.view() == Some(page)));
    b.choose("openClearBrowsingData");
    assert!(app.run_until(WAIT, || b.view().is_none()));
    settle();
    press(ESCAPE)?;
    settle();
    assert_eq!(b.view(), None, "Escape closes the dialog alone");
    press(ESCAPE)?;
    assert!(app.run_until(WAIT, || b.view() == Some(page)));
    shows(b, app, "document.hasFocus()", "true")?;

    // A terminal takes the keys, Tab included, and its screen and what a command prints are read.
    b.choose("newTerminal");
    let shell = printed(b, app, "ready>");
    let terminal = b.view().unwrap();
    shows(b, app, "document.hasFocus()", "true")?;
    address::type_text(b, "ls a.t")?;
    press(TAB)?;
    printed(b, app, "ls a.txt");
    press(ENTER)?;
    let read = reads(
        app,
        terminal,
        &["main Terminal", "textbox Terminal", "StaticText a.txt"],
    )?;
    let field = read
        .lines()
        .find(|line| line.starts_with("textbox "))
        .unwrap();
    assert!(field.contains("+focused"), "{read}");
    shows(
        b,
        app,
        "document.getElementById('said').textContent.includes('a.txt')",
        "true",
    )?;

    // The changes tell each file, each line taken out and put in, and what is chosen.
    b.choose("showChanges");
    let changes = b.peek().unwrap();
    let read = reads(
        app,
        changes,
        &[
            "main Changes",
            "navigation 2 files",
            "radiogroup Comparison",
            "radiogroup Diff Layout",
            "heading a.txt Modified 1 added, 1 removed",
            "cell Removed line 1: left",
            "cell Added line 1: came",
            "cell Added line 2: two",
            "StaticText 2 files, 2 added, 1 removed",
        ],
    )?;
    assert!(!read.contains("\ntable "), "{read}");
    let here = |script: &str, expected: &str| super::tools::answers(app, changes, script, expected);
    let copied = "(getSelection().selectAllChildren(document.querySelector('.lines')), getSelection().toString())";
    let copied = ask(app, changes, copied)?;
    assert!(
        copied.contains("came") && !copied.contains("Added line"),
        "{copied}"
    );
    ask(app, changes, "getSelection().empty()")?;

    // Each stop of Tab is on a control, and a file folded stays under the keys.
    here("document.activeElement.id", "\"diff\"")?;
    press(TAB)?;
    let on = "document.activeElement.textContent.slice(0, 5) + document.activeElement.ariaExpanded";
    here(on, "\"a.txttrue\"")?;
    press(ENTER)?;
    here(on, "\"a.txtfalse\"")?;
    press(ENTER)?;
    here(on, "\"a.txttrue\"")?;
    ask(
        app,
        changes,
        "document.querySelector('#layout [tabindex=\"0\"]').focus()",
    )?;
    press((124, "\u{f703}"))?;
    here(
        "document.activeElement.textContent + document.activeElement.ariaChecked",
        "\"Splittrue\"",
    )?;
    here("document.querySelectorAll('.split td.add').length", "2")?;
    press((123, "\u{f702}"))?;
    here(
        "document.activeElement.textContent + document.activeElement.ariaChecked",
        "\"Unifiedtrue\"",
    )?;
    here("document.querySelectorAll('td.add').length", "2")?;

    // More contrast marks the changed lines with more than a tint.
    let edge = "matchMedia('(prefers-contrast: more)').matches + getComputedStyle(document.querySelector('td.add')).boxShadow";
    here(edge, "\"falsenone\"")?;
    press(ESCAPE)?;
    assert!(app.run_until(WAIT, || b.peek().is_none()));
    shows(b, app, "document.hasFocus()", "true")?;

    b.command("closeTab", &crate::payload("id", shell))?;
    b.command("closeTab", &crate::payload("id", web))?;
    Ok(())
}
