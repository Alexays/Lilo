use super::{Browser, Id, Path, Result, WindowApp, support};
use lilo_store::tabs::{Layout, Tabs};

pub(super) fn prepare(dir: &Path, left: Id, right: Id) -> Result<()> {
    let mut tabs = Tabs::open(dir, 0)?;
    assert!(tabs.resize_split(right, [left, right], 0.3));
    tabs.finish(0)?;
    tabs.sync()?;
    Ok(())
}

pub(super) fn reset(b: &Browser<'_>, app: &WindowApp, left: Id, right: Id) -> Result<()> {
    let (width, height) = b.window().content_size();
    // The test profile opens with a 260-point sidebar and two 8-point insets.
    let x = |ratio| 268.0 + (width - 276.0) * ratio;
    let point = x(0.4) / width;
    let second = b.view().unwrap();
    support::click_and_type(b, app, second, point)?;
    b.window()
        .dispatch_ui_mouse_click(b.child(), x(0.3), height / 2.0)?;
    support::visibility::address::submit(b)?;
    lilo_store::drain();
    let dir = std::env::var_os("LILO_TEST_CHECKPOINT").unwrap();
    let tabs = Tabs::open(Path::new(&dir), 0)?;
    let (_, layout, ids) = tabs.split_of(right).unwrap();
    assert_eq!(ids, [left, right]);
    assert!(
        matches!(layout, Layout::Split { ratio, .. } if ratio.to_bits() == 0.5_f64.to_bits()),
        "Enter did not reset the divider: {layout:?}"
    );
    assert_eq!(b.view(), Some(second));
    Ok(())
}
