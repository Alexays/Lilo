use super::{Browser, Id, Path, Result};
use lilo_store::tabs::{Layout, Tabs};
use stitch_sdk::window::MousePhase::{Down, Drag, Up};

pub(super) fn saved(dir: &Path, left: Id, right: Id, expected: f64) -> Result<()> {
    lilo_store::drain();
    let tabs = Tabs::open(dir, 0)?;
    let (_, layout, ids) = tabs.split_of(right).unwrap();
    assert_eq!(ids, [left, right]);
    assert!(
        matches!(layout, Layout::Split { ratio, .. } if (*ratio - expected).abs() < 0.002),
        "expected split at {expected}, found {layout:?}"
    );
    Ok(())
}

// The test profile opens with a 260-point sidebar and two 8-point insets.
pub(super) fn x(width: f64, ratio: f64) -> f64 {
    268.0 + (width - 276.0) * ratio
}

pub(super) fn drag(b: &Browser<'_>, dir: &Path, left: Id, right: Id) -> Result<()> {
    let win = b.window();
    let (width, height) = win.content_size();
    let send = |phase, at| win.dispatch_ui_mouse(b.child(), phase, x(width, at), height / 2.0);
    let shown = b.view();
    send(Down, 0.5)?;
    send(Drag, 0.7)?;
    win.dispatch_ui_key_text(b.child(), 53, "\u{1b}")?;
    send(Up, 0.7)?;
    saved(dir, left, right, 0.5)?;
    send(Down, 0.5)?;
    send(Drag, 0.65)?;
    send(Drag, 0.4)?;
    saved(dir, left, right, 0.5)?;
    send(Up, 0.3)?;
    assert_eq!(b.active(), Some(right));
    assert_eq!(b.view(), shown);
    saved(dir, left, right, 0.3)
}
