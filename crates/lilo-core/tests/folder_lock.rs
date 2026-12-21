use lilo_core::handler::{Core, Opening};
use lilo_store::tabs::{Folder, Insert, Node, Section, SpaceProps, Tabs};
use std::{fs, io};

/// `lockTabFolder`: every window on the folder takes another tab, and what it hides never loads.
#[test]
fn locking_a_folder_leaves_its_tabs_and_ends_their_pages() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("lilo-folder-lock-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let core = Core::open(&dir, |_| {})?;
    core.open_window(1, Opening::Last)?;
    let space = core.with_tabs(|tabs| tabs.shown_space(1).unwrap());
    let create = || core.new_tab(1, "https://example.com/", false);
    let (first, outside, held) = (create()?, create()?, create()?);
    core.edit_tabs(|tabs, now| {
        let folder = Folder {
            lock: Some(true),
            ..Folder::default()
        };
        tabs.create_folder(space, 90, folder, Section::Unpinned, None)?;
        tabs.create_folder(space, 91, Folder::default(), Section::Unpinned, None)?;
        tabs.edit_folder(90, |folder| folder.unlocked = true)?;
        tabs.move_item(held, Some(90), Section::Unpinned, Insert::Index(0), now)?;
        tabs.put_space_props(2, SpaceProps::default());
        tabs.show(2, Some(space));
        tabs.activate(2, space, held, now)?;
        tabs.show(3, Some(2));
        Ok(())
    })?;
    let active = |window| core.with_tabs(|tabs| tabs.active(window, space));
    assert_eq!((active(1), active(2)), (Some(held), Some(held)));

    // Another space's window, a folder with no password and a tab have nothing to lock.
    assert!(core.lock_folder(3, 90)?.is_empty());
    assert!(core.lock_folder(1, 91)?.is_empty());
    assert!(core.lock_folder(1, first)?.is_empty());
    assert_eq!(core.locking_folder(held), None);

    assert_eq!(core.lock_folder(1, 90)?, [held]);
    assert_eq!((active(1), active(2)), (Some(outside), Some(outside)));
    assert_eq!(core.locking_folder(held), Some(90));
    assert!(core.lock_folder(1, 90)?.is_empty());
    let core = std::sync::Arc::new(core);
    let loaded = core.view_for(held, |_| panic!("a locked tab loads"));
    assert!(loaded.unwrap().is_none());

    // Alone in the space, the tab stays selected behind its lock.
    core.edit_tabs(|tabs, now| {
        tabs.edit_folder(90, |folder| folder.unlocked = true)?;
        tabs.activate(1, space, held, now)?;
        tabs.close(first, false, &[], now)?;
        tabs.close(outside, false, &[], now)?;
        Ok(())
    })?;
    assert_eq!(core.lock_folder(1, 90)?, [held]);
    let selected = |tabs: &Tabs| tabs.active(1, space);
    assert_eq!(core.with_tabs(selected), Some(held));
    assert!(core.with_tabs(|tabs| tabs.node(held).is_some_and(Node::open_tab)));
    drop(core);
    lilo_store::drain();
    fs::remove_dir_all(dir)
}
