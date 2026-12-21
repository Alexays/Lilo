use super::{Core, Opening, command, format_id, fs, io};
use lilo_store::tabs::Layout;

#[test]
fn resize_only_the_visible_boundary_and_keep_it_after_relaunch() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("lilo-divider-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let core = Core::open(&dir, |_| {})?;
    core.open_window(1, Opening::Last)?;
    let active = |core: &Core| core.with_tabs(|t| t.active(1, t.shown_space(1).unwrap()).unwrap());
    let left = core.new_tab(1, "https://example.com/", false)?;
    assert!(command(&core, "newSplitView", "{}")?);
    let top = active(&core);
    assert!(command(
        &core,
        "splitURL",
        r#"{"url":"https://example.com/b","side":"bottom"}"#
    )?);
    let bottom = active(&core);
    let resize = |a, b, ratio| {
        command(
            &core,
            "resizeSplit",
            &format!(
                r#"{{"before":"{}","after":"{}","ratio":{ratio}}}"#,
                format_id(a),
                format_id(b)
            ),
        )
    };
    assert!(!resize(left, bottom, 0.3)?);
    assert!(!resize(top, bottom, 1.0)?);
    assert!(resize(top, bottom, 0.35)?);
    assert!(!resize(top, bottom, 0.35)?);
    assert!(resize(left, top, 0.6)?);
    assert_eq!(active(&core), bottom);
    core.new_tab(1, "https://example.com/background", false)?;
    assert!(!resize(left, top, 0.4)?);
    core.switch_tab(1, bottom)?;
    drop(core);
    let core = Core::open(&dir, |_| {})?;
    core.open_window(1, Opening::Last)?;
    assert_eq!(active(&core), bottom);
    core.with_tabs(|tabs| {
        let (_, tree, children) = tabs.split_of(bottom).unwrap();
        assert_eq!(children, [left, top, bottom]);
        let Layout::Split { ratio, second, .. } = tree else { panic!() };
        assert_eq!(ratio.to_bits(), 0.6_f64.to_bits());
        assert!(matches!(second.as_ref(), Layout::Split { vertical: true, ratio, .. } if ratio.to_bits() == 0.35_f64.to_bits()));
    });
    drop(core);
    lilo_store::drain();
    fs::remove_dir_all(dir)
}
