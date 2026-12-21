use lilo_core::handler::{Core, tabs::format_id};
use lilo_store::tabs::{Section, SpaceProps};
use std::{fs, io};
use stitch_sdk::json::{self, Value};

#[test]
fn closing_and_archiving_respect_space_selection_and_original_order() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("lilo-batches-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let core = Core::open(&dir, |_| {})?;
    core.edit_tabs(|tabs, _| {
        for id in 1..=2 {
            tabs.put_space_props(id, SpaceProps::default());
            tabs.show(u64::try_from(id).unwrap(), Some(id));
        }
        tabs.show(3, Some(1));
        Ok(())
    })?;
    let create = |window, path| core.new_tab(window, &format!("https://example.com/{path}"), false);
    let other = create(2, "other")?;
    let foreign = create(2, "foreign")?;
    let first = create(1, "first")?;
    let shown = create(3, "shown")?;
    let second = create(1, "second")?;
    let kept = create(1, "kept")?;
    let pinned = create(1, "pinned")?;
    let preview = create(1, "preview")?;
    let active = create(1, "active")?;
    core.edit_tabs(|tabs, now| {
        tabs.set_never_sleep(kept, true)?;
        tabs.set_pinned(pinned, true, now)
    })?;
    let roots = |core: &Core| {
        core.with_tabs(|tabs| tabs.space(1).unwrap().roots(Section::Unpinned).to_vec())
    };
    let original = roots(&core);
    let _ = core.handle(br#"{"action":"favicons.put","payload":{"url":"https://example.com/","dataURL":"data:image/png;base64,AAAA"}}"#);
    let (_, archived) = core.archive_idle(1, Some(preview))?.unwrap();
    assert_eq!(archived, [first, second]);
    assert_eq!(core.with_tabs(|tabs| tabs.active(3, 1)), Some(shown));
    assert_eq!(core.archive_idle(2, None)?.unwrap().1, [other]);
    assert_eq!(core.with_tabs(|tabs| tabs.active(1, 1)), Some(active));
    let bytes = core.archived_tabs(1);
    let snapshot = json::parse(&bytes).unwrap();
    assert!(
        snapshot
            .get("favicons")
            .unwrap()
            .get("example.com")
            .is_some(),
        "unmounted chrome cannot have received the icon"
    );
    let ids: Vec<_> = snapshot
        .get("tabs")
        .and_then(Value::as_array)
        .unwrap()
        .iter()
        .map(|row| row.get("id").unwrap().as_str().unwrap())
        .collect();
    assert_eq!(ids, [format_id(second), format_id(first)]);
    drop(core);
    let core = Core::open(&dir, |_| {})?;
    core.edit_tabs(|tabs, _| {
        tabs.show(1, Some(1));
        tabs.show(2, Some(2));
        Ok(())
    })?;
    assert!(!core.restore_archived(1, &[other, second, first, second])?);
    assert_eq!(roots(&core), original);
    assert_eq!(core.with_tabs(|tabs| tabs.active(1, 1)), Some(active));
    core.clear_archive(1)?;
    assert!(core.restore_archived(2, &[other, other])?);
    assert_eq!(core.with_tabs(|tabs| tabs.active(2, 2)), Some(other));
    let (_, closed) = core
        .close_tabs(1, [active, active, foreign, second, 0])?
        .unwrap();
    assert_eq!(closed, [active, second]);
    core.with_tabs(|tabs| {
        assert!(tabs.node(foreign).is_some());
        assert_eq!(tabs.recently_closed().count(), 2);
    });
    for id in [second, active] {
        let entry = core.closed_entries(1)[0].0;
        assert!(core.restore_closed(1, Some(entry))?.is_some());
        assert_eq!(core.with_tabs(|tabs| tabs.active(1, 1)), Some(id));
    }
    drop(core);
    lilo_store::drain();
    fs::remove_dir_all(dir)
}
