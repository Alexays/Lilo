use super::{Browser, Result, WindowApp, json, payload};
use lilo_core::{handler::tabs::format_id, page};
use lilo_store::{states::States, tabs::Tabs};
use std::path::Path;

pub fn check(b: &Browser<'_>, app: &WindowApp, url: &str, dir: &Path) -> Result<()> {
    let home = (b.active(), b.view());
    for foreground in [false, true] {
        b.command("createSpace", &json::parse(br#"{"name":"Temporary"}"#)?)?;
        let load = format!(r#"{{"url":"{url}"}}"#);
        b.command("createTab", &json::parse(&load)?)?;
        crate::support::loaded(b, app, "", "Loaded");
        let first = b.active().unwrap();
        let view = b.view().unwrap();
        b.command("bookmarkTab", &payload("id", first))?;
        b.command("createTab", &json::parse(&load)?)?;
        crate::support::loaded(b, app, "", "Loaded");
        let second = b.active().unwrap();
        lilo_store::drain();
        let space = Tabs::open(dir, 0)?.node(second).unwrap().space;
        let key = format_id(space);
        States::open(dir).set(&key, &format_id(first), Some(b"history"))?;
        if !foreground {
            b.command("switchSpace", &payload("id", 1))?;
        }
        for id in [space, space, 1] {
            b.command("deleteSpace", &payload("id", id))?;
            assert_eq!((b.active(), b.view()), home);
        }
        assert!(page::view(first).is_none() && page::view(second).is_none());
        assert!(view.state().is_err());
        assert!(States::open(dir).read(&key, &format_id(first))?.is_none());
        lilo_store::drain();
        let tabs = Tabs::open(dir, 0)?;
        assert!(tabs.space(1).is_some() && tabs.space(space).is_none());
        assert!(tabs.node(first).is_none() && tabs.node(second).is_none());
    }
    Ok(())
}
