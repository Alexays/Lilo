use super::{Core, Opening, command, fs, io};

/// The menu's pane moves: `split.movePaneLeft`, `split.movePaneRight`, `split.movePaneUp` and `split.movePaneDown`.
#[test]
fn a_pane_trades_places_with_the_one_beside_it() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("lilo-moves-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let core = Core::open(&dir, |_| {})?;
    core.open_window(1, Opening::Last)?;
    let active = || core.with_tabs(|t| t.active(1, t.shown_space(1).unwrap()).unwrap());
    let panes = || core.with_tabs(|t| t.split_of(active_of(t)).unwrap().1.panes());
    let left = core.new_tab(1, "https://example.com/", false)?;
    assert_eq!(core.pane_beside(1, "movePaneLeft"), None);
    assert!(!command(&core, "movePaneLeft", "{}")?);
    assert!(command(&core, "newSplitView", "{}")?);
    let top = active();
    let url = r#"{"url":"https://example.com/b","side":"bottom"}"#;
    assert!(command(&core, "splitURL", url)?);
    let bottom = active();
    assert_eq!(panes(), [left, top, bottom]);

    assert_eq!(core.pane_beside(1, "movePaneDown"), None);
    assert_eq!(core.pane_beside(1, "movePaneRight"), None);
    assert_eq!(core.pane_beside(1, "movePaneUp"), Some(top));
    assert!(!command(&core, "movePaneDown", "{}")?);
    assert!(command(&core, "movePaneUp", "{}")?);
    assert_eq!(panes(), [left, bottom, top]);
    assert!(command(&core, "movePaneDown", "{}")?);
    assert_eq!(panes(), [left, top, bottom]);
    assert!(command(&core, "movePaneLeft", "{}")?);
    assert_eq!(panes(), [bottom, top, left]);
    // Both panes on the right touch it: the top one is taken.
    assert!(command(&core, "movePaneRight", "{}")?);
    assert_eq!(panes(), [top, bottom, left]);
    assert_eq!(active(), bottom);
    drop(core);
    lilo_store::drain();
    fs::remove_dir_all(dir)
}

fn active_of(tabs: &lilo_store::tabs::Tabs) -> lilo_store::tabs::Id {
    tabs.active(1, tabs.shown_space(1).unwrap()).unwrap()
}
