use lilo_store::tabs::{Field, Folder, Insert, Section, SpaceProps, Tab, Tabs};
use std::{fs, io};

#[test]
fn only_windows_showing_the_closed_pin_change_selection() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("lilo-choices-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir(&dir)?;
    let mut tabs = Tabs::open(&dir, 0)?;
    for space in 1..=20 {
        tabs.put_space_props(
            space,
            SpaceProps {
                private: true,
                ..SpaceProps::default()
            },
        );
        tabs.create_tab(space, space, Tab::default(), Section::Pinned, Some(1), 1)?;
    }
    tabs.create_tab(1, 21, Tab::default(), Section::Unpinned, Some(2), 2)?;
    tabs.deactivate(3, 1, 2);
    tabs.finish(2)?;

    tabs.activate(2, 1, 1, 3)?;
    assert_eq!(tabs.finish(3)?.active, [(2, 1, Some(1))]);
    assert!(tabs.finish(3)?.active.is_empty());
    tabs.close(1, false, &[], 4)?;
    assert_eq!(tabs.finish(4)?.active, [(1, 1, Some(21)), (2, 1, Some(21))]);
    assert_eq!(tabs.active(3, 1), None);
    for space in 2..=20 {
        assert_eq!(tabs.active(1, space), Some(space));
    }
    drop(tabs);
    fs::remove_dir_all(dir)
}

#[test]
fn active_falls_back_to_open_unlocked_tab_without_opening_closed_pins() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("lilo-fallback-open-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir(&dir)?;
    let mut tabs = Tabs::open(&dir, 0)?;
    tabs.put_space_props(1, SpaceProps::default());
    let mut closed_pin = Tab::default();
    closed_pin.set(Field::Closed, Some(""));
    tabs.create_tab(1, 10, closed_pin, Section::Pinned, None, 1)?;
    tabs.finish(1)?;
    assert_eq!(
        tabs.active(1, 1),
        None,
        "a closed pinned placeholder is never auto-selected"
    );

    // An open tab added without activation (e.g. background or imported) is selected when none was chosen.
    tabs.create_tab(1, 11, Tab::default(), Section::Unpinned, None, 2)?;
    tabs.finish(2)?;
    assert_eq!(tabs.active(1, 1), Some(11));

    // A locked folder's open tab is skipped in favor of unlocked open tabs.
    tabs.create_folder(
        1,
        100,
        Folder {
            lock: Some(false),
            ..Folder::default()
        },
        Section::Unpinned,
        None,
    )?;
    tabs.create_tab(1, 12, Tab::default(), Section::Unpinned, Some(1), 3)?;
    tabs.move_item(12, Some(100), Section::Unpinned, Insert::Index(0), 3)?;
    tabs.finish(3)?;
    // Window 2 has no explicit choice: even though 12 is most recent in history, it is locked.
    assert_eq!(tabs.active(2, 1), Some(11));
    // Closing 11 leaves only locked 12 and closed pin 10: window 2 gets None, never the locked or closed tab.
    tabs.close(11, false, &[], 4)?;
    tabs.finish(4)?;
    assert_eq!(tabs.active(2, 1), None);
    drop(tabs);
    fs::remove_dir_all(dir)
}

#[test]
fn closing_last_tab_does_not_pin_none_for_tabs_arriving_later() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("lilo-last-close-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir(&dir)?;
    let mut tabs = Tabs::open(&dir, 0)?;
    for space in [1, 2] {
        tabs.put_space_props(space, SpaceProps::default());
    }
    tabs.create_tab(1, 10, Tab::default(), Section::Unpinned, Some(1), 1)?;
    tabs.create_tab(2, 20, Tab::default(), Section::Unpinned, Some(1), 1)?;
    tabs.finish(1)?;

    // Closing the last open tab clears window 1's selection without pinning None permanently.
    tabs.close(10, false, &[], 2)?;
    assert_eq!(tabs.finish(2)?.active, [(1, 1, None)]);
    assert_eq!(tabs.active(1, 1), None);

    // Moving a tab into space 1 makes it active for window 1 immediately and across restart.
    tabs.move_to_space(20, 1, true, 3)?;
    tabs.finish(3)?;
    assert_eq!(tabs.active(1, 1), Some(20));

    drop(tabs);
    lilo_store::drain();
    let reopened = Tabs::open(&dir, 4)?;
    assert_eq!(reopened.active(1, 1), Some(20));
    drop(reopened);
    fs::remove_dir_all(dir)
}

#[test]
fn closing_active_tab_falls_back_to_open_pinned_tab_but_skips_closed_pin() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("lilo-pin-fallback-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir(&dir)?;
    let mut tabs = Tabs::open(&dir, 0)?;
    tabs.put_space_props(1, SpaceProps::default());
    let mut closed_pin = Tab::default();
    closed_pin.set(Field::Closed, Some(""));
    tabs.create_tab(1, 10, closed_pin, Section::Pinned, None, 1)?;
    tabs.create_tab(1, 11, Tab::default(), Section::Pinned, None, 1)?;
    tabs.create_tab(1, 12, Tab::default(), Section::Unpinned, Some(1), 1)?;
    tabs.finish(1)?;

    tabs.close(12, false, &[], 2)?;
    assert_eq!(tabs.finish(2)?.active, [(1, 1, Some(11))]);
    assert_eq!(tabs.active(1, 1), Some(11));

    // Closing the last open pinned tab leaves only closed pins: active becomes None and pins stay closed.
    tabs.close(11, false, &[], 3)?;
    assert_eq!(tabs.finish(3)?.active, [(1, 1, None)]);
    assert_eq!(tabs.active(1, 1), None);
    assert!(tabs.node(10).unwrap().tab().unwrap().closed());
    assert!(tabs.node(11).unwrap().tab().unwrap().closed());
    drop(tabs);
    fs::remove_dir_all(dir)
}

#[test]
fn switching_to_deactivated_space_and_reopen_recover_active_tab() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("lilo-switch-recover-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir(&dir)?;
    let mut tabs = Tabs::open(&dir, 0)?;
    for space in [1, 2] {
        tabs.put_space_props(space, SpaceProps::default());
    }
    tabs.create_tab(1, 10, Tab::default(), Section::Unpinned, Some(1), 1)?;
    tabs.create_tab(2, 20, Tab::default(), Section::Unpinned, Some(1), 1)?;
    // Launch with starts_fresh: show space 1 first, then deactivate it.
    tabs.show(1, Some(1));
    tabs.deactivate(1, 1, 2);
    tabs.finish(2)?;
    assert_eq!(
        tabs.active(1, 1),
        None,
        "fresh launch keeps the shown space empty"
    );

    // Switching away and back selects space 1's open tab again.
    tabs.show(1, Some(2));
    assert_eq!(tabs.active(1, 2), Some(20));
    tabs.show(1, Some(1));
    assert_eq!(tabs.active(1, 1), Some(10));

    // A persisted None activation does not survive restart if open tabs exist.
    tabs.deactivate(1, 1, 3);
    tabs.finish(3)?;
    assert_eq!(tabs.active(1, 1), None);
    drop(tabs);
    lilo_store::drain();

    let reopened = Tabs::open(&dir, 4)?;
    assert_eq!(reopened.active(1, 1), Some(10));
    drop(reopened);
    fs::remove_dir_all(dir)
}
