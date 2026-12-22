//! Terminals from the menus and the interface, their page, and the changes of a repository.
use super::{Browser, Result, WAIT, WindowApp, json};
use lilo_core::handler::tabs::format_id;
use lilo_store::tabs::Id;
use std::{fs, path::Path, process::Command};
use stitch_sdk::{ViewHandle, window::MenuItem};

fn send(b: &Browser, action: &str, payload: &str) -> Result<()> {
    b.command(action, &json::parse(payload)?)
}

/// The window's terminal once its screen has `text`.
pub fn printed(b: &Browser, app: &WindowApp, text: &str) -> Id {
    let tab = b.active().unwrap();
    let shown = || b.terminal_text(tab);
    let done = app.run_until(WAIT, || shown().is_some_and(|screen| screen.contains(text)));
    assert!(done, "no {text} in {:?}", shown());
    tab
}

pub fn git(folder: &Path, args: &[&str]) -> Result<()> {
    let mut git = Command::new("git");
    git.args([
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.com",
        "-c",
        "commit.gpgsign=false",
    ]);
    assert!(git.args(args).current_dir(folder).status()?.success());
    Ok(())
}

pub fn exercise(b: &Browser, app: &WindowApp, root: &Path) -> Result<()> {
    let home = root.join("shell");
    fs::create_dir(&home)?;
    fs::write(home.join("one.txt"), "one\n")?;
    git(&home, &["init", "-q", "-b", "main"])?;
    git(&home, &["add", "."])?;
    git(&home, &["commit", "-qm", "first"])?;
    fs::write(home.join("one.txt"), "two\n")?;
    b.terminals_in(Path::new("/bin/sh"), &home);
    let (web, page) = (b.active().unwrap(), b.view().unwrap());

    b.choose("newTerminal");
    let first = b.active().unwrap();
    assert!(app.run_until(WAIT, || {
        b.terminal_text(first).is_some_and(|text| !text.is_empty())
    }));
    // The page takes the keys by itself.
    let view = b.view().unwrap();
    let drawn = |view: ViewHandle, title: &str| {
        let shows = || {
            let state = view.state();
            state.is_ok_and(|s| !s.loading() && s.title() == title && s.error_domain() == 0)
        };
        assert!(app.run_until(WAIT, shows), "{title} did not load");
    };
    drawn(view, "Terminal");
    b.window().dispatch_ui_key_text(b.child(), 0, "#")?;
    printed(b, app, "#");
    let to = |text: &str| format!(r#"{{"tabId":"{}","text":"{text}"}}"#, format_id(first));
    send(b, "answerTerminal", &to("\\u0015echo one; echo two\\r"))?;
    printed(b, app, "\ntwo");

    // An address opens beside it, and the page's own commands leave it alone.
    b.choose("zoomIn");
    b.choose("zoomReset");
    send(b, "findInPage", r#"{"query":"two"}"#)?;
    b.choose("reload");
    assert_eq!((b.active(), b.view()), (Some(first), Some(view)));
    assert!(!b.menu_state("reload").unwrap().enabled);
    assert!(b.menu_state("zoomIn").unwrap().enabled);

    b.choose("newTerminalBelow");
    let below = b.active().unwrap();
    assert_ne!(below, first);
    assert!(b.menu_state("closeSplitView").unwrap().enabled);
    send(b, "closeTab", "null")?;
    assert_eq!(b.active(), Some(first));

    send(
        b,
        "runInTerminal",
        r#"{"command":"echo typed$((1+1)); sleep 60","split":true}"#,
    )?;
    printed(b, app, "typed2");
    send(b, "getKeepAwakeState", "null")?;
    let awake = || b.menu_state("keepAwakeUntilDone").unwrap();
    // `/bin/sh` tells nothing of what it runs.
    assert!(app.run_until(WAIT, || awake().enabled));
    assert!(!awake().checked);
    b.choose("keepAwakeUntilDone");
    assert!(awake().checked);
    let sleeps = || {
        b.menu("terminals")
            .iter()
            .any(|item| matches!(item, MenuItem::Separator))
    };
    assert!(sleeps());
    send(b, "letSleep", "null")?;
    assert!(!sleeps());
    send(b, "getTerminalOptions", "{}")?;
    send(b, "terminalCompletions", r#"{"query":""}"#)?;
    send(
        b,
        "requestTabPreview",
        &format!(r#"{{"tabId":"{}"}}"#, format_id(first)),
    )?;
    send(
        b,
        "revealTerminal",
        &format!(r#"{{"tabId":"{}"}}"#, format_id(first)),
    )?;
    assert_eq!(b.active(), Some(first));

    // A program that rings the bell waits for an answer.
    send(
        b,
        "answerTerminal",
        &to("echo asks; cat; printf '\\\\007'\\r"),
    )?;
    // An end of file typed at the prompt would close the shell.
    printed(b, app, "\nasks");
    b.command("switchTab", &crate::payload("id", web))?;
    send(b, "answerTerminal", &to("\\u0004"))?;
    let waits = || b.menu_state("showNextWaitingTerminal").unwrap().enabled;
    assert!(app.run_until(WAIT, waits));
    assert!(b.menu("terminals").len() >= 2);
    b.choose("showNextWaitingTerminal");
    assert_eq!(b.active(), Some(first));

    // Changes over the terminal, then kept beside it.
    b.choose("showChanges");
    let changes = b.peek().unwrap();
    drawn(changes, "Changes");
    send(b, "showChanges", "{}")?;
    assert_eq!(b.peek(), None);
    send(b, "showChanges", "{}")?;
    let changes = b.peek().unwrap();
    send(b, "openPeek", "{}")?;
    assert_eq!((b.peek(), b.view()), (None, Some(changes)));
    send(b, "closeTab", "null")?;

    // A closed terminal comes back with its screen.
    b.command("switchTab", &crate::payload("id", first))?;
    send(b, "closeTab", "null")?;
    assert_eq!(b.terminal_text(first), None);
    send(b, "restoreClosedTerminal", r#"{"index":0}"#)?;
    assert_eq!(b.active(), Some(first));
    printed(b, app, "\ntwo");
    send(b, "closeTab", "null")?;
    b.command("switchTab", &crate::payload("id", web))?;
    assert_eq!((b.active(), b.view()), (Some(web), Some(page)));
    Ok(())
}
