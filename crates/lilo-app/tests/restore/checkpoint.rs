use super::{Browser, Result, Value, WindowApp, payload};
use crate::support::loaded;
use lilo_core::handler::tabs::format_id;
use lilo_store::tabs::{Field, Id, Tabs};
use std::{fs, path::Path, process::Command};

pub fn reopen(dir: &Path) -> Result<()> {
    let context = stitch_sdk::Context::new()?;
    let (app, b) =
        crate::support::fixture::open(&context, dir, stitch_sdk::window::Window::new_offscreen)?;
    loaded(&b, &app, "/entry", "Loaded");
    b.command("goForward", &Value::Null)?;
    loaded(&b, &app, "/destination", "Loaded");
    b.command("goBack", &Value::Null)?;
    loaded(&b, &app, "/entry", "Loaded");
    Ok(())
}

pub fn check(b: &Browser<'_>, app: &WindowApp, dir: &Path, previous: Id) -> Result<()> {
    let current = b.active().unwrap();
    let view = b.view().unwrap();
    let state = view.state()?;
    b.command("switchTab", &payload("id", previous))?;
    assert_eq!(b.active(), Some(previous));
    lilo_store::drain();
    let tabs = Tabs::open(dir, 0)?;
    let node = tabs.node(current).unwrap();
    let saved = node.tab().unwrap();
    assert_eq!(saved.get(Field::Url), Some(state.url()));
    assert_eq!(saved.get(Field::Title), Some(state.title()));
    b.command("switchTab", &payload("id", current))?;
    assert_eq!(b.view(), Some(view));
    let path = Path::new("states")
        .join(format_id(node.space))
        .join(format_id(current));
    let file = dir.join(&path);
    assert!(file.is_file(), "missing history before shutdown");
    let before = fs::read(&file)?;
    b.window().dispatch_ui_key_text(b.child(), 0, "a")?;
    loaded(b, app, "/destination", "a");
    lilo_store::drain();
    assert_eq!(fs::read(&file)?, before, "title alone rewrote history");
    b.command("goBack", &Value::Null)?;
    loaded(b, app, "/entry", "Loaded");
    lilo_store::drain();

    // Only the files already on disk survive. The original browser is still alive.
    let snapshot = dir.join("interrupted");
    fs::create_dir_all(snapshot.join(path.parent().unwrap()))?;
    for name in ["tabs.log", "settings.log"] {
        fs::copy(dir.join(name), snapshot.join(name))?;
    }
    fs::copy(&file, snapshot.join(path))?;
    let status = Command::new(std::env::current_exe()?)
        .env("LILO_TEST_CHECKPOINT", snapshot)
        .status()?;
    assert!(status.success(), "interrupted session did not restore");
    b.command("closeTab", &Value::Null)?;
    lilo_store::drain();
    assert!(!file.exists(), "closed history was recreated");
    Ok(())
}
