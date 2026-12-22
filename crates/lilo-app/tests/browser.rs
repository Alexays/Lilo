mod restore;
mod support;

use lilo_app::{Browser, Result};
use lilo_core::handler::tabs::format_id;
use std::time::Duration;
use stitch_sdk::{
    Context,
    json::{self, Value},
    window::{Window, WindowApp},
};
use support::visibility::address;

fn payload(key: &'static str, id: lilo_store::tabs::Id) -> Value<'static> {
    Value::Object(vec![(key.into(), Value::String(format_id(id).into()))])
}

const WAIT: Duration = Duration::from_secs(12);
fn main() -> Result<()> {
    if let Some(dir) = std::env::var_os("LILO_TEST_CHECKPOINT") {
        return restore::checkpoint::reopen(dir.as_ref());
    }
    let parent = std::env::var("LILO_TEST_PARENT").ok();
    let parent = parent.as_deref().map(str::parse).transpose()?;
    let pid = parent.unwrap_or_else(std::process::id);
    let root = std::env::temp_dir().join(format!("lilo-app-test-{pid}"));
    if parent.is_none() {
        std::fs::create_dir(&root)?;
    }
    let dir = support::fixture::profile(&root);
    let context: &Context = Box::leak(Box::new(Context::new()?));
    let (app, b) = support::fixture::open(context, &dir, Window::new_offscreen)?;
    let key = |_: &_| panic!("a second Lilo opened the folder");
    let again = Browser::open(&app, context, &root, Window::new_offscreen, key, None);
    assert!(again.unwrap_err().to_string().contains("in use"));
    if parent.is_some() {
        let expected = std::env::var("LILO_TEST_TAB")?;
        assert_eq!(format_id(b.active().unwrap()), expected);
        support::loaded(&b, &app, "/final", "Restored");
        return restore::check(b, &app);
    }
    support::remote::check(&b, &app)?;
    let url = support::server()?;
    b.command("createTab", &Value::Null)?;
    let first = b.active().unwrap();
    app.run_until(Duration::from_millis(350), || false);
    address::type_text(&b, &url)?;
    address::edit(&b, &app, "")?;
    address::submit(&b)?;
    support::loaded(&b, &app, "/", "Loaded");
    assert_eq!(b.active(), Some(first));
    support::split::exercise(&b, &app, &url, &dir)?;
    let second = support::focus::exercise(&b, &app, &url)?;
    support::glance::exercise(&b, &app, second)?;
    support::visibility::exercise(&b, &app, &url)?;
    support::menus::exercise(&b, &app, &url)?;
    support::sleep::exercise(&b, &app, &url)?;
    support::pages::exercise(&b, &app, &url)?;
    support::tools::exercise(&b, &app)?;
    support::onboarding::exercise(&b, &app, &root)?;
    support::system::exercise(&b, &app, &url)?;
    support::services::exercise(&b, &app)?;
    support::addons::exercise(&b, &app, &dir)?;
    support::peek::exercise(&b, &app, &url)?;
    support::peek::links(&b, &app)?;
    support::terminal::exercise(&b, &app, &root)?;
    support::agents::exercise(&b, &app, &url, &root)?;
    support::share::exercise(&b, &app)?;
    restore::relaunch(b, &app, &url, &dir)?;
    support::history::check_background(&dir)?;
    support::editor::check(context, &app, &dir)?;
    std::fs::remove_dir_all(root)?;
    Ok(())
}
