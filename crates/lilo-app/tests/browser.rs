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
/// Runs the whole journey, or the steps named by `LILO_TEST_STEP`, with commas between.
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
    let around = support::around::Around::install();
    let context: &Context = Box::leak(Box::new(Context::new()?));
    let (app, b) = support::fixture::open(context, &dir, support::fixture::offscreen)?;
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
    let step = std::env::var("LILO_TEST_STEP").ok();
    let runs = |name| {
        step.as_deref()
            .is_none_or(|steps| steps.split(',').any(|step| step == name))
    };
    if runs("split") {
        support::split::exercise(&b, &app, &url, &dir)?;
        let second = support::focus::exercise(&b, &app, &url)?;
        support::glance::exercise(&b, &app, second)?;
    }
    if runs("visibility") {
        support::visibility::exercise(&b, &app, &url)?;
    }
    // Before a step takes the interface's events: it follows the keys with what it knows of the tabs.
    if runs("access") {
        support::access::exercise(&b, &app, &url, &root)?;
    }
    if runs("menus") {
        support::menus::exercise(&b, &app, &url)?;
    }
    if runs("sleep") {
        support::sleep::exercise(&b, &app, &url)?;
    }
    if runs("pages") {
        support::pages::exercise(&b, &app, &url)?;
    }
    if runs("tools") {
        support::tools::exercise(&b, &app)?;
    }
    if runs("captures") {
        support::captures::exercise(&b, &app, &root)?;
    }
    if runs("files") {
        support::files::exercise(&b, &app, &root)?;
    }
    if runs("guard") {
        support::guard::exercise(&b, &app, &root)?;
    }
    if runs("devtools") {
        support::devtools::exercise(&b, &app, &root)?;
    }
    if runs("onboarding") {
        support::onboarding::exercise(&b, &app, &root)?;
    }
    if runs("system") {
        support::system::exercise(&b, &app, &url)?;
    }
    if runs("services") {
        support::services::exercise(&b, &app)?;
    }
    if runs("intents") {
        support::intents::exercise(&b, &app, &url)?;
    }
    if runs("addons") {
        support::addons::exercise(&b, &app, &dir)?;
    }
    if runs("store") {
        support::store::exercise(&b, &app, &dir, &root)?;
    }
    if runs("peek") {
        support::peek::exercise(&b, &app, &url)?;
        support::peek::links(&b, &app)?;
    }
    if runs("terminal") {
        support::terminal::exercise(&b, &app, &root)?;
    }
    if runs("terminals") {
        support::terminals::exercise(&b, &app, &root)?;
    }
    if runs("control") {
        support::control::exercise(&b, &app, &root)?;
    }
    if runs("agents") {
        support::agents::exercise(&b, &app, &url, &root)?;
    }
    if runs("talk") {
        support::talk::exercise(&b, &app, &root)?;
    }
    if runs("cursor") {
        support::cursor::exercise(&b, &app, &url, &root)?;
    }
    if runs("share") {
        support::share::exercise(&b, &app)?;
    }
    if runs("locks") {
        support::locks::exercise(&b, &app, &url, &around)?;
    }
    if runs("keys") {
        support::keys::exercise(&b, &app, &url)?;
    }
    if runs("little") {
        support::little::exercise(&b, &app, &url, &around)?;
    }
    if runs("shell") {
        support::shell::exercise(&b, &app, &url, &root, &around)?;
    }
    if runs("extensions") {
        support::extensions::exercise(&b, &app, &dir, &around)?;
    }
    if runs("settings") {
        support::settings::exercise(&b, &app)?;
    }
    if runs("choices") {
        support::choices::exercise(&b, &app, &root)?;
    }
    if let Some(step) = step {
        drop(b);
        stitch_sdk::wait_for_profile_writes();
        if step.split(',').any(|step| step == "quit") {
            support::quit::check(&app, context, &root)?;
        }
        if step.split(',').any(|step| step == "crash") {
            support::shell::after_crash(context, &app, &dir)?;
        }
        return Ok(std::fs::remove_dir_all(root)?);
    }
    restore::relaunch(b, &app, &url, &dir)?;
    support::history::check_background(&dir)?;
    support::editor::check(context, &app, &dir)?;
    support::shell::after_crash(context, &app, &dir)?;
    support::quit::check(&app, context, &root)?;
    std::fs::remove_dir_all(root)?;
    Ok(())
}
