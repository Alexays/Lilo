use super::{Browser, Id, Result, WAIT, WindowApp, format_id};
use crate::{
    payload,
    support::{click_and_type, frame},
};
use stitch_sdk::{ViewHandle, json};

pub(super) fn check(
    b: &Browser<'_>,
    app: &WindowApp,
    left: Id,
    right: Id,
    first: ViewHandle,
    second: ViewHandle,
) -> Result<()> {
    let saved = payload("id", right);
    let id = format_id(right);
    let expanded = || -> Result<()> {
        let start = frame(second);
        assert!(
            app.run_until(WAIT, || frame(second) > start + 10),
            "moving the selected pane left it bound to a removed slot"
        );
        let frozen = frame(first);
        let at = click_and_type(b, app, second, 0.42)?;
        assert!(app.run_until(WAIT, || frame(second) > at + 10));
        assert_eq!(frame(first), frozen, "hidden pane kept animating");
        assert_eq!(b.active(), Some(right));
        assert_eq!(b.view(), Some(second));
        Ok(())
    };
    b.command("bookmarkTab", &saved)?;
    expanded()?;

    b.command("unbookmarkTab", &saved)?;
    b.command("switchTab", &payload("id", left))?;
    let split = format!(r#"{{"tabId":"{id}","side":"right"}}"#);
    b.command("splitTab", &json::parse(&split)?)?;
    assert_eq!(b.view(), Some(second));
    let before = frame(first);
    assert!(app.run_until(WAIT, || frame(first) > before + 10));
    let message = format!(
        r#"{{"action":"commitSidebarDrop","payload":{{"type":"insert","kind":"tab","id":"{id}","section":"bookmarked","parentFolderId":null,"fallbackIndex":0}}}}"#
    );
    b.post("core", &message);
    lilo_store::drain();
    let dir = std::env::var_os("LILO_TEST_CHECKPOINT").unwrap();
    let tabs = lilo_store::tabs::Tabs::open(dir.as_ref(), 0)?;
    assert!(tabs.split_of(right).is_none());
    assert_eq!(
        tabs.node(right).unwrap().section,
        lilo_store::tabs::Section::Bookmarked
    );
    expanded()
}
