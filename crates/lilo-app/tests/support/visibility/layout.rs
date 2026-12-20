use super::{Browser, Result, WAIT, WindowApp, shell};
use stitch_sdk::{ViewHandle, window::Rect};

pub(super) fn metrics(view: ViewHandle) -> Option<(u32, u32)> {
    let state = view.state().ok()?;
    let (width, ticks) = state.title().split_once(':')?;
    Some((width.parse().ok()?, ticks.parse().ok()?))
}

fn width(b: &Browser<'_>) -> Option<u32> {
    metrics(b.view()?).map(|(width, _)| width)
}

pub fn check_zoom(b: &Browser<'_>, app: &WindowApp, initial: u32, percent: u32) {
    let expected = (initial * 100 + percent / 2) / percent;
    app.run_until(WAIT, || width(b) == Some(expected));
    assert_eq!(
        width(b),
        Some(expected),
        "viewport at {percent}% from {initial}px"
    );
}

pub fn narrow(b: &Browser<'_>, by: u32) -> Result<Rect> {
    let frame = b.window().frame();
    let mut smaller = frame;
    smaller.width -= f64::from(by);
    b.window().set_frame(smaller)?;
    b.window().set_frame(smaller)?;
    Ok(frame)
}

pub fn sidebar_width(b: &Browser<'_>, app: &WindowApp) -> u32 {
    let (window, _) = b.window().content_size();
    let placed = || width(b).is_some_and(|w| f64::from(w) < window - 150.);
    assert!(app.run_until(WAIT, placed));
    width(b).unwrap()
}

pub(super) fn check(b: &Browser<'_>, app: &WindowApp, view: ViewHandle) -> Result<u32> {
    let initial = sidebar_width(b, app);
    shell::palette(b, app, ":tabs top")?;
    assert!(
        app.run_until(WAIT, || width(b).is_some_and(|w| w > initial + 150)),
        "moving the strip to the top did not expand the page"
    );
    assert_eq!(b.view(), Some(view));
    shell::palette(b, app, ":tabs left")?;
    check_zoom(b, app, initial, 100);
    assert_eq!(b.view(), Some(view));
    shell::check(b, app)?;
    Ok(initial)
}
