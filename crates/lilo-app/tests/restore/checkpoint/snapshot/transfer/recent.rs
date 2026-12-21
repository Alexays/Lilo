use super::{Browser, Result, Value, format_id, payload};
use crate::restore::probe;
use lilo_store::tabs::Id;
use stitch_sdk::Context;

pub(super) fn check(b: &Browser<'_>, local: Id, remote: Id) -> Result<()> {
    let context = Context::new()?;
    let mut observer = probe::attach(&context)?;
    for (id, expected) in [(local, 0), (remote, 1), (remote, 0)] {
        let mut archives = 0;
        let mut snapshots = 0;
        b.command("switchToRecentTab", &payload("id", id))?;
        assert_eq!(b.active(), Some(id));
        probe::drain(&mut observer, |msg| {
            match msg.get("event").and_then(Value::as_str) {
                Some("archivedTabs") => archives += 1,
                Some("browserStateChanged") => {
                    let states = msg.get("states").and_then(Value::as_array).unwrap();
                    snapshots += 1;
                    assert_eq!(
                        states[0].get("activeTabId").and_then(Value::as_str),
                        Some(format_id(id).as_str())
                    );
                }
                _ => {}
            }
        })?;
        assert_eq!(archives, expected);
        assert_eq!(snapshots, expected);
    }
    lilo_core::chrome::detach(1);
    Ok(())
}
