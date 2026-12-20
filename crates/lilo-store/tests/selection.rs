use lilo_store::tabs::{Section, SpaceProps, Tab, Tabs};
use std::{fs, io};

#[test]
fn a_torn_reselection_cannot_show_a_tab_in_its_previous_space() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("lilo-reselect-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let mut tabs = Tabs::open(&dir, 0)?;
    for space in [1, 2] {
        tabs.put_space_props(space, SpaceProps::default());
    }
    for id in [10, 11] {
        tabs.create_tab(1, id, Tab::default(), Section::Unpinned, Some(7), 1)?;
    }
    tabs.finish(1)?;
    tabs.move_to_space(11, 2, true, 2)?;
    assert_eq!(tabs.finish(2)?.active, [(7, 1, Some(10))]);
    drop(tabs);
    lilo_store::drain();

    // The move is durable but the last activation record is incomplete.
    let log = fs::OpenOptions::new()
        .write(true)
        .open(dir.join("tabs.log"))?;
    log.set_len(log.metadata()?.len() - 1)?;
    drop(log);
    let restored = Tabs::open(&dir, 3)?;
    assert_eq!(restored.node(11).unwrap().space, 2);
    assert_eq!(restored.active(7, 1), Some(10));
    assert_eq!(restored.active(7, 2), Some(11));
    drop(restored);
    fs::remove_dir_all(dir)
}
