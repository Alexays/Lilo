use super::{Browser, Result, WindowApp};
use crate::{
    payload,
    support::{fixture, loaded},
};
use lilo_core::{handler::tabs::format_id, page};
use lilo_store::tabs::Tabs;
use stitch_sdk::json::{self, Value};

pub fn check(b: &Browser<'_>, app: &WindowApp) -> Result<()> {
    let dir = std::path::PathBuf::from(std::env::var_os("LILO_TEST_CHECKPOINT").unwrap());
    let owner = |id| {
        lilo_store::drain();
        Tabs::open(&dir, 0).unwrap().node(id).unwrap().space
    };
    let base = fixture::serve(b"<title>Travel</title>")?;
    let load = |action, path: &str| -> Result<()> {
        let data = format!(r#"{{"url":"{base}{path}"}}"#);
        b.command(action, &json::parse(&data)?)?;
        loaded(b, app, path, "Travel");
        Ok(())
    };
    let survivor = b.active().unwrap();
    let original = b.view();
    let source = owner(survivor);
    b.command("createSpace", &Value::Null)?;
    load("createTab", "existing")?;
    let other = b.active().unwrap();
    let target = owner(other);
    assert_ne!(source, target);
    b.command("switchSpace", &payload("id", source))?;
    load("createTab", "start")?;
    load("navigate", "end")?;
    let id = b.active().unwrap();
    let view = b.view().unwrap();
    assert_eq!(view.state()?.history_count(), 2);
    let request = format!(
        r#"{{"tabId":"{}","spaceId":"{}"}}"#,
        format_id(id),
        format_id(target)
    );
    b.command("moveTabToSpace", &json::parse(&request)?)?;
    assert_eq!(b.active(), Some(survivor));
    assert_eq!(b.view(), original);
    assert_eq!(page::view(id), Some(view));
    assert_eq!(owner(id), target);
    let history = |space| {
        dir.join("states")
            .join(format_id(space))
            .join(format_id(id))
    };
    assert!(!history(source).exists());
    assert!(history(target).is_file());
    b.command("switchToRecentTab", &payload("id", id))?;
    assert_eq!(b.active(), Some(id));
    assert_eq!(b.view(), Some(view));
    b.command("goBack", &Value::Null)?;
    loaded(b, app, "start", "Travel");
    b.command("switchToRecentTab", &payload("id", other))?;
    assert_eq!(b.active(), Some(other));
    b.command("switchToRecentTab", &payload("id", survivor))?;
    assert_eq!(b.view(), original);
    Ok(())
}
