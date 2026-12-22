use super::{Browser, Path, Result, WindowApp, fs};
use crate::{
    Value, WAIT, payload,
    restore::probe,
    support::{fixture, loaded},
};
use lilo_app::Front;
use lilo_core::{
    handler::tabs::{format_id, parse_id},
    page,
};
use lilo_store::tabs::{Id, Tabs};
use std::{env, process::Command};
use stitch_sdk::{Context, json};

/// Brings a window to the front, as a click on it does.
fn raise(window: &Front) {
    window.hide();
    window.show();
    window.focus();
}

/// Two windows on one space share its tabs: each is on screen in one of them, and they reopen as left.
pub(super) fn check(b: &Browser, app: &WindowApp) -> Result<()> {
    let base = fixture::serve(b"<script>document.title=location.pathname.slice(1)</script>")?;
    let open = |path: &str| -> Result<Id> {
        let data = format!(r#"{{"url":"{base}{path}"}}"#);
        b.command("createTab", &json::parse(&data)?)?;
        loaded(b, app, path, path);
        Ok(b.active().unwrap())
    };
    let left = open("left")?;
    let right = open("right")?;
    let view = b.view();
    let first = b.window();
    let context = Context::new()?;
    let mut probe = probe::attach(&context)?;
    let mut offered = || -> Result<Vec<String>> {
        let mut tabs = Vec::new();
        probe::drain(&mut probe, |event| {
            if event.get("event").and_then(Value::as_str) == Some("contentPlaceholder") {
                let tab = event.get("tabId").and_then(Value::as_str);
                tabs.push(tab.unwrap().to_owned());
            }
        })?;
        Ok(tabs)
    };
    b.command("newWindow", &Value::Null)?;
    assert!(app.run_until(WAIT, || b.ready()));
    assert_eq!((b.windows(), b.view()), (2, None));
    let blank = b.active().unwrap();
    assert!(![left, right].contains(&blank), "no new tab");
    let second = b.window();
    let (from, to) = (first.frame(), second.frame());
    assert_eq!((to.x - from.x, to.width), (24., from.width));

    // A click takes the tab the other window shows, which offers it back.
    b.command("switchTab", &payload("id", right))?;
    assert_eq!(b.view(), view);
    raise(&first);
    assert_eq!((b.active(), b.view()), (Some(right), None));
    assert_eq!(offered()?, [format_id(right)]);
    b.command("claimTab", &payload("id", right))?;
    assert_eq!(b.view(), view);
    assert_eq!(offered()?, [""]);
    raise(&second);
    assert_eq!((b.active(), b.view()), (Some(right), None));
    // Leaving a tab gives it to the window waiting for it.
    raise(&first);
    b.command("switchTab", &payload("id", left))?;
    raise(&second);
    assert_eq!(b.view(), view);

    // A tab closed from another window leaves this one on the next free tab.
    b.command("closeTab", &payload("id", left))?;
    raise(&first);
    assert!(page::view(left).is_none());
    assert!(![Some(left), Some(right)].contains(&b.active()));
    let next = b.active();
    let third = open("third")?;
    let moved = format!(
        r#"{{"id":"{}","screenX":300,"screenY":200}}"#,
        format_id(third)
    );
    let kept = b.view();
    b.command("moveTabToNewWindow", &json::parse(&moved)?)?;
    assert_eq!((b.windows(), b.active(), b.view()), (3, Some(third), kept));
    raise(&first);
    assert_eq!(b.active(), next, "the tab used before it");
    relaunch(right, third)?;

    // Every window leaves a space that goes.
    b.command("createSpace", &json::parse(br#"{"name":"Away"}"#)?)?;
    open("away")?;
    lilo_store::drain();
    let dir = env::var("LILO_TEST_CHECKPOINT")?;
    let away = b.active().unwrap();
    let space = Tabs::open(Path::new(&dir), 0)?.node(away).unwrap().space;
    raise(&second);
    b.command("switchSpace", &payload("id", space))?;
    assert_eq!((b.active(), b.view()), (Some(away), None));
    b.command("deleteSpace", &payload("id", space))?;
    assert!(page::view(away).is_none());
    assert_eq!((b.active(), b.view()), (Some(right), view));
    raise(&first);
    assert_ne!(b.active(), Some(away));

    // A closed window comes back from the recently closed.
    raise(&second);
    drop(second);
    b.command("closeWindow", &Value::Null)?;
    assert!(app.run_until(WAIT, || b.windows() == 2));
    assert!(page::view(right).is_some(), "its tab lives on");
    raise(&first);
    b.command("restoreClosedTab", &Value::Null)?;
    assert_eq!((b.windows(), b.active(), b.view()), (3, Some(right), view));
    b.choose("moveToNewWindow");
    assert_eq!((b.windows(), b.active(), b.view()), (4, Some(right), view));
    for left in [3, 2, 1] {
        b.command("closeWindow", &Value::Null)?;
        assert!(app.run_until(WAIT, || b.windows() == left));
    }
    Ok(())
}

fn relaunch(right: Id, third: Id) -> Result<()> {
    lilo_store::drain();
    let dir = env::var("LILO_TEST_CHECKPOINT")?;
    let dir = Path::new(&dir);
    let snapshot = fixture::profile(&dir.join("windows"));
    fs::create_dir_all(&snapshot)?;
    fixture::copy_root(dir, &snapshot)?;
    fs::copy(dir.join("tabs.log"), snapshot.join("tabs.log"))?;
    let child = Command::new(env::current_exe()?)
        .env("LILO_TEST_CHECKPOINT", snapshot)
        .env("LILO_TEST_CASE", "windows")
        .env("LILO_TEST_RIGHT", format_id(right))
        .env("LILO_TEST_SAVED", format_id(third))
        .status()?;
    assert!(child.success(), "the windows did not reopen");
    Ok(())
}

pub(super) fn reopened(b: &Browser, app: &WindowApp) -> Result<()> {
    assert!(app.run_until(WAIT, || b.windows() == 3));
    let mut shown = Vec::new();
    for _ in 0..3 {
        shown.push((b.active(), b.view().is_some()));
        b.command("closeWindow", &Value::Null)?;
        let left = b.windows() - 1;
        if left > 0 {
            assert!(app.run_until(WAIT, || b.windows() == left));
        }
    }
    for key in ["LILO_TEST_RIGHT", "LILO_TEST_SAVED"] {
        let id = parse_id(&env::var(key)?);
        assert!(shown.contains(&(id, true)), "{key}: {shown:?}");
    }
    Ok(())
}
