use super::{Browser, Field, Result, Section, Tabs, WindowApp, format_id, support};
use lilo_core::page;
use std::path::Path;

pub(super) fn check(b: &Browser<'_>, app: &WindowApp, dir: &Path, base: &str) -> Result<()> {
    let old = b.active().unwrap();
    let original = b.view();
    let anchor = format_id(old);
    let send = |fields: &str| {
        b.post(
            "lilo",
            &format!(r#"{{"action":"openDroppedLinks","payload":{{{fields}}}}}"#),
        )
    };
    let read = || {
        lilo_store::drain();
        Tabs::open(dir, 0).unwrap()
    };
    let space = read().node(old).unwrap().space;
    let roots = |tabs: &Tabs| tabs.children(space, None, Section::Unpinned).to_vec();
    let before = roots(&read());
    for stale in [
        r#""tabId":"bad""#.to_owned(),
        format!(r#""section":"unpinned","fallbackIndex":0,"parentFolderId":"{anchor}""#),
    ] {
        send(&format!(r#""urls":["{base}ignored"],{stale}"#));
    }
    send(
        r#""urls":["javascript:alert(1)","file:///blocked"],"section":"unpinned","fallbackIndex":0,"parentFolderId":null"#,
    );
    assert_eq!(roots(&read()), before);
    assert_eq!(b.active(), Some(old));

    send(&format!(
        r#""urls":["{base}one","{base}two"],"section":"unpinned","parentFolderId":null,"fallbackIndex":99,"insertBeforeId":"{anchor}""#
    ));
    let first = b.active().unwrap();
    assert_ne!(first, old, "the host ignored the link drop");
    support::loaded(b, app, "/one", "Saved");
    let tabs = read();
    let ids = roots(&tabs);
    let index = tabs.index_of(old);
    assert_eq!(ids.len(), before.len() + 2);
    assert_eq!(ids[index - 2], first);
    let second = ids[index - 1];
    let tab = tabs.node(second).unwrap().tab().unwrap();
    assert_eq!(tab.get(Field::Url), Some(format!("{base}two").as_str()));
    assert!(
        page::view(second).is_none(),
        "background drop created a view"
    );
    send(&format!(
        r#""urls":["{base}new","{base}unused"],"tabId":"{anchor}""#
    ));
    assert_eq!(b.active(), Some(old));
    assert_eq!(b.view(), original);
    support::loaded(b, app, "/new", "Saved");
    assert_eq!(roots(&read()), ids);
    Ok(())
}
