mod restore;
mod support;

use lilo_app::{Browser, Result};
use lilo_core::handler::tabs::format_id;
use std::time::Duration;
use stitch_sdk::{
    Context,
    json::{self, Value},
    window::WindowApp,
};
use support::visibility::address;

fn payload(key: &'static str, id: lilo_store::tabs::Id) -> Value<'static> {
    Value::Object(vec![(key.into(), Value::String(format_id(id).into()))])
}

const WAIT: Duration = Duration::from_secs(12);
fn main() -> Result<()> {
    let parent = std::env::var("LILO_TEST_PARENT").ok();
    let parent = parent.as_deref().map(str::parse).transpose()?;
    let pid = parent.unwrap_or_else(std::process::id);
    let dir = std::env::temp_dir().join(format!("lilo-app-test-{pid}"));
    if parent.is_none() {
        std::fs::create_dir(&dir)?;
    }
    let context = Context::new()?;
    let (app, b) = support::fixture::open(&context, &dir)?;
    let loaded = || {
        b.view()
            .is_some_and(|v| v.state().is_ok_and(|s| s.title() == "Loaded"))
    };
    if parent.is_some() {
        let expected = std::env::var("LILO_TEST_TAB")?;
        assert_eq!(format_id(b.active().unwrap()), expected);
        assert!(app.run_until(WAIT, loaded));
        return restore::check(&b, &app);
    }
    support::remote::check(&b, &app)?;
    let url = support::server()?;
    b.command("createTab", &Value::Null)?;
    let first = b.active().unwrap();
    app.run_until(Duration::from_millis(350), || false);
    address::type_text(&b, &url)?;
    address::edit(&b, &app, "")?;
    address::submit(&b)?;
    assert!(app.run_until(WAIT, loaded));
    assert_eq!(b.active(), Some(first));
    let second = support::focus::exercise(&b, &app, &url)?;
    support::glance::exercise(&b, &app, second)?;
    support::visibility::exercise(&b, &app, &url)?;
    support::addons::exercise(&b, &app, &dir)?;
    support::peek::exercise(&b, &app, &url)?;
    restore::relaunch(b, &app, &url, &dir)?;
    support::history::check_background(&dir)?;
    std::fs::remove_dir_all(dir)?;
    Ok(())
}
