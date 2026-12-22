//! Terminals of a shell that tells what it runs: their activity, those that wait, what completes a command, their
//! themes, their context menu, and those that were closed.
use super::{
    Browser, Result, Value, WAIT, WindowApp, json,
    outside::Desk,
    terminal::{git, printed},
    tools::ask,
};
use crate::restore::probe;
use lilo_core::handler::tabs::format_id;
use lilo_store::tabs::Id;
use std::{
    cell::RefCell,
    fs,
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
};
use stitch_sdk::Context;

pub fn text<'a>(row: &'a Value<'_>, key: &str) -> &'a str {
    row.get(key).and_then(Value::as_str).unwrap_or_default()
}

pub fn rows<'a>(event: &'a Value<'_>, key: &str) -> &'a [Value<'a>] {
    event.get(key).and_then(Value::as_array).unwrap_or_default()
}

fn number(row: &Value<'_>, key: &str) -> i64 {
    row.get(key).and_then(Value::as_i64).unwrap_or_default()
}

/// Waits for the page of the active tab to answer `script` with `expected`.
fn shows(b: &Browser, app: &WindowApp, script: &str, expected: &str) -> Result<()> {
    let view = b.view().unwrap();
    let mut last = String::new();
    for _ in 0..100 {
        last = ask(app, view, script).unwrap_or_else(|error| error.to_string());
        if last == expected {
            return Ok(());
        }
        app.run_until(std::time::Duration::from_millis(50), || false);
    }
    Err(format!("{script}: {last}, expected {expected}").into())
}

/// A shell that reads `home` alone: `login` goes back to the user's own, and to what their shell reads there.
pub fn shell(home: &Path) -> Result<PathBuf> {
    fs::write(home.join(".zshrc"), "PROMPT='ready> '; unset HISTFILE\n")?;
    let shell = home.join("zsh");
    let own = format!(
        "#!/bin/sh\nHOME='{}' exec /bin/zsh -l \"$@\"\n",
        home.display()
    );
    fs::write(&shell, own)?;
    fs::set_permissions(&shell, fs::Permissions::from_mode(0o755))?;
    Ok(shell)
}

