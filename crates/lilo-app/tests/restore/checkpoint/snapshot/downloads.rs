mod cancel;
mod files;
mod private;
mod profile;
use super::{Browser, Path, Result, WindowApp, fs};
use crate::{
    WAIT,
    restore::probe,
    support::{fixture, loaded},
};
use lilo_store::{downloads::Downloads, drain, settings::Settings};
use stitch_sdk::{
    Context, Navigate,
    json::{self, Value},
};

pub fn prepare(dir: &Path) -> Result<()> {
    Settings::open(fixture::root(dir), "settings")?
        .0
        .set("downloadsFolder", dir.to_str());
    drain();
    fs::write(dir.join("report.txt"), b"keep")?;
    Ok(())
}

pub fn check(b: &Browser, app: &WindowApp) -> Result<()> {
    const BODY: &[u8] = b"<title>Files</title><a style='position:fixed;inset:0' download='report.txt' href='/file'>Save</a>";
    let dir = std::path::PathBuf::from(std::env::var_os("LILO_TEST_CHECKPOINT").unwrap());
    let ctx = Context::new()?;
    let mut page = probe::attach(&ctx)?;
    let url = fixture::serve(BODY)?;
    b.view().unwrap().navigate(Navigate::Load {
        url: &url,
        replace: false,
    })?;
    loaded(b, app, "/", "Files");
    let (w, h) = b.window().content_size();
    b.window()
        .dispatch_ui_mouse_click(b.child(), w * 0.65, h * 0.5)?;
    let (mut started, mut done) = (None, None);
    assert!(
        app.run_until(WAIT, || {
            probe::drain(&mut page, |msg| {
                if msg.get("event").and_then(Value::as_str) != Some("downloadUpdated") {
                    return;
                }
                assert!(msg.get("destinationPath").is_none());
                let id = msg.get("id").and_then(Value::as_i64).unwrap();
                match msg.get("state").and_then(Value::as_str) {
                    Some("inProgress") => started = Some(id),
                    Some("complete") => {
                        assert_eq!(started, Some(id));
                        assert_eq!(
                            msg.get("bytesReceived").and_then(Value::as_i64),
                            i64::try_from(BODY.len()).ok()
                        );
                        done = Some(id);
                    }
                    other => panic!("unexpected download state {other:?}"),
                }
            })
            .unwrap();
            done.is_some()
        }),
        "no completed transfer, started {started:?}"
    );
    let id = done.unwrap();
    let path = dir.join("report (1).txt");
    assert_eq!(fs::read(dir.join("report.txt"))?, b"keep");
    assert_eq!(fs::read(&path)?, BODY);
    drain();
    let saved = Downloads::open(&dir, 0.)?;
    assert_eq!(saved.get(id).unwrap().state, "complete");
    b.command("requestDownloadsSnapshot", &Value::Null)?;
    let mut seen = false;
    probe::drain(&mut page, |msg| {
        if msg.get("event").and_then(Value::as_str) == Some("downloadsSnapshot") {
            let items = msg.get("items").and_then(Value::as_array).unwrap();
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].get("id").and_then(Value::as_i64), Some(id));
            seen = true;
        }
    })?;
    assert!(seen);
    let item = format!(r#"{{"id":{id}}}"#);
    b.command("eraseDownload", &json::parse(item.as_bytes())?)?;
    drain();
    assert!(Downloads::open(&dir, 0.)?.is_empty());
    assert_eq!(fs::read(path)?, BODY);
    files::check(b, app, &mut page, &dir)?;
    cancel::check(b, app, &mut page, &dir)?;
    private::check(b, app, &mut page, &dir)?;
    profile::check(b, app, &dir)?;
    lilo_core::chrome::detach(1);
    Ok(())
}
