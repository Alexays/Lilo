use super::{Browser, Result, WindowApp};
use crate::{
    restore::probe,
    support::{fixture, loaded},
};
use lilo_core::{chrome, handler::tabs::format_id, page};
use stitch_sdk::{
    Context,
    json::{self, Value},
};

pub fn check(b: &Browser<'_>, app: &WindowApp) -> Result<()> {
    let base = fixture::serve(b"<title>Group</title>")?;
    let create = |path: &str| -> Result<_> {
        let data = format!(r#"{{"url":"{base}{path}"}}"#);
        b.command("createTab", &json::parse(&data)?)?;
        loaded(b, app, path, "Group");
        Ok(b.active().unwrap())
    };
    let survivor = create("survivor")?;
    let original = b.view();
    b.command("createTab", &Value::Null)?;
    assert!(b.view().is_none());
    let blank = format!(r#"{{"ids":["{}"]}}"#, format_id(b.active().unwrap()));
    b.command("closeTabs", &json::parse(&blank)?)?;
    assert_eq!(b.view(), original);
    let first = create("first")?;
    let second = create("second")?;
    let context = Context::new()?;
    let mut probe = probe::attach(&context)?;
    let selection = format!(
        r#"{{"ids":["{}","invalid","{}","{}"]}}"#,
        format_id(second),
        format_id(first),
        format_id(second)
    );
    b.command("closeTabs", &json::parse(&selection)?)?;
    assert_eq!(b.active(), Some(survivor));
    assert_eq!(b.view(), original);
    assert!(page::view(first).is_none() && page::view(second).is_none());
    let (mut patches, mut counts) = (0, Vec::new());
    probe::drain(&mut probe, |event| {
        match event.get("event").and_then(Value::as_str) {
            Some("browserStatePatch") => patches += 1,
            Some("tabClosedUndoable") => counts.push(event.get("count").and_then(Value::as_i64)),
            _ => {}
        }
    })?;
    assert_eq!(patches, 1);
    assert_eq!(counts, [Some(2)]);
    for (id, path) in [(first, "first"), (second, "second")] {
        b.command("restoreClosedTab", &Value::Null)?;
        assert_eq!(b.active(), Some(id));
        loaded(b, app, path, "Group");
    }
    let current = b.view();
    b.command("clearUnpinnedTabs", &Value::Null)?;
    assert_eq!(b.view(), current);
    assert!(page::view(first).is_none());
    b.command("loadArchivedTabs", &Value::Null)?;
    let mut listed = false;
    let mut undo = false;
    probe::drain(&mut probe, |event| {
        if let Some(items) = event.get("archivedIds").and_then(Value::as_array) {
            undo = items
                .iter()
                .any(|item| item.as_str() == Some(&format_id(first)));
        }
        if event.get("event").and_then(Value::as_str) == Some("archivedTabs") {
            let items = event.get("tabs").and_then(Value::as_array).unwrap();
            listed = items
                .iter()
                .any(|item| item.get("id").and_then(Value::as_str) == Some(&format_id(first)));
        }
    })?;
    assert!(undo && listed);
    b.command("restoreArchivedTabs", &json::parse(&selection)?)?;
    assert_eq!(b.active(), Some(first));
    loaded(b, app, "first", "Group");
    b.command("clearArchivedTabs", &Value::Null)?;
    b.command("loadArchivedTabs", &Value::Null)?;
    let mut empty = false;
    probe::drain(&mut probe, |event| {
        if event.get("event").and_then(Value::as_str) == Some("archivedTabs") {
            empty = event
                .get("tabs")
                .and_then(Value::as_array)
                .unwrap()
                .is_empty();
        }
    })?;
    assert!(empty);
    chrome::detach(1);
    Ok(())
}
