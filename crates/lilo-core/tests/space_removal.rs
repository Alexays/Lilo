use lilo_core::handler::{Core, Opening};
use lilo_store::tabs::SpaceProps;
use std::io;

#[test]
fn deletion_protects_shown_spaces_and_the_last_regular_space() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("lilo-removal-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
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
        tabs.show(8, Some(2));
        Ok(())
    })?;
    core.open_window(7, Opening::Last)?;
    for id in [1, 2, 9] {
        assert_eq!(core.delete_space(id)?, None);
    }
    core.edit_tabs(|tabs, _| {
        assert_eq!(tabs.shown_space(8), Some(2));
        assert_eq!(tabs.spaces().count(), 3);
        tabs.show(7, Some(2));
        tabs.show(8, None);
        Ok(())
    })?;
    assert_eq!(core.delete_space(3)?, Some(vec![]));
    assert_eq!(core.delete_space(1)?, Some(vec![]));
    core.edit_tabs(|tabs, _| {
        tabs.show(7, None);
        Ok(())
    })?;
    assert_eq!(core.delete_space(2)?, None);
    drop(core);
    lilo_store::drain();
    let core = Core::open(&dir, |_| {})?;
    core.open_window(7, Opening::Last)?;
    core.with_tabs(|tabs| {
        assert_eq!(tabs.shown_space(7), Some(2));
        assert!(tabs.space(1).is_none());
        assert!(tabs.space(2).is_some());
    });
    drop(core);
    lilo_store::drain();
    std::fs::remove_dir_all(dir)
}
