use lilo_store::tabs::{Section, SpaceProps, Tab, Tabs};
use std::{fs, io};

#[test]
fn only_windows_showing_the_closed_pin_change_selection() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("lilo-choices-{}", std::process::id()));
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
