use super::{Browser, Result, Value, json};
use lilo_core::{chrome, handler::tabs::format_id};
use std::path::Path;
use stitch_sdk::{Context, Size};

// Take over chrome delivery only after the last interaction, before dropping the browser.
pub fn check(browser: Browser<'_>, expected: i64) -> Result<()> {
    let context = Context::new()?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/restore");
    let receive =
        "window.__lilo = {receive: e => window.webkit.messageHandlers.probe.postMessage(e)};";
    let size = Size {
        width: 1,
        height: 1,
        scale: 1.0,
    };
    let scripts = [("probe.js", receive)];
    let mut page = context.load_script_file(&dir, "stats.html", &["probe"], &scripts, size)?;
    let ui = page.ui_handle();
    chrome::attach(1, ui);
    browser.command("getProfileStats", &Value::Null)?;
    ui.call_global(0, "__lilo.receive", r#"{"event":"end"}"#)?;
    page.draw_rgba(1, &mut [0; 4], 1, 1, 4, 0)?;
    let mut events = Vec::new();
    ui.drain_messages(|_, raw| {
        let msg = json::parse(raw).unwrap();
        events.push(msg.get("event").unwrap().as_str().unwrap().to_owned());
        if msg.get("event").and_then(Value::as_str) == Some("profileStats") {
            let counts = msg.get("extensionCounts").unwrap();
            assert_eq!(counts.get(&format_id(1)).unwrap().as_i64(), Some(expected));
        }
    })?;
    drop(browser);
    assert_eq!(events, ["profileStats", "end"]);
    Ok(())
}
