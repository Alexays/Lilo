mod restore;
mod support;

use lilo_app::{Browser, Result};
use lilo_core::{handler::tabs::format_id, page};
use std::{rc::Rc, time::Duration};
use stitch_sdk::{
    Context,
    json::{self, Value},
    window::{ActivationPolicy, WindowApp},
};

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
    let app = Rc::new(WindowApp::new(ActivationPolicy::Regular)?);
    let context = Context::new()?;
    let b = Browser::open(&app, &context, &dir)?;
    let runner = Rc::clone(&app);
    b.window().set_always_on_top(true);
    b.on_ready(move || runner.stop());
    // The first native event loop must start before run_until can pump events.
    let (started, watchdog) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        if watchdog.recv_timeout(WAIT) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
            std::process::abort();
        }
    });
    app.run();
    started.send(())?;
    let loaded = || {
        b.view()
            .is_some_and(|v| v.state().is_ok_and(|s| s.title() == "Loaded"))
    };
    if parent.is_some() {
        let expected = std::env::var("LILO_TEST_TAB")?;
        assert_eq!(format_id(b.active().unwrap()), expected);
        assert!(app.run_until(WAIT, loaded));
        support::history::check_history(&b, &app)?;
        return restore::check(&b, &app);
    }
    support::remote::check(&b, &app)?;
    let url = support::server()?;
    b.command("createTab", &Value::Null)?;
    let first = b.active().unwrap();
    let settle = |ms| app.run_until(Duration::from_millis(ms), || false);
    let key = |code, text: &str| b.window().dispatch_ui_key_text(b.child(), code, text);
    settle(350);
    for c in url.chars() {
        key(0, &c.to_string())?;
    }
    settle(250);
    key(36, "\r")?;
    assert!(app.run_until(WAIT, loaded));
    let view = b.view();
    let second = support::focus::exercise(&b, &app, &url)?;
    let saved = payload("id", second);
    let original = page::view(second).unwrap();
    b.command("bookmarkTab", &saved)?;
    let glance = payload("tabId", second);
    b.command("showTabGlance", &glance)?;
    b.command("hideTabGlance", &Value::Null)?;
    assert_eq!(page::view(second), Some(original));
    assert!(original.state().is_ok());
    b.command("closeTab", &saved)?;
    assert!(page::view(second).is_none() && original.state().is_err());
    b.command("showTabGlance", &glance)?;
    let dismissed = page::view(second).unwrap();
    b.command("hideTabGlance", &Value::Null)?;
    assert!(page::view(second).is_none() && dismissed.state().is_err());
    b.command("showTabGlance", &glance)?;
    assert_eq!(b.view(), view);
    let preview = page::view(second).expect("a closed favorite loads on demand");
    b.command("switchTab", &saved)?;
    b.command("hideTabGlance", &Value::Null)?;
    assert_eq!(b.view(), Some(preview));
    assert!(app.run_until(WAIT, loaded));
    b.command("unbookmarkTab", &saved)?;
    b.command("switchTab", &payload("id", first))?;
    b.command("closeTab", &saved)?;
    assert!(page::view(second).is_none() && preview.state().is_err());
    assert_eq!(b.active(), Some(first));
    support::visibility::exercise(&b, &app, &url)?;
    support::addons::exercise(&b, &app, &dir)?;
    support::peek::exercise(&b, &app, &url)?;
    restore::relaunch(b, &app, &url)?;
    support::history::check_background(&dir)?;
    std::fs::remove_dir_all(dir)?;
    Ok(())
}
