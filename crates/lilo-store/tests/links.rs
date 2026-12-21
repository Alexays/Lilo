use lilo_store::tabs::{Field, Folder, Insert, Section, Siblings, SpaceProps, Tabs};
use std::{fs, io};

#[test]
fn dropped_links_keep_their_neighbors_and_never_fall_back_out_of_a_protected_folder()
-> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("lilo-links-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let mut tabs = Tabs::open(&dir, 0)?;
    tabs.put_space_props(1, SpaceProps::default());
    let pinned = Section::Pinned;
    tabs.create_folder(1, 2, Folder::default(), pinned, None)?;
    tabs.create_folder(1, 3, Folder::default(), pinned, Some(2))?;
    let target = Siblings {
        space: 1,
        section: pinned,
        parent: Some(3),
    };
    let urls = ["https://example.com/a", "https://example.com/b"];
    let put = |tabs: &mut Tabs| tabs.insert_links(target, Insert::Index(0), urls.into_iter(), 1);
    tabs.edit_folder(2, |f| f.lock = Some(false))?;
    assert_eq!(put(&mut tabs), None);
    tabs.edit_folder(2, |f| f.lock = None)?;
    tabs.edit_folder(3, |f| f.lock = Some(false))?;
    assert_eq!(put(&mut tabs), None);
    assert_eq!(tabs.children(1, None, pinned), [2]);
    tabs.edit_folder(3, |f| f.lock = None)?;
    let first = put(&mut tabs).unwrap();
    let children = tabs.children(1, Some(3), pinned);
    assert_eq!(children.len(), 2);
    assert_eq!(children[0], first);
    let second = children[1];
    let position = Insert::Anchored {
        before: Some(999),
        after: Some(first),
        fallback: 0,
    };
    let middle = tabs
        .insert_links(target, position, [urls[0]].into_iter(), 2)
        .unwrap();
    assert_eq!(tabs.children(1, Some(3), pinned), [first, middle, second]);
    tabs.move_item(
        first,
        Some(3),
        pinned,
        Insert::Anchored {
            before: Some(first),
            after: Some(middle),
            fallback: 2,
        },
        3,
    )?;
    assert_eq!(tabs.children(1, Some(3), pinned), [middle, first, second]);
    tabs.finish(3)?;
    tabs.sync()?;
    drop(tabs);
    let tabs = Tabs::open(&dir, 4)?;
    assert_eq!(tabs.children(1, Some(3), pinned), [middle, first, second]);
    assert_eq!(
        tabs.node(second)
            .and_then(|n| n.tab())
            .and_then(|t| t.get(Field::HomeUrl)),
        Some(urls[1])
    );
    drop(tabs);
    fs::remove_dir_all(dir)
}
