use lilo_core::handler::{Core, Opening, tabs::format_id, ui};
use lilo_store::tabs::SpaceProps;
use stitch_sdk::json;

fn order(bytes: &[u8]) -> Vec<String> {
    let state = json::parse(bytes).unwrap();
    let rows = state.get("spaces").unwrap().as_array().unwrap();
    rows.iter()
        .map(|s| s.get("id").unwrap().as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn moving_a_space_preserves_selection_and_only_reorders_regular_spaces() -> std::io::Result<()> {
    assert!(ui::handles("moveSpace", true));
    assert!(!ui::handles("moveSpace", false));
    let dir = std::env::temp_dir().join(format!("lilo-order-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let core = Core::open(&dir, |_| {})?;
    core.edit_tabs(|tabs, _| {
        for id in 1..=4 {
            let props = SpaceProps {
                private: id == 2,
                sort_order: i64::try_from(id).unwrap(),
                ..SpaceProps::default()
            };
            tabs.put_space_props(id, props);
        }
        Ok(())
    })?;
    core.open_window(7, Opening::Last)?;
    let reorder = |id, index: i32| {
        let id = format_id(id);
        let msg =
            format!(r#"{{"action":"moveSpace","payload":{{"id":"{id}","toIndex":{index}}}}}"#);
        core.dispatch(Some(7), json::parse(msg.as_bytes()))
    };
    let reply = reorder(4, 0);
    assert!(reply.starts_with(br#"{"event":"spacesReordered","#));
    assert_eq!(order(&reply), [4, 1, 3].map(format_id));
    for id in [2, 4, 9] {
        assert!(!reorder(id, 0).starts_with(br#"{"event":"#));
    }
    assert_eq!(order(&reorder(1, 99)), [4, 3, 1].map(format_id));
    core.with_tabs(|tabs| {
        assert_eq!(tabs.shown_space(7), Some(1));
        assert_eq!(tabs.space(2).unwrap().props.sort_order, 2);
    });
    drop(core);
    let core = Core::open(&dir, |_| {})?;
    let reopened = core.open_window(7, Opening::Last)?;
    assert_eq!(core.with_tabs(|tabs| tabs.shown_space(7)), Some(1));
    assert_eq!(order(reopened.as_bytes()), [4, 3, 1].map(format_id));
    drop(core);
    lilo_store::drain();
    std::fs::remove_dir_all(dir)
}
