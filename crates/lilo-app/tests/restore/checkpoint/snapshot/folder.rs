use super::{Browser, Path, Result};
use crate::{payload, restore::probe};
use lilo_core::{
    chrome,
    handler::tabs::{format_id, parse_id},
    page,
};
use lilo_store::tabs::{Folder, Id, Insert, Section, Tabs};
use stitch_sdk::{
    Context,
    json::{self, Value},
};

const FOLDER: Id = 42;

pub fn prepare(dir: &Path, path: &Path) -> Result<()> {
    let mut tabs = Tabs::open(dir, 0)?;
    let tab = parse_id(path.file_name().unwrap().to_str().unwrap()).unwrap();
    let space = tabs.node(tab).unwrap().space;
    let folder = Folder {
        name: "A \"quoted\" folder".into(),
        ..Folder::default()
    };
    tabs.create_folder(space, FOLDER, folder, Section::Unpinned, None)?;
    tabs.move_item(tab, Some(FOLDER), Section::Unpinned, Insert::Index(0), 0)?;
    tabs.finish(0)?;
    tabs.sync()?;
    Ok(())
}

pub fn check(b: &Browser) -> Result<()> {
    let ctx = Context::new()?;
    let mut observer = probe::attach(&ctx)?;
    let tab = b.active().unwrap();
    let view = b.view().unwrap();
    let dir = std::path::PathBuf::from(std::env::var_os("LILO_TEST_CHECKPOINT").unwrap());
    let space = Tabs::open(&dir, 0)?.node(tab).unwrap().space;
    let stack = dir
        .join("states")
        .join(format_id(space))
        .join(format_id(tab));
    let ask = || b.command("deleteTabFolder", &payload("id", FOLDER));
    let reply = |request: &str, confirmed| {
        let data = format!(
            r#"{{"id":"{}","requestId":"{request}","confirmed":{confirmed}}}"#,
            format_id(FOLDER)
        );
        b.command("deleteTabFolder", &json::parse(&data)?)
    };
    // Without a password there is no lock to put, and without a lock nothing to unlock.
    for action in [
        "unlockTabFolder",
        "setTabFolderLock",
        "beginTabFolderLockSetup",
    ] {
        b.command(action, &payload("id", FOLDER))?;
    }
    let mut setups = 0;
    probe::drain(&mut observer, |msg| {
        let event = msg.get("event").and_then(Value::as_str).unwrap_or_default();
        assert_ne!(event, "folderUnlockFailed");
        setups += u32::from(event == "beginFolderLockSetup");
    })?;
    assert_eq!(setups, 1);
    let mut stale = String::new();
    for confirmed in [false, true] {
        ask()?;
        let mut token = None;
        probe::drain(&mut observer, |msg| {
            if msg.get("event").and_then(Value::as_str) == Some("confirmFolderRemoval") {
                assert_eq!(
                    msg.get("name").unwrap().as_str(),
                    Some("A \"quoted\" folder")
                );
                assert_eq!(msg.get("count").unwrap().as_i64(), Some(1));
                assert!(
                    token
                        .replace(msg.get("requestId").unwrap().as_str().unwrap().to_owned())
                        .is_none()
                );
            }
        })?;
        let token = token.expect("missing folder confirmation");
        reply(&stale, true)?;
        assert_eq!(b.active(), Some(tab));
        assert_eq!(b.view(), Some(view));
        assert!(stack.exists());
        reply(&token, confirmed)?;
        stale = token;
    }
    assert_ne!(b.active(), Some(tab));
    assert!(page::view(tab).is_none());
    lilo_store::drain();
    assert!(!stack.exists());
    assert!(Tabs::open(&dir, 0)?.node(tab).is_none());
    chrome::detach(1);
    Ok(())
}
