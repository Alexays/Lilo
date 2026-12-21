use lilo_core::handler::{Core, Opening, tabs::format_id};
use lilo_store::{
    states::States,
    tabs::{Folder, Insert, Section, SpaceProps},
};
use std::{fs, io};

#[test]
fn moving_a_folder_keeps_its_tree_histories_and_selection_across_reopen() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("lilo-transfer-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let core = Core::open(&dir, |_| {})?;
    core.edit_tabs(|tabs, _| {
        for id in 1..=3 {
            tabs.put_space_props(
                id,
                SpaceProps {
                    private: id == 3,
                    ..SpaceProps::default()
                },
            );
        }
        tabs.show(7, Some(1));
        tabs.show(8, Some(2));
        tabs.create_folder(1, 10, Folder::default(), Section::Pinned, None)?;
        tabs.create_folder(1, 11, Folder::default(), Section::Pinned, Some(10))
    })?;
    let create = |window| core.new_tab(window, "https://example.com/", false);
    let existing = create(8)?;
    let survivor = create(7)?;
    let first = create(7)?;
    let second = create(7)?;
    core.edit_tabs(|tabs, now| {
        for (id, folder) in [(first, 10), (second, 11)] {
            tabs.move_item(id, Some(folder), Section::Pinned, Insert::Index(0), now)?;
        }
        Ok(())
    })?;
    let a = format_id(1);
    let b = format_id(2);
    let tab = format_id(first);
    let mut states = States::open(&dir);
    states.set(&a, &tab, Some(b"cold stack"))?;
    states.set(&a, &format_id(survivor), Some(b"kept"))?;
    for (id, target, folder) in [
        (10, 2, false),
        (first, 2, true),
        (first, 3, false),
        (existing, 1, false),
        (10, 1, true),
    ] {
        assert!(!core.transfer(7, id, target, folder)?);
    }
    assert!(core.transfer(7, 10, 2, true)?);
    assert_eq!(core.with_tabs(|tabs| tabs.active(7, 1)), Some(survivor));
    assert_eq!(states.read(&a, &tab)?, None);
    assert_eq!(states.read(&b, &tab)?.unwrap(), b"cold stack");
    assert_eq!(states.read(&a, &format_id(survivor))?.unwrap(), b"kept");
    assert!(!core.switch_tab(7, second)?);
    assert_eq!(core.select_tab(7, second)?, Some(2));
    let space = format!(r#"{{"id":"{b}"}}"#);
    let space = stitch_sdk::json::parse(&space).unwrap();
    assert!(core.change_space(7, "switchSpace", &space, None)?);
    assert!(!core.switch_tab(7, second)?);
    drop(core);
    let core = Core::open(&dir, |_| {})?;
    core.open_window(7, Opening::Last)?;
    core.with_tabs(|tabs| {
        assert_eq!(tabs.shown_space(7), Some(2));
        assert_eq!(tabs.active(7, 2), Some(second));
        assert_eq!(tabs.node(second).unwrap().parent, Some(11));
        assert_eq!(tabs.node(first).unwrap().section, Section::Pinned);
        assert!(tabs.node(first).unwrap().tab().is_some());
        assert_eq!(tabs.recently_closed().count(), 0);
    });
    assert!(core.transfer(7, first, 1, false)?);
    assert_eq!(states.read(&a, &tab)?.unwrap(), b"cold stack");
    assert_eq!(states.read(&b, &tab)?, None);
    drop(core);
    lilo_store::drain();
    fs::remove_dir_all(dir)
}
