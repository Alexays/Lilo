mod navigation;
pub(crate) mod snapshot;
use super::{Browser, Result, Value, WindowApp, payload};
use crate::support::loaded;
use lilo_core::handler::tabs::format_id;
use lilo_store::tabs::{Field, Id, Tabs};
use std::{fs, path::Path};

pub fn reopen(dir: &Path) -> Result<()> {
    let context = Box::leak(Box::new(stitch_sdk::Context::new()?));
    let (app, b) =
        crate::support::fixture::open(context, dir, stitch_sdk::window::Window::new_offscreen)?;
    snapshot::restore(&b, &app)
}

pub fn check(b: &Browser, app: &WindowApp, dir: &Path, previous: Id) -> Result<()> {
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
    let previous_log = fs::read(dir.join("tabs.log"))?;
    b.command("goBack", &Value::Null)?;
    loaded(b, app, "/entry", "Loaded");
    lilo_store::drain();

    snapshot::check(dir, &path, &previous_log, &before)?;
    b.command("closeTab", &Value::Null)?;
    lilo_store::drain();
    assert!(!file.exists(), "closed history was recreated");
    Ok(())
}
