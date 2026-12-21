#[path = "split/moves.rs"]
mod moves;
#[path = "split/resize.rs"]
mod resize;
use lilo_core::handler::{Core, Opening, tabs::format_id};
use lilo_store::tabs::{Id, Section, SpaceProps};
use std::{fs, io};
use stitch_sdk::json;

fn command(core: &Core, action: &str, data: &str) -> io::Result<bool> {
    core.split_command(1, action, &json::parse(data).unwrap())
}

#[test]
fn split_order_focus_capacity_and_ungroup_survive_reopen() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("lilo-panes-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let core = Core::open(&dir, |_| {})?;
    core.open_window(1, Opening::Last)?;
    let space = core.with_tabs(|tabs| tabs.shown_space(1).unwrap());
    core.edit_tabs(|tabs, _| {
        tabs.put_space_props(2, SpaceProps::default());
        tabs.show(2, Some(2));
        Ok(())
    })?;
    let create = |window| core.new_tab(window, "https://example.com/", false);
    let other = create(2)?;
    let left = create(1)?;
    let right = create(1)?;
    let drop_tab = |id, side: &str| {
        command(
            &core,
            "splitTab",
            &format!(r#"{{"tabId":"{}","side":"{side}"}}"#, format_id(id)),
        )
    };
    let active = |core: &Core| core.with_tabs(|tabs| tabs.active(1, space).unwrap());
    let panes = |core: &Core| {
        core.with_tabs(|tabs| {
            let id = tabs.active(1, space).unwrap();
            tabs.split_of(id)
                .map(|(_, layout, ids)| {
                    let panes = layout.panes();
                    assert_eq!(panes, ids);
                    panes
                })
                .unwrap_or_default()
        })
    };
    assert!(!drop_tab(other, "left")?);
    assert!(!drop_tab(left, "replace")?);
    assert!(!drop_tab(left, "unknown")?);
    assert!(drop_tab(left, "left")?);
    assert_eq!(panes(&core), [left, right]);
    assert_eq!(active(&core), left);
    assert!(command(&core, "newSplitView", "{}")?);
    let blank = active(&core);
    let url = r#"{"url":"https://example.com/new","side":"bottom"}"#;
    assert!(command(&core, "splitURL", url)?);
    let bottom = active(&core);
    assert_eq!(panes(&core), [left, blank, bottom, right]);
    let roots =
        |core: &Core| core.with_tabs(|t| t.space(space).unwrap().roots(Section::Unpinned).to_vec());
    let before = roots(&core);
    assert!(!command(&core, "splitURL", url)?);
    assert!(!command(&core, "newSplitView", "{}")?);
    assert_eq!(roots(&core), before);
    assert!(drop_tab(left, "replace")?);
    assert_eq!(panes(&core), [bottom, blank, left, right]);
    drop(core);
    let core = Core::open(&dir, |_| {})?;
    core.open_window(1, Opening::Last)?;
    assert_eq!(panes(&core), [bottom, blank, left, right]);
    let remove = |id: Id| {
        command(
            &core,
            "unsplitTab",
            &format!(r#"{{"tabId":"{}"}}"#, format_id(id)),
        )
    };
    assert!(remove(left)?);
    assert_eq!(active(&core), right);
    assert_eq!(panes(&core), [bottom, blank, right]);
    assert!(remove(right)?);
    assert_eq!(active(&core), blank);
    assert!(command(&core, "closeSplitView", "{}")?);
    assert!(panes(&core).is_empty());
    assert!(!remove(blank)?);
    core.with_tabs(|tabs| {
        for id in [left, right, bottom, blank] {
            let node = tabs.node(id).unwrap();
            assert!(node.open_tab() && node.parent.is_none());
        }
    });
    drop(core);
    lilo_store::drain();
    fs::remove_dir_all(dir)
}
