use lilo_core::handler::{Core, Opening, tabs::format_id};
use lilo_store::tabs::SpaceProps;
use std::io;
use stitch_sdk::json;

#[test]
fn settings_edits_an_inactive_space_without_selecting_it() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("lilo-editor-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let core = Core::open(&dir, |_| {})?;
    core.edit_tabs(|tabs, _| {
        for id in 1..=4 {
            tabs.put_space_props(
                id,
                SpaceProps {
                    private: id == 3,
                    ..SpaceProps::default()
                },
            );
        }
        tabs.show(8, Some(4));
        Ok(())
    })?;
    core.open_window(7, Opening::Last)?;
    let edit = |id| {
        let msg = format!(
            r##"{{"action":"updateSpace","payload":{{"id":"{}","name":"Travel","color":"#173456","material":"glass","archiveAfterHours":0}}}}"##,
            format_id(id)
        );
        core.dispatch(Some(7), json::parse(msg.as_bytes()))
    };
    let reply = edit(2);
    assert!(reply.starts_with(br#"{"event":"spaceUpdated","#));
    let event = json::parse(&reply).unwrap();
    assert_eq!(
        event.get("id").unwrap().as_str(),
        Some(format_id(2).as_str())
    );
    assert!(!edit(4).is_empty(), "window 8 shows it");
    for id in [2, 3, 99] {
        assert!(edit(id).is_empty());
    }
    core.with_tabs(|tabs| {
        assert_eq!(tabs.shown_space(7), Some(1));
        for id in [1, 3] {
            assert_ne!(tabs.space(id).unwrap().props.name.as_ref(), "Travel");
        }
    });
    drop(core);
    lilo_store::drain();
    let core = Core::open(&dir, |_| {})?;
    core.open_window(7, Opening::Last)?;
    core.with_tabs(|tabs| {
        assert_eq!(tabs.shown_space(7), Some(1));
        let props = &tabs.space(2).unwrap().props;
        assert_eq!(props.name.as_ref(), "Travel");
        assert_eq!(props.color.as_ref(), "#173456");
        assert_eq!(props.material.as_ref(), "glass");
        assert_eq!(props.archive_after_hours, 0);
    });
    drop(core);
    lilo_store::drain();
    std::fs::remove_dir_all(dir)
}
