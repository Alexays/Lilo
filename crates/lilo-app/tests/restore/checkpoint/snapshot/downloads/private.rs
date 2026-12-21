use super::{Browser, Path, Result, WAIT, WindowApp, cancel, loaded, probe};
use crate::payload;
use lilo_store::downloads::Downloads;
use stitch_sdk::{
    ScriptedPage,
    json::{self, Value},
};

/// The items of each snapshot the chrome received since the last call.
fn snapshots(page: &mut ScriptedPage<'_>) -> Result<Vec<usize>> {
    let mut sizes = Vec::new();
    probe::drain(page, |msg| {
        if msg.get("event").and_then(Value::as_str) == Some("downloadsSnapshot") {
            sizes.push(msg.get("items").and_then(Value::as_array).unwrap().len());
        }
    })?;
    Ok(sizes)
}

/// A private transfer is listed in its space alone, and its unfinished file goes with the space.
pub(super) fn check(
    b: &Browser<'_>,
    app: &WindowApp,
    page: &mut ScriptedPage<'_>,
    dir: &Path,
) -> Result<()> {
    let private = json::parse(br#"{"name":"Temporary","isPrivate":true}"#)?;
    b.command("createSpace", &private)?;
    let first = b.private_space().unwrap();
    let (url, release) = cancel::serve()?;
    b.command("createTab", &json::parse(&format!(r#"{{"url":"{url}"}}"#))?)?;
    loaded(b, app, "/", "Cancel");
    snapshots(page)?;
    let (w, h) = b.window().content_size();
    b.window()
        .dispatch_ui_mouse_click(b.child(), w * 0.65, h * 0.5)?;
    let path = dir.join("pending.bin");
    assert!(app.run_until(WAIT, || path.exists()), "no private transfer");
    b.command("requestDownloadsSnapshot", &Value::Null)?;
    assert_eq!(snapshots(page)?, [1]);
    b.command("createSpace", &private)?;
    let second = b.private_space().unwrap();
    assert_eq!(snapshots(page)?, [0], "another private space lists it");
    b.command("deleteSpace", &payload("id", second))?;
    assert_eq!(b.private_space(), None);
    assert_eq!(snapshots(page)?, [0], "the regular list holds it");
    lilo_store::drain();
    assert!(Downloads::open(dir, 0.)?.is_empty());
    assert!(path.exists());
    b.command("deleteSpace", &payload("id", first))?;
    assert!(
        app.run_until(WAIT, || !path.exists()),
        "the unfinished file outlived its space"
    );
    drop(release);
    Ok(())
}
