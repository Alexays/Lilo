use super::{Browser, Result, Value, json};
use lilo_core::{chrome, handler::tabs::format_id};
use std::path::Path;
use stitch_sdk::{Context, Size};

// Take over chrome delivery only after the last interaction, before dropping the browser.
pub fn check(browser: Browser<'_>, expected: i64) -> Result<()> {
    let context = Context::new()?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/restore");
    let mut page = context.load_script_file(
        &dir,
        "stats.html",
        &["probe"],
        &[],
        Size {
            width: 1,
            height: 1,
            scale: 1.0,
        },
    )?;
    let ui = page.ui_handle();
    chrome::attach(1, ui);
    browser.command("getProfileStats", &Value::Null)?;
    page.draw_rgba(1, &mut [0; 4], 1, 1, 4, 0)?;
    let mut counts = Vec::new();
    ui.drain_messages(|_, raw| {
        let msg = json::parse(raw).unwrap();
        if msg.get("event").and_then(Value::as_str) == Some("profileStats") {
            let profiles = msg.get("extensionCounts").unwrap();
            counts.push(profiles.get(&format_id(1)).and_then(Value::as_i64));
        }
    })?;
    drop(browser);
    assert_eq!(counts, [Some(expected)]);
    Ok(())
}
