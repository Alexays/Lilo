use lilo_store::tabs::{Field, RECENTLY_CLOSED, Section, SpaceProps, Tab, Tabs};
use std::{fs, io};

#[test]
fn private_closures_cannot_evict_regular_or_other_private_undo() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("lilo-undo-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let mut tabs = Tabs::open(&dir, 0)?;
    for id in 1..=4 {
        let props = SpaceProps {
            private: id > 2,
            ..SpaceProps::default()
        };
        tabs.put_space_props(id, props);
    }
    let limit = RECENTLY_CLOSED as u128;
    for i in 0..limit {
        tabs.push_closed_page(1 + i % 2, 100 + i, Tab::default(), 1)?;
    }
    tabs.finish(1)?;
    tabs.sync()?;
    let log = dir.join("tabs.log");
    let regular = fs::read(&log)?;
    tabs.create_tab(3, 42, Tab::default(), Section::Unpinned, Some(7), 2)?;
    tabs.show(7, Some(3));
    tabs.close_window(7, true, 2);
    for i in 0..=limit {
        let mut tab = Tab::default();
        tab.set(Field::Url, Some("https://private.example/"));
        tabs.push_closed_page(4, 200 + i, tab, 3)?;
    }
    tabs.finish(3)?;
    tabs.sync()?;
    assert_eq!(fs::read(&log)?, regular);
    assert_eq!(tabs.recently_closed().count(), 2 * RECENTLY_CLOSED + 1);
    assert!(
        tabs.recently_closed()
            .any(|e| e.window == Some((3, Some(42))))
    );
    let oldest = tabs
        .recently_closed()
        .flat_map(|e| &e.tabs)
        .find(|t| t.space == 4);
    assert_eq!(oldest.unwrap().id, 201);
    tabs.push_closed_page(2, 300, Tab::default(), 4)?;
    tabs.delete_space(4);
    tabs.finish(4)?;
    assert_eq!(tabs.recently_closed().count(), RECENTLY_CLOSED + 1);
    tabs.sync()?;
    drop(tabs);
    let reopened = Tabs::open(&dir, 5)?;
    let ids: Vec<_> = reopened.recently_closed().map(|e| e.tabs[0].id).collect();
    assert_eq!(ids, (101..100 + limit).chain([300]).collect::<Vec<_>>());
    drop(reopened);
    fs::remove_dir_all(dir)
}
