//! One run of the app on the folder, in a process of its own.
use super::fixture::{NOTES, NOTES_KEY, NOTES_PACKAGE};
use crate::{Result, json, probe};
use lilo_app::Browser;
use lilo_core::{
    chrome,
    handler::{Core, app::AppCore, tabs::format_id},
    outside::{self, Outside},
};
use lilo_store::app::App;
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, BufRead, BufReader, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    rc::Rc,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    sync::{Arc, mpsc},
    time::Duration,
};
use stitch_sdk::{
    Context, ViewHandle,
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
    // A connection opened ahead may stay idle: none waits for another.
    std::thread::spawn(move || {
        for mut stream in server.incoming().flatten() {
            std::thread::spawn(move || {
                // Closing on a request half read would reset the connection.
                let lines = BufReader::new(&stream).lines().map_while(io::Result::ok);
                lines.take_while(|line| !line.is_empty()).for_each(drop);
                while STALLED.load(Ordering::Relaxed) {
                    std::thread::park();
                }
                let _ = stream.write_all(PAGE);
            });
        }
    });
    Ok(origin)
}

fn id(name: &'static str, id: &str) -> Value<'static> {
    Value::Object(vec![(name.into(), Value::String(id.to_owned().into()))])
}

/// The system, but for the store: the server at this address, which has the check's own key.
struct Store(String);

impl Outside for Store {
    fn address<'a>(&self, url: &'a str) -> Cow<'a, str> {
        Cow::Owned(format!("{}{url}", self.0))
    }
    fn store_key(&self) -> String {
        NOTES_KEY.into()
    }
}

/// The store of the check, which has one extension.
fn store() -> Result<String> {
    let server = TcpListener::bind("127.0.0.1:0")?;
    let address = format!("http://{}/", server.local_addr()?);
    std::thread::spawn(move || {
        for mut stream in server.incoming().flatten() {
            let lines = BufReader::new(&stream).lines().map_while(io::Result::ok);
            let head: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
            let found = head
                .first()
                .is_some_and(|line| line.contains(NOTES) && line.contains("response=redirect"));
            let (status, body) = if found {
                ("200 OK", NOTES_PACKAGE)
            } else {
                ("404 Not Found", &b""[..])
            };
            let length = body.len();
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
            );
            let _ = stream.write_all(body);
        }
    });
    Ok(address)
}

/// Where the check puts what WebKit keeps for the profiles of `root`.
pub fn webkit(root: &Path) -> PathBuf {
    root.with_file_name("home/Library/WebKit/fr.arouillard.lilo")
}

/// Every cookie the session of `view` holds, as JSON.
fn cookies(app: &WindowApp, view: ViewHandle) -> Result<String> {
    let (send, answer) = mpsc::channel();
    let inspector = view.open_inspector(move |message| {
        let _ = send.send(message.to_owned());
    })?;
    inspector.send(r#"{"id":7001,"method":"Storage.getCookies"}"#)?;
    let mut found = None;
    app.run_until(Duration::from_secs(20), || {
        found = answer
            .try_iter()
            .find(|m: &String| m.contains(r#""id":7001"#));
        found.is_some()
    });
    found.ok_or_else(|| "the session does not tell its cookies".into())
}

/// Takes over all of a folder of Lilo 0.21.0, as the launch and the first window on each profile do.
pub fn take_over(root: &Path) -> Result<()> {
    let home = Arc::new(AppCore::open(root)?);
    home.move_in()?;
    let mut profiles: Vec<_> = home.index().spaces().iter().map(|s| s.profile).collect();
    profiles.dedup();
    for profile in profiles {
        Core::open_profile(&home, profile, |_| {})?;
    }
    lilo_store::drain();
    Ok(())
}

/// Opens the folder, goes through every space, and quits. `cut` and `offline`, which finds no store, then wait to be killed, `kill` works in the folder
/// until it is, and `recover` quits while a page with a history loads again. `report` gets lines of a word and a value, for the
/// check alone.
pub fn run(root: &Path, report: &Path, step: &str) -> Result<()> {
    let (use_it, stall) = (step == "kill", step == "recover");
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
    let store = if step == "offline" {
        "http://127.0.0.1:9/".into()
    } else {
        store()?
    };
    outside::replace(Rc::new(Store(store)));
    let context: &Context = Box::leak(Box::new(Context::new()?));
    let app = Rc::new(WindowApp::new(ActivationPolicy::Accessory)?);
    let b = Browser::open(
        &app,
        context,
        root,
        Window::new_offscreen,
        |_| Ok([42; 32]),
        Some(webkit(root)),
    )?;
    if !app.run_until(Duration::from_mins(1), || b.ready()) {
        return Err("the interface did not start".into());
    }

    let index = App::open(root)?;
    let spaces: Vec<_> = index.spaces().iter().map(|s| (s.id, s.profile)).collect();
    let windows: Vec<_> = index.windows().map(|(number, _)| number).collect();
    drop(index);
    let mut shown = 0;
    let mut told = BTreeSet::new();
    let mut visit = |space, profile| -> Result<()> {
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
        if let Some(view) = b.view().filter(|_| !told.contains(&profile)) {
            let list = cookies(&app, view)?;
            writeln!(report, "cookies {} {list}", format_id(profile))?;
            told.insert(profile);
        }
        Ok(())
    };
    for &(space, profile) in &spaces {
        visit(space, profile)?;
        shown += 1;
    }
    writeln!(report, "spaces {shown}")?;
    // A profile with no page in its spaces answers through one of the check's.
    for &(space, profile) in &spaces {
        if !told.contains(&profile) {
            let origin = serve()?;
            writeln!(report, "origin {origin}")?;
            b.command("switchSpace", &id("id", &format_id(space)))?;
            let ask = format!(r#"{{"url":"{origin}"}}"#);
            b.command("createTab", &json::parse(&ask)?)?;
            app.run_until(Duration::from_secs(10), || b.view().is_some());
            let list = cookies(&app, b.view().ok_or("no page for a profile")?)?;
            writeln!(report, "cookies {} {list}", format_id(profile))?;
            told.insert(profile);
        }
    }
    if step == "cut" {
        // The extensions came again from the store, and took what they had stored.
        let kept = |entry: fs::DirEntry| {
            let data = entry.path().join("Stitch/extensions").join(NOTES);
            data.join("storage-local.v2.json").exists()
        };
        let profiles = root.join("Profiles");
        let all = || fs::read_dir(&profiles).is_ok_and(|all| all.flatten().all(kept));
        if !app.run_until(Duration::from_secs(20), all) {
            return Err("an extension did not come back".into());
        }
    }
    if matches!(step, "cut" | "offline") {
        writeln!(report, "waits 1")?;
        app.run_until(Duration::from_mins(1), || false);
        return Err("nothing killed the step".into());
    }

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
    let mut page = probe::open(context)?;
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
            // A page not begun has an entry too, which the next one would replace.
            let there = || {
                b.view().is_some_and(|v| {
                    v.state().is_ok_and(|s| {
                        !s.loading() && s.title() == "Check" && s.history_count() == page + 1
                    })
                })
            };
            if !app.run_until(Duration::from_secs(10), there) {
                if let Some(state) = b.view().and_then(|v| v.state().ok()) {
                    writeln!(
                        report,
                        "stuck page {page}, ours {}, loading {}, {} entries, error {} {}",
                        state.url().starts_with(&origin),
                        state.loading(),
                        state.history_count(),
                        state.error_domain(),
                        state.error_code(),
                    )?;
                }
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
