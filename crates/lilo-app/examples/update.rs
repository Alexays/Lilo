//! The app examples/update.mjs packages and updates: it takes the steps UPDATE_TEST names, and what opens after an
//! update only says so.
use lilo_app::{ALERT, Browser, Package, Result};
use std::{fs, rc::Rc, sync::Mutex, time::Duration};
use stitch_sdk::{
    Context, json,
    window::{ActivationPolicy, Window, WindowApp},
};

const WAIT: Duration = Duration::from_mins(1);
static ALERTS: Mutex<String> = Mutex::new(String::new());

fn main() -> Result<()> {
    let package = Package::open()?;
    let dir = &package.data;
    let build = package.installed.as_ref().map_or(0, |this| this.build);
    // Opened by the update, which hands down its environment.
    if build == 2 {
        fs::write(dir.join("reopened"), build.to_string())?;
        return Ok(());
    }
    let step = std::env::var("UPDATE_TEST")?;
    let _ = ALERT.set(|text| ALERTS.lock().unwrap().push_str(text));
    let app = Rc::new(WindowApp::new(ActivationPolicy::Accessory)?);
    let context = Box::leak(Box::new(Context::new()?));
    let browser = Browser::open(
        &app,
        context,
        dir,
        Window::new_offscreen,
        |_| Ok([42; 32]),
        None,
    )?;
    assert!(app.run_until(WAIT, || browser.ready()));
    let run = |action: &str, payload: &str| browser.command(action, &json::parse(payload).unwrap());
    let shown = || {
        !browser
            .update_ready()
            .ends_with(r#""updateReady","version":null}"#)
    };
    let alerted = || !ALERTS.lock().unwrap().is_empty();
    browser.post(
        "core",
        r#"{"action":"setSetting","payload":{"key":"locale","value":"en"}}"#,
    );
    match step.as_str() {
        "relaunch" => {
            assert!(app.run_until(WAIT, shown), "no update at launch");
            run("dismissUpdate", "{}")?;
            assert!(!shown());
            run("checkForUpdates", "{}")?;
            assert!(shown() && !alerted());
            run("setAutomaticUpdates", r#"{"enabled":false}"#)?;
            run("installUpdate", "{}")?;
            // Installing ends the app by itself.
            app.run();
        }
        "quit" => {
            assert!(!app.run_until(Duration::from_secs(2), shown), "it is off");
            browser.choose("checkForUpdates");
            assert!(app.run_until(WAIT, shown), "no update when asked");
            run("dismissUpdate", "{}")?;
        }
        _ => {
            run("checkForUpdates", "{}")?;
            // That it downloads is no answer yet.
            let answered = || alerted() && !ALERTS.lock().unwrap().ends_with("quit Lilo.");
            assert!(app.run_until(WAIT, answered), "no answer");
            assert!(!shown());
        }
    }
    drop(browser);
    fs::write(dir.join("alerts"), &*ALERTS.lock().unwrap())?;
    Ok(())
}
