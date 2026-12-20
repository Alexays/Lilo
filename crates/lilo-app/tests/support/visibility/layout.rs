use super::{Browser, Result, WAIT, WindowApp, shell};
use stitch_sdk::ViewHandle;

pub(super) fn metrics(view: ViewHandle) -> Option<(u32, u32)> {
    let state = view.state().ok()?;
    let (width, ticks) = state.title().split_once(':')?;
    Some((width.parse().ok()?, ticks.parse().ok()?))
}

pub(super) fn check(browser: &Browser<'_>, app: &WindowApp, view: ViewHandle) -> Result<u32> {
    let width = || metrics(view).map(|(width, _)| width);
    let (window, _) = browser.window().content_size();
    assert!(app.run_until(WAIT, || {
        width().is_some_and(|w| f64::from(w) < window - 150.)
    }));
    let initial = width().unwrap();
    shell::palette(browser, app, ":tabs top")?;
    assert!(
        app.run_until(WAIT, || width().is_some_and(|w| w > initial + 150)),
        "moving the strip to the top did not expand the page"
    );
    assert_eq!(browser.view(), Some(view));
    shell::palette(browser, app, ":tabs left")?;
    assert!(
        app.run_until(WAIT, || width() == Some(initial)),
        "returning the sidebar did not restore the page width"
    );
    assert_eq!(browser.view(), Some(view));
    shell::check(browser, app)?;
    Ok(initial)
}
