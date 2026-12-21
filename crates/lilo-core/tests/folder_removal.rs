use lilo_core::handler::Core;
use lilo_store::tabs::{Folder, Insert, Section, SpaceProps};
use std::{fs, io};

#[test]
fn deletion_requires_the_same_tree_and_ungroups_splits() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("lilo-folder-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let core = Core::open(&dir, |_| {})?;
    core.edit_tabs(|tabs, _| {
        for id in 1..=2 {
            tabs.put_space_props(id, SpaceProps::default());
            tabs.show(id.try_into().unwrap(), Some(id));
        }
        let folder = Folder {
            name: "Study".into(),
            ..Folder::default()
        };
        tabs.create_folder(1, 10, folder, Section::Unpinned, None)?;
        tabs.create_folder(1, 11, Folder::default(), Section::Unpinned, Some(10))
    })?;
    let create = || core.new_tab(1, "https://example.com/", false);
    let survivor = create()?;
    let first = create()?;
    let second = create()?;
    let place = |id, parent| {
        core.edit_tabs(|tabs, now| {
            tabs.move_item(id, parent, Section::Unpinned, Insert::Index(0), now)
        })
    };
    place(first, Some(11))?;
    assert!(core.folder_removal(2, 10).is_none());
    assert!(core.folder_removal(1, first).is_none());
    let request = || core.folder_removal(1, 10).unwrap();
    let lock = |value| core.edit_tabs(|tabs, _| tabs.edit_folder(11, |f| f.lock = value));
    lock(Some(false))?;
    assert!(core.folder_removal(1, 10).is_none());
    lock(None)?;
    let stale = request();
    place(first, None)?;
    place(second, Some(11))?;
    assert!(core.remove_folder(1, &stale)?.is_none());
    assert!(core.remove_folder(2, &request())?.is_none());
    place(first, Some(10))?;
    let pending = request();
    assert_eq!(pending.count, 2);
    assert_eq!(pending.name.as_ref(), "Study");
    let (space, removed) = core.remove_folder(1, &pending)?.unwrap();
    assert_eq!(space, 1);
    assert!(removed.len() == 2 && removed.contains(&first) && removed.contains(&second));
    core.with_tabs(|tabs| {
        assert_eq!(tabs.active(1, 1), Some(survivor));
        assert_eq!(tabs.recently_closed().count(), 0);
        for id in [10, 11, first, second] {
            assert!(tabs.node(id).is_none());
        }
    });
    let other = create()?;
    core.edit_tabs(|tabs, now| tabs.split(other, survivor, false, false, 12, now))?;
    let split = core.folder_removal(1, 12).unwrap();
    assert!(split.split);
    assert_eq!(core.remove_folder(1, &split)?, Some((1, vec![])));
    drop(core);
    let core = Core::open(&dir, |_| {})?;
    core.with_tabs(|tabs| {
        for id in [survivor, other] {
            assert_eq!(tabs.node(id).unwrap().parent, None);
        }
        for id in [10, 11, 12, first, second] {
            assert!(tabs.node(id).is_none());
        }
    });
    drop(core);
    lilo_store::drain();
    fs::remove_dir_all(dir)
}
