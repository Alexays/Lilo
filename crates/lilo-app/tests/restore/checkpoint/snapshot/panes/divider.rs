use super::{
    Browser, Id, Path, Result, WindowApp,
    gesture::{saved, x},
    support,
};

pub(super) fn reset(b: &Browser<'_>, app: &WindowApp, left: Id, right: Id) -> Result<()> {
    let (width, height) = b.window().content_size();
    let second = b.view().unwrap();
    support::click_and_type(b, app, second, x(width, 0.4) / width)?;
    b.window()
        .dispatch_ui_mouse_click(b.child(), x(width, 0.3), height / 2.0)?;
    support::visibility::address::submit(b)?;
    let dir = std::env::var_os("LILO_TEST_CHECKPOINT").unwrap();
    saved(Path::new(&dir), left, right, 0.5)?;
    assert_eq!(b.view(), Some(second));
    Ok(())
}
