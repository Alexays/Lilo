use super::{Browser, Result, WAIT, WindowApp, layout, payload};
use lilo_store::tabs::Id;
use std::time::Duration;

pub(super) fn exercise(b: &Browser<'_>, app: &WindowApp, first: Id, zoomed: u32) -> Result<()> {
    let (id, view) = (b.active().unwrap(), b.view().unwrap());
    let metrics = || layout::metrics(view);
    let settle = |ms| app.run_until(Duration::from_millis(ms), || false);
    let select = |id| b.command("switchTab", &payload("id", id));
    select(first)?;
    settle(200);
    let frozen = metrics().unwrap();
    let original = layout::narrow(b, 96)?;
    settle(1300);
    assert_eq!(metrics(), Some(frozen), "hidden timer ran");
    select(id)?;
    assert!(
        app.run_until(WAIT, || metrics()
            .is_some_and(|(_, ticks)| ticks > frozen.1)),
        "timer did not resume"
    );
    assert_eq!(b.view(), Some(view));
    assert!(
        app.run_until(WAIT, || layout::width(b).is_some_and(|w| w + 60 < zoomed)),
        "resumed tab did not adopt the narrower viewport"
    );
    b.window().set_frame(original)?;
    assert!(
        app.run_until(WAIT, || layout::width(b) == Some(zoomed)),
        "restoring the window lost the page zoom"
    );
    assert_eq!(b.view(), Some(view));
    Ok(())
}
