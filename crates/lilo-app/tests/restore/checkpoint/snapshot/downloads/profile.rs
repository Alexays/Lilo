use super::{Browser, Path, Result, WAIT, WindowApp, cancel, loaded};
use lilo_core::handler::tabs::format_id;
use stitch_sdk::json;

/// A profile's transfers stop with it, and their unfinished files go.
pub(super) fn check(b: &Browser, app: &WindowApp, dir: &Path) -> Result<()> {
    let space = json::parse(br#"{"name":"Errand","newProfileName":"Errand"}"#)?;
    b.command("createSpace", &space)?;
    let (url, release) = cancel::serve()?;
    b.command("createTab", &json::parse(&format!(r#"{{"url":"{url}"}}"#))?)?;
    loaded(b, app, "/", "Cancel");
    let (w, h) = b.window().content_size();
    b.window()
        .dispatch_ui_mouse_click(b.child(), w * 0.65, h * 0.5)?;
    let path = dir.join("pending.bin");
    assert!(app.run_until(WAIT, || path.exists()), "no transfer");
    let errand = super::super::profiles::owner(dir, b.active().unwrap())?;
    let bye = format!(
        r#"{{"id":"{}","moveTo":"{}"}}"#,
        format_id(errand),
        dir.file_name().unwrap().to_str().unwrap()
    );
    b.command("deleteProfile", &json::parse(&bye)?)?;
    assert!(
        app.run_until(WAIT, || !path.exists()),
        "the unfinished file outlived its profile"
    );
    drop(release);
    Ok(())
}
