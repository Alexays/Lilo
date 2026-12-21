use lilo_core::handler::Core;
use lilo_store::tabs::SpaceProps;
use std::io;

#[test]
fn deletion_protects_other_windows_private_spaces_and_the_last_regular_space() -> io::Result<()> {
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
        tabs.show(7, Some(1));
        tabs.show(8, Some(2));
        Ok(())
    })?;
    for id in [2, 3] {
        assert_eq!(core.delete_space(7, id, false)?, (false, vec![]));
    }
    core.edit_tabs(|tabs, _| {
        assert_eq!(tabs.shown_space(8), Some(2));
        assert_eq!(tabs.spaces().count(), 3);
        tabs.show(8, None);
        Ok(())
    })?;
    assert!(core.delete_space(7, 1, false)?.0);
    assert_eq!(core.delete_space(7, 2, false)?, (false, vec![]));
    drop(core);
    lilo_store::drain();
    let core = Core::open(&dir, |_| {})?;
    core.restore_window(7)?;
    core.with_tabs(|tabs| {
        assert_eq!(tabs.shown_space(7), Some(2));
        assert!(tabs.space(1).is_none());
        assert!(tabs.space(2).is_some());
    });
    drop(core);
    lilo_store::drain();
    std::fs::remove_dir_all(dir)
}
