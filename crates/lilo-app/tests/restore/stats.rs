use super::{Browser, Result, Value, probe};
use lilo_core::handler::tabs::format_id;
use stitch_sdk::Context;

pub fn check(browser: Browser<'_>, expected: i64) -> Result<()> {
    let context = Context::new()?;
    let mut page = probe::attach(&context)?;
    browser.command("getProfileStats", &Value::Null)?;
    let mut events = Vec::new();
    probe::drain(&mut page, |msg| {
        events.push(msg.get("event").unwrap().as_str().unwrap().to_owned());
        if msg.get("event").and_then(Value::as_str) == Some("profileStats") {
            let counts = msg.get("extensionCounts").unwrap();
            assert_eq!(counts.get(&format_id(1)).unwrap().as_i64(), Some(expected));
        }
    })?;
    drop(browser);
    assert_eq!(events, ["profileStats"]);
    Ok(())
}
