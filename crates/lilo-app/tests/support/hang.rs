//! A page that stops answering, which the engine tells after 30 seconds: it hangs while other steps run.
use super::{Browser, Result, WindowApp, desk, loaded};
use desk::{Desk, text};
use lilo_core::handler::tabs::format_id;
use lilo_store::tabs::Id;
use std::time::Duration;
use stitch_sdk::json::Value;

const PAGE: &str = "<!doctype html><title>Busy</title><body style='margin:0;min-height:100vh'
onclick='for(;;);'></body>";

/// Hangs a tab, on a site of its own, which has a process of its own.
pub fn start(b: &Browser, desk: &Desk<'_>) -> Result<Id> {
    let url = desk::serve(|_| Some(("text/html", PAGE.into())))?;
    let url = url.replace("127.0.0.1", "localhost");
    desk.open(&format!("{url}private?token=1"), "Busy")?;
    desk.click(0.6, 0.5)?;
    Ok(b.active().unwrap())
}

pub fn finish(b: &Browser, app: &WindowApp, desk: &Desk<'_>, tab: Id) -> Result<()> {
    let id = format_id(tab);
    let answers = |yes| {
        let id = id.clone();
        move |e: &Value<'_>| {
            text(e, "tabId") == id && e.get("responsive").is_some_and(Value::truthy) == yes
        }
    };
    let long = Duration::from_secs(40);
    let hung = desk.hears_within(long, "pageResponsivenessChanged", answers(false));
    assert_eq!(text(&hung, "host"), "localhost");
    desk.run("getProcessSnapshot", "null")?;
    desk.hears("processSnapshotUpdated", |e| {
        let processes = e.get("processes").and_then(Value::as_array).unwrap();
        processes.iter().any(|process| {
            let tabs = process.get("tabs").and_then(Value::as_array).unwrap();
            let hung = !process.get("webProcessIsResponsive").unwrap().truthy();
            hung && tabs.iter().any(|tab| text(tab, "id") == id)
        })
    });

    // Its report names the site alone.
    let url = desk::serve(|_| Some(("text/html", b"<title>Report</title>".to_vec())))?;
    desk.web(&url);
    desk.run("switchTab", &format!(r#"{{"id":"{id}"}}"#))?;
    desk.run("reportUnresponsivePage", "null")?;
    assert_ne!(b.active(), Some(tab));
    loaded(b, app, "", "Report");
    let report = b.view().unwrap().state()?.url().to_owned();
    let form = "https://github.com/Alexays/Lilo/issues/new?";
    assert!(report.starts_with(&format!("{url}{form}")), "{report}");
    assert!(report.contains("title=%5BBug%5D%20localhost%20keeps%20freezing"));
    assert!(!report.contains("private") && !report.contains("token"));
    desk.run("closeTab", "null")?;

    // Reload ends the page's process and loads it again.
    desk.run("switchTab", &format!(r#"{{"id":"{id}"}}"#))?;
    b.choose("reload");
    desk.hears("pageResponsivenessChanged", answers(true));
    loaded(b, app, "/private?token=1", "Busy");
    desk.run("closeTab", "null")?;
    Ok(())
}