pub fn exercise(b: &Browser, app: &WindowApp, root: &Path) -> Result<()> {
    let desk = Desk::take();
    let home = root.join("terminals-home");
    fs::create_dir(&home)?;
    fs::write(home.join(".zsh_history"), "make harvest\n")?;
    fs::write(home.join("river.txt"), "slow\n")?;
    git(&home, &["init", "-q", "-b", "main"])?;
    git(&home, &["add", "river.txt"])?;
    git(&home, &["commit", "-qm", "first"])?;
    fs::write(home.join("river.txt"), "quick\n")?;
    let shell = shell(&home)?;
    b.terminals_in(&shell, &home);
    let run = |action: &str, payload: &str| b.command(action, &json::parse(payload)?);
    let web = b.active().unwrap();

    // A tab of its own, then panes on two sides of it.
    b.choose("newTerminal");
    let one = printed(b, app, "ready>");
    assert_ne!(one, web);
    shows(b, app, "innerWidth > 300 && innerHeight > 300", "true")?;
    let whole = ask(app, b.view().unwrap(), "[innerWidth, innerHeight]")?;
    let halves = |wide: &str, tall: &str| {
        format!("(([w, h]) => innerWidth {wide} && innerHeight {tall})({whole})")
    };
    b.choose("newTerminalBelow");
    assert_ne!(printed(b, app, "ready>"), one);
    shows(b, app, &halves("> w * 0.9", "< h * 0.6"), "true")?;
    b.command("closeTab", &Value::Null)?;
    assert_eq!(b.active(), Some(one));
    b.choose("newTerminalBeside");
    let two = printed(b, app, "ready>");
    assert_ne!(two, one);
    shows(b, app, &halves("< w * 0.6", "> h * 0.9"), "true")?;

    let context = Context::new()?;
    let observer = RefCell::new(probe::watch(&context)?);
    let hears = |name: &str, holds: &dyn Fn(&Value<'_>) -> bool| {
        observer.borrow_mut().hear(app, name, holds);
    };
    let active = |tab: Id, holds: &dyn Fn(&Value<'_>) -> bool| {
        let id = format_id(tab);
        hears("terminalActivity", &|e| {
            let mut rows = rows(e, "terminals").iter();
            rows.any(|row| text(row, "tabId") == id && holds(row))
        });
    };
    let answer = |tab: Id, keys: &str| {
        let id = format_id(tab);
        run(
            "answerTerminal",
            &format!(r#"{{"tabId":"{id}","text":"{keys}"}}"#),
        )
    };

    // A command from the command bar runs in a terminal of its own.
    run("runInTerminal", r#"{"command":"cat absent.txt"}"#)?;
    let failed = b.active().unwrap();
    assert!(failed != one && failed != two);
    active(failed, &|row| {
        text(row, "state") == "failed"
            && text(row, "command") == "cat absent.txt"
            && number(row, "exitCode") == 1
            && text(row, "gitBranch") == "main"
    });
    printed(b, app, "No such file");
    b.command("closeTab", &Value::Null)?;

    // Two programs ask while a page is shown: the first to ask is the first to be answered.
    b.command("switchTab", &crate::payload("id", web))?;
    let asks = r"sleep 0.2; printf 'which\\007 one? '; read it; echo took $it\r";
    for tab in [two, one] {
        answer(tab, asks)?;
        active(tab, &|row| number(row, "awaitingInputSince") > 0);
    }
    for next in [two, one, two] {
        b.choose("showNextWaitingTerminal");
        assert_eq!(b.active(), Some(next));
    }
    run(
        "revealTerminal",
        &format!(r#"{{"tabId":"{}"}}"#, format_id(one)),
    )?;
    assert_eq!(b.active(), Some(one));
    for tab in [one, two] {
        answer(tab, r"this\r")?;
        active(tab, &|row| {
            text(row, "state") == "succeeded" && number(row, "awaitingInputSince") == 0
        });
        assert!(b.terminal_text(tab).unwrap().contains("took this"));
    }
    assert!(!b.menu_state("showNextWaitingTerminal").unwrap().enabled);

    // What completes a command: the history at once, the programs once the shell told where they are.
    let complete = |query: &str| run("terminalCompletions", &format!(r#"{{"query":"{query}"}}"#));
    let found = |e: &Value<'_>, command: &str, source: &str| {
        let mut items = rows(e, "items").iter();
        items.any(|item| text(item, "command") == command && text(item, "source") == source)
    };
    complete("make h")?;
    hears("terminalCompletionResults", &|e| {
        found(e, "make harvest", "history")
    });
    complete("whoam")?;
    hears("terminalCompletionResults", &|e| {
        let there = found(e, "whoami", "command");
        if !there {
            complete("whoam").unwrap();
        }
        there
    });

    // A terminal at work, even in the shell itself, closes only once the user agrees, and comes back with its screen.
    answer(two, r"read reply\r")?;
    active(two, &|row| text(row, "command") == "read reply");
    let close = format!(r#"{{"id":"{}"}}"#, format_id(two));
    desk.answer(None);
    run("closeTab", &close)?;
    assert!(b.terminal_text(two).is_some());
    desk.answer(Some(""));
    run("closeTab", &close)?;
    assert_eq!(b.terminal_text(two), None);
    let heard = desk.heard();
    assert!(
        heard.len() == 2 && heard.iter().all(|asked| asked.contains("read reply")),
        "{heard:?}"
    );
    complete("")?;
    hears("terminalCompletionResults", &|e| {
        let (running, closed) = (rows(e, "terminals"), rows(e, "closedTerminals"));
        let mut running = running.iter();
        assert!(running.any(|row| text(row, "tabId") == format_id(one)));
        assert_eq!(text(&closed[0], "title"), "read reply");
        number(&closed[0], "index") == 0
            && closed[0].get("hasScreen").is_some_and(Value::truthy)
            && text(&closed[0], "folder") == "terminals-home"
    });
    run("restoreClosedTerminal", r#"{"index":1}"#)?;
    assert_eq!(b.active(), Some(failed));
    printed(b, app, "No such file");
    b.command("closeTab", &Value::Null)?;

    // Files of themes: one that is read colors the terminals, another is refused in words.
    run(
        "revealTerminal",
        &format!(r#"{{"tabId":"{}"}}"#, format_id(one)),
    )?;
    run("getTerminalOptions", "{}")?;
    hears("terminalOptions", &|e| {
        assert!(rows(e, "themes").iter().all(|t| text(t, "name") != "Dusk"));
        !rows(e, "fonts").is_empty()
    });
    let background = "getComputedStyle(document.body).backgroundColor";
    let before = ask(app, b.view().unwrap(), background)?;
    let theme = home.join("Dusk");
    let palette = |color| format!("palette = {color}=#8090{color:x}0\n");
    let colors: String = (0..16).map(palette).collect();
    let colors = format!("background = 102030\nforeground = f0f0f0\n{colors}");
    fs::write(&theme, colors)?;
    desk.answer(theme.to_str());
    run("importTerminalTheme", "{}")?;
    hears("terminalOptions", &|e| {
        let mut themes = rows(e, "themes").iter();
        themes.any(|t| text(t, "name") == "Dusk" && text(t, "background") == "#102030")
    });
    shows(b, app, background, r#""rgb(16, 32, 48)""#)?;
    let broken = home.join("broken.json");
    fs::write(&broken, "no colors")?;
    desk.answer(broken.to_str());
    run("importTerminalTheme", "{}")?;
    let heard = desk.heard();
    assert_eq!(heard[..2], ["file", "file"]);
    assert!(heard[2].starts_with("alert "), "{heard:?}");
    b.post(
        "core",
        r#"{"action":"setSetting","payload":{"key":"terminalTheme","value":"auto"}}"#,
    );
    shows(b, app, background, &before)?;

    context_menu(b, app, &desk, one)?;

    // The changes of a terminal's folder, asked from another tab: the interface is back to lay them out.
    drop(observer);
    b.command("switchTab", &crate::payload("id", web))?;
    run(
        "showChanges",
        &format!(r#"{{"tabId":"{}"}}"#, format_id(one)),
    )?;
    assert_eq!(b.active(), Some(one));
    let changes = b.peek().unwrap();
    let mut told = String::new();
    let differs = app.run_until(WAIT, || {
        told = ask(app, changes, "document.body.innerText").unwrap_or_default();
        ["river.txt", "slow", "quick"]
            .iter()
            .all(|word| told.contains(word))
    });
    assert!(differs, "no difference shown: {told}");
    run("showChanges", "{}")?;
    assert_eq!(b.peek(), None);
    b.command("closeTab", &Value::Null)?;
    b.command("switchTab", &crate::payload("id", web))?;
    Ok(())
}

/// The context menu of a terminal's page: Copy, Paste, Select All and Clear Screen, and the Paste or Cancel asked of
/// several lines.
fn context_menu(b: &Browser, app: &WindowApp, desk: &Desk, tab: Id) -> Result<()> {
    let view = b.view().unwrap();
    let choose = |command: &str, then: &[Option<&str>]| -> Result<Vec<String>> {
        desk.answer(Some(command));
        for answer in then {
            desk.answer(*answer);
        }
        let press = "dispatchEvent(new MouseEvent('contextmenu', {cancelable: true}))";
        ask(app, view, press)?;
        assert!(app.run_until(WAIT, || desk.asked()), "no {command}");
        Ok(desk.heard())
    };
    let answer = |keys: &str| {
        let id = format_id(tab);
        let payload = format!(r#"{{"tabId":"{id}","text":"{keys}"}}"#);
        b.command("answerTerminal", &json::parse(&payload)?)
    };
    assert_eq!(choose("selectAll", &[])?, ["menu paste selectAll clear"]);
    let selected = "getSelection().toString().includes('took this')";
    shows(b, app, selected, "true")?;
    let copied = choose("copy", &[])?;
    assert_eq!(copied[0], "menu copy paste selectAll clear");
    assert!(copied[1].starts_with("copy ") && copied[1].contains("echo took $it"));

    choose("paste", &[Some("echo pas''ted")])?;
    printed(b, app, "echo pas''ted");
    answer(r"\r")?;
    printed(b, app, "\npasted");
    // Lines that a program would take one by one are asked about first.
    answer(r"echo reads; cat\r")?;
    printed(b, app, "\nreads");
    let asked = choose("paste", &[Some("left\nout\n"), None])?;
    assert!(asked[2].starts_with("confirm "), "{asked:?}");
    choose("paste", &[Some("let\nin\n"), Some("")])?;
    printed(b, app, "\nin");
    assert!(!b.terminal_text(tab).unwrap().contains("left"));
    answer(r"\u0004")?;
    choose("clear", &[])?;
    let cleared = || !b.terminal_text(tab).unwrap().contains("pasted");
    assert!(app.run_until(WAIT, cleared), "{:?}", b.terminal_text(tab));
    printed(b, app, "ready>");
    Ok(())
}
