use super::{Browser, Result, WAIT, WindowApp, layout, payload};
use lilo_store::tabs::Id;
use std::time::Duration;

pub(super) fn exercise(
    browser: &Browser<'_>,
    app: &WindowApp,
    first: Id,
    zoomed: u32,
) -> Result<()> {
    let id = browser.active().unwrap();
    let view = browser.view().unwrap();
    let metrics = || layout::metrics(view);
    let settle = |ms| app.run_until(Duration::from_millis(ms), || false);
    let select = |id| browser.command("switchTab", &payload("id", id));
    select(first)?;
    settle(200);
    let frozen = metrics().unwrap();
    let original = browser.window().frame();
    let mut smaller = original;
    smaller.width -= 96.;
    browser.window().set_frame(smaller)?;
    browser.window().set_frame(smaller)?;
    settle(1300);
    assert_eq!(metrics(), Some(frozen), "hidden timer ran");
    select(id)?;
    assert!(
        app.run_until(WAIT, || metrics()
            .is_some_and(|(_, ticks)| ticks > frozen.1)),
        "timer did not resume"
    );
    let width = || metrics().map(|(width, _)| width);
    assert_eq!(browser.view(), Some(view));
    assert!(
        app.run_until(WAIT, || width().is_some_and(|w| w + 60 < zoomed)),
        "resumed tab did not adopt the narrower viewport"
    );
    browser.window().set_frame(original)?;
    assert!(
        app.run_until(WAIT, || width() == Some(zoomed)),
        "restoring the window lost the page zoom"
    );
    assert_eq!(browser.view(), Some(view));
    Ok(())
}
