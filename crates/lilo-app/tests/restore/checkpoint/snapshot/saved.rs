mod links;
use super::{Browser, Result, WindowApp};
use crate::{payload, support};
use lilo_core::handler::tabs::format_id;
use lilo_store::tabs::{Field, Section, Tabs};
use stitch_sdk::json::{self, Value};

pub fn check(b: &Browser<'_>, app: &WindowApp) -> Result<()> {
    let dir = std::path::PathBuf::from(std::env::var_os("LILO_TEST_CHECKPOINT").unwrap());
    let base = support::fixture::serve(b"<title>Saved</title>")?;
    let target = format!(r#"{{"url":"{base}start"}}"#);
    b.command("createTab", &json::parse(&target)?)?;
    support::loaded(b, app, "/start", "Saved");
    let id = b.active().unwrap();
    let original = b.view().unwrap();
    let inspect = |section, home: Option<&str>| -> Result<()> {
        lilo_store::drain();
        let tabs = Tabs::open(&dir, 0)?;
        let node = tabs.node(id).unwrap();
        assert_eq!(node.section, section);
        assert_eq!(node.tab().unwrap().get(Field::HomeUrl), home);
        Ok(())
    };
    b.command("togglePinActiveTab", &Value::Null)?;
    inspect(Section::Pinned, Some(&format!("{base}start")))?;
    let set = |url: &str| {
        let data = format!(r#"{{"id":"{}","url":"{url}"}}"#, format_id(id));
        b.command("setTabHomeURL", &json::parse(&data)?)
    };
    let home = format!("{base}home");
    set(&home)?;
    set("file:///blocked")?;
    inspect(Section::Pinned, Some(&home))?;
    assert!(original.state()?.url().ends_with("/start"));
    b.command("returnTabHome", &payload("id", id))?;
    support::loaded(b, app, "/home", "Saved");
    assert_eq!(b.view(), Some(original));
    b.command("duplicateActiveTab", &Value::Null)?;
    support::loaded(b, app, "/home", "Saved");
    let copy = b.active().unwrap();
    assert_ne!(copy, id);
    assert_ne!(b.view(), Some(original));
    b.command("closeTab", &payload("id", copy))?;
    b.command("switchTab", &payload("id", id))?;
    assert_eq!(b.view(), Some(original));
    b.command("togglePinActiveTab", &Value::Null)?;
    inspect(Section::Unpinned, None)?;
    links::check(b, app, &dir, &base)
}
