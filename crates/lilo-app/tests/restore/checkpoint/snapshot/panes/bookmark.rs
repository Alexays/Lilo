use super::{
    Browser, Id, Result, WAIT, WindowApp,
    support::{click_and_type, frame},
};
use crate::payload;

pub(super) fn check(b: &Browser<'_>, app: &WindowApp, right: Id) -> Result<()> {
    let view = b.view().unwrap();
    b.command("bookmarkTab", &payload("id", right))?;
    let start = frame(view);
    assert!(
        app.run_until(WAIT, || frame(view) > start + 10),
        "bookmarking the selected pane left it bound to a removed slot"
    );
    click_and_type(b, app, view, 0.42)?;
    assert_eq!(b.active(), Some(right));
    assert_eq!(b.view(), Some(view));
    Ok(())
}
