use super::{Browser, Result, WAIT, WindowApp, layout, payload};
use lilo_store::tabs::Id;
use std::time::Duration;

pub(super) fn exercise(b: &Browser<'_>, app: &WindowApp, first: Id, initial: u32) -> Result<()> {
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
    layout::check_zoom(b, app, initial - 96, 110);
    b.window().set_frame(original)?;
    layout::check_zoom(b, app, initial, 110);
    assert_eq!(b.view(), Some(view));
    Ok(())
}
