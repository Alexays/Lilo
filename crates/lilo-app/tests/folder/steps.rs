//! One run of the app on the folder, in a process of its own.
use crate::{Result, json, probe};
use lilo_app::Browser;
use lilo_core::{
    chrome,
    handler::{app::AppCore, tabs::format_id},
};
use lilo_store::app::App;
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::Path,
    rc::Rc,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    time::Duration,
};
use stitch_sdk::{
    Context,
    json::Value,
    window::{ActivationPolicy, Window, WindowApp},
};

static ALERTS: AtomicUsize = AtomicUsize::new(0);
/// Those that only say the copy lies too deep for the path of the agents' socket.
static DEEP: AtomicUsize = AtomicUsize::new(0);
/// Whether the check's server leaves its visitors waiting.
static STALLED: AtomicBool = AtomicBool::new(false);
const PAGE: &[u8] =
    b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n<title>Check</title>";

fn serve() -> Result<String> {
    let server = TcpListener::bind("127.0.0.1:0")?;
    let origin = format!("http://{}/", server.local_addr()?);
    std::thread::spawn(move || {
        let mut waiting = Vec::new();
        for mut stream in server.incoming().flatten() {
            if STALLED.load(Ordering::Relaxed) {
                waiting.push(stream);
                continue;
            }
            let _ = stream.read(&mut [0; 2048]);
            let _ = stream.write_all(PAGE);
        }
    });
    Ok(origin)
}

fn id(name: &'static str, id: &str) -> Value<'static> {
    Value::Object(vec![(name.into(), Value::String(id.to_owned().into()))])
}

/// Opens the folder, goes through every space, and quits; with `use_it`, works in it until it is killed.
/// With `stall`, it quits while a page with a history loads again. `report` gets lines of a word and a value, for the
/// check alone.
pub fn run(root: &Path, report: &Path, use_it: bool, stall: bool) -> Result<()> {
    let mut report = fs::File::create(report)?;
    let place = report.try_clone()?;
    // A panic's message could quote the folder: only its place is kept.
    std::panic::set_hook(Box::new(move |info| {
        if let Some(at) = info.location() {
            let _ = writeln!(&place, "panic {}:{}", at.file(), at.line());
        }
    }));
    let _ = lilo_app::ALERT.set(|text| {
        // The text could quote the folder.
        let deep = text.contains("SUN_LEN");
        let count = if deep { &DEEP } else { &ALERTS };
        count.fetch_add(1, Ordering::Relaxed);
    });
    let context: &Context = Box::leak(Box::new(Context::new()?));
    let app = Rc::new(WindowApp::new(ActivationPolicy::Accessory)?);
    let b = Browser::open(&app, context, root, Window::new_offscreen, |_| Ok([42; 32]))?;
    if !app.run_until(Duration::from_mins(1), || b.ready()) {
        return Err("the interface did not start".into());
    }

    let index = App::open(root)?;
    let spaces: Vec<_> = index.spaces().iter().map(|s| (s.id, s.profile)).collect();
    let windows: Vec<_> = index.windows().map(|(number, _)| number).collect();
    drop(index);
    let mut shown = 0;
    let mut visit = |space| -> Result<()> {
        b.command("switchSpace", &id("id", &format_id(space)))?;
        // A page that cannot load is left after a moment.
        app.run_until(Duration::from_millis(1500), || {
            b.view()
                .is_some_and(|v| v.state().is_ok_and(|s| !s.loading()))
        });
        app.run_until(Duration::from_millis(300), || false);
        if let Some(tab) = b.active() {
            writeln!(report, "shown {}", format_id(tab))?;
        }
        Ok(())
    };
    for &(space, _) in &spaces {
        visit(space)?;
        shown += 1;
    }
    writeln!(report, "spaces {shown}")?;

    if use_it {
        let origin = serve()?;
        writeln!(report, "origin {origin}")?;
        for page in 0.. {
            let ask = format!(r#"{{"url":"{origin}{page}"}}"#);
            b.command("createTab", &json::parse(&ask)?)?;
            app.run_until(Duration::from_secs(10), || {
                b.view()
                    .is_some_and(|v| v.state().is_ok_and(|s| s.title() == "Check"))
            });
            if page == 2 {
                // What is written by now has to survive.
                lilo_store::drain();
                writeln!(report, "kept {}", format_id(b.active().ok_or("no tab")?))?;
            }
        }
    }

    // The settings list the extensions of the profiles the window does not show.
    let home = AppCore::open(root)?;
    let mut extensions = BTreeMap::new();
    let mut page = probe::attach(context)?;
    for &window in windows.iter().chain([&1]) {
        chrome::attach(window, page.ui_handle());
    }
    for &(space, own) in &spaces {
        b.command("switchSpace", &id("id", &format_id(space)))?;
        for &(_, other) in spaces.iter().filter(|(_, profile)| *profile != own) {
            if extensions.contains_key(&other) || !home.has_profile(other) {
                continue;
            }
            let ask = format!(r#"{{"profileId":"{}","live":true}}"#, format_id(other));
            b.command("getProfileExtensions", &json::parse(&ask)?)?;
            probe::drain(&mut page, |event| {
                let name = event.get("event").and_then(Value::as_str);
                if name == Some("profileExtensionsLoaded") {
                    let rows = event.get("extensions").and_then(Value::as_array);
                    let count = |state: &str| {
                        let rows = rows.unwrap_or_default().iter();
                        rows.filter(|row| {
                            row.get("isEnabled").is_some_and(Value::truthy)
                                && (state.is_empty()
                                    || row.get("runtimeStatus").and_then(Value::as_str)
                                        == Some(state))
                        })
                        .count()
                    };
                    extensions.insert(other, (count(""), count("loaded")));
                }
            })?;
        }
    }
    drop(home);
    for (enabled, loaded) in extensions.values() {
        writeln!(report, "enabled {enabled}\nloaded {loaded}")?;
    }
    if stall {
        let origin = serve()?;
        writeln!(report, "origin {origin}")?;
        for (page, action) in ["createTab", "navigate"].into_iter().enumerate() {
            let ask = format!(r#"{{"url":"{origin}{page}"}}"#);
            b.command(action, &json::parse(&ask)?)?;
            let there = || {
                b.view().is_some_and(|v| {
                    v.state()
                        .is_ok_and(|s| !s.loading() && s.history_count() == page + 1)
                })
            };
            if !app.run_until(Duration::from_secs(10), there) {
                let (loading, entries) = b
                    .view()
                    .and_then(|v| v.state().ok())
                    .map_or((false, 0), |s| (s.loading(), s.history_count()));
                writeln!(
                    report,
                    "stuck page {page}, loading {loading}, {entries} entries"
                )?;
                return Err("the check's page did not load".into());
            }
        }
        STALLED.store(true, Ordering::Relaxed);
        let view = b.view().ok_or("no page")?;
        b.command("reload", &Value::Null)?;
        if !app.run_until(Duration::from_secs(10), || {
            view.state().is_ok_and(|s| s.loading())
        }) {
            writeln!(report, "stuck at the reload")?;
            return Err("the check's page did not load again".into());
        }
        writeln!(report, "stack {}", format_id(b.active().ok_or("no tab")?))?;
    }
    drop(b);
    writeln!(report, "alerts {}", ALERTS.load(Ordering::Relaxed))?;
    writeln!(report, "deep {}", DEEP.load(Ordering::Relaxed))?;
    writeln!(report, "ended 1")?;
    Ok(())
}
