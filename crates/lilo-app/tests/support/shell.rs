//! What acts on the app itself: its news and updates, the system's settings, its windows, processes and quit.
use super::{
    Browser, Result, WindowApp,
    around::{Around, Heard, on, run, text, type_in, wait},
    events, fixture, loaded,
    menus::{command, context, delete_folder, filled},
};
use lilo_core::handler::{app::AppCore, tabs::format_id};
use lilo_store::settings::Settings;
use std::{fs, path::Path, rc::Rc, time::Duration};
use stitch_sdk::{
    Context,
    json::Value,
    window::{MousePhase, Quit, WindowEvent},
};

fn version() -> &'static str {
    let config = include_str!("../../../../Xcode/Configs/Base.xcconfig");
    let line = config.lines();
    let mut line = line.filter_map(|line| line.strip_prefix("MARKETING_VERSION = "));
    line.next().unwrap()
}

/// The version whose news were shown, as the folder keeps it.
fn seen(root: &Path) -> Option<String> {
    // A copy, as Lilo has the log open. A log being replaced can be missed.
    let copy = root.join("seen");
    fs::create_dir_all(&copy).unwrap();
    fs::copy(root.join("settings.log"), copy.join("settings.log")).ok()?;
    let settings = Settings::open(&copy, "settings").unwrap().0;
    settings.get("whatsNewVersion", |seen| seen.map(str::to_owned))
}

/// The sheet of What's New opens from its menu, marks the version as seen (whatsNewPresented) and gives the keys back to
/// the page (dismissWhatsNew).
fn news(b: &Browser, app: &WindowApp, root: &Path) -> Result<()> {
    super::around::set(b, "whatsNewVersion", "0.1.0");
    b.choose("showWhatsNew");
    wait(app, "the news were not marked as seen", || {
        seen(root).as_deref() == Some(version())
    });
    app.run_until(Duration::from_millis(500), || false);
    type_in(b, "a")?;
    app.run_until(Duration::from_millis(300), || false);
    let title = || b.view().unwrap().state().unwrap().title().to_owned();
    assert_eq!(title(), "Loaded", "the page gets a key under the sheet");
    type_in(b, "\u{1b}")?;
    app.run_until(Duration::from_millis(500), || false);
    type_in(b, "a")?;
    wait(app, "the page has no keys once the sheet closes", || {
        title() == "a"
    });
    Ok(())
}

/// What the settings show and ask of the system.
fn settings(b: &Browser, heard: &Heard<'_>, around: &Around) -> Result<()> {
    let updater = |automatic: bool| {
        heard.hears("updaterStatus", |event| {
            assert_eq!(text(event, "version"), version());
            assert!(!on(event, "available"), "no feed replaces the source tree");
            on(event, "automatic") == automatic
        });
    };
    run(b, "getUpdaterStatus", "{}")?;
    updater(true);
    run(b, "setAutomaticUpdates", r#"{"enabled":false}"#)?;
    updater(false);
    run(b, "getUpdaterStatus", "{}")?;
    updater(false);
    run(b, "setAutomaticUpdates", r#"{"enabled":true}"#)?;
    updater(true);

    run(b, "getAppIcons", "{}")?;
    heard.hears("appIconsLoaded", |event| {
        let icons = event.get("icons").and_then(Value::as_array).unwrap();
        icons
            .iter()
            .all(|icon| text(icon, "dataURL").contains(text(icon, "id")))
    });
    run(
        b,
        "getAppNames",
        r#"{"ids":["com.apple.finder","com.example.none"]}"#,
    )?;
    heard.hears("appNames", |event| {
        let names = event.get("names").unwrap();
        let finder = text(names, "com.apple.finder");
        assert!(
            !finder.is_empty() && finder != "com.apple.finder",
            "{finder}"
        );
        text(names, "com.example.none") == "com.example.none"
    });
    run(b, "getRunningApps", "{}")?;
    heard.hears("runningApps", |event| {
        let apps = event.get("apps").and_then(Value::as_array).unwrap();
        let known = |app: &Value<'_>| {
            !text(app, "name").is_empty() && !text(app, "bundleId").starts_with("com.apple.")
        };
        apps.iter().all(known)
    });

    let status = |is: bool, invites: bool| {
        heard.hears("defaultBrowserStatusLoaded", |event| {
            on(event, "isDefault") == is && on(event, "shouldInvite") == invites
        });
    };
    run(b, "getDefaultBrowserStatus", "{}")?;
    status(false, true);
    for agrees in [false, true] {
        around.say(agrees);
        run(b, "setDefaultBrowser", "{}")?;
        // Where it stands, then how the system's question ended.
        status(false, true);
        status(agrees, !agrees);
        heard.hears("settingsActionCompleted", |event| {
            text(event, "action") == "setDefaultBrowser"
                && text(event, "level") == if agrees { "info" } else { "error" }
        });
    }
    run(b, "dismissDefaultBrowserInvite", "{}")?;

    around.did("");
    for opens in [
        "openLoginItemsSettings",
        "openFullDiskAccessSettings",
        "openPasswordsApp",
    ] {
        run(b, opens, "{}")?;
    }
    let opened = around.did("open");
    assert!(opened[0].starts_with("x-apple.systempreferences:com.apple.LoginItems"));
    assert!(opened[1].ends_with("Privacy_AllFiles"));
    assert!(Path::new(opened[2].strip_prefix("file://").unwrap()).exists());

    run(b, "getStartupMetrics", "{}")?;
    heard.hears("startupMetricsLoaded", |event| {
        let summary = event.get("summary").unwrap();
        let visible = summary.get("chromeVisualReadyMilliseconds");
        let visible = visible.and_then(Value::as_f64).unwrap();
        let marks = event.get("marks").and_then(Value::as_array).unwrap();
        visible > 0.
            && marks
                .iter()
                .any(|mark| text(mark, "event") == "chromeVisualReady")
    });
    run(b, "copyDiagnosticsReport", "{}")?;
    let report = around.did("copy").remove(0);
    assert!(report.contains(version()) && report.contains("chromeVisualReady"));
    heard.hears("settingsActionCompleted", |event| {
        text(event, "action") == "copyDiagnosticsReport" && text(event, "level") == "info"
    });
    Ok(())
}

/// The window as the system and its interface move it, and its whole state again.
fn window(b: &Browser, app: &WindowApp, heard: &Heard<'_>) -> Result<()> {
    for full in [true, false] {
        b.window_event(WindowEvent::Fullscreen(full));
        heard.hears("windowFullscreenChanged", |event| {
            on(event, "isFullscreen") == full
        });
    }
    // The end of a launch that followed a clean quit has nothing to say.
    heard.rest();
    run(b, "initialStateApplied", "{}")?;
    assert_eq!(heard.rest(), [""; 0]);

    let tab = format_id(b.active().unwrap());
    let shown = filled(b, "spaces")
        .into_iter()
        .find(|item| item.2)
        .unwrap()
        .1;
    let space = shown.split('"').find(|part| part.len() == 36).unwrap();
    for payload in ["{}".to_owned(), format!(r#"{{"spaceId":"{space}"}}"#)] {
        run(b, "requestBrowserStateSync", &payload)?;
        let event = heard.hears("browserStateChanged", |event| {
            text(event, "changedSpaceId") == space
        });
        let state = &event.get("states").and_then(Value::as_array).unwrap()[0];
        assert_eq!(text(state, "activeTabId"), tab);
        let tabs = state.get("tabs").and_then(Value::as_array).unwrap();
        assert!(tabs.iter().any(|row| text(row, "id") == tab));
    }
    run(b, "requestBrowserStateSync", r#"{"spaceId":"gone"}"#)?;
    app.run_until(Duration::from_millis(100), || false);
    Ok(())
}

/// The actions of the Process Manager say how they ended.
fn processes(b: &Browser, app: &WindowApp, heard: &Heard<'_>, url: &str) -> Result<()> {
    let first = b.active().unwrap();
    run(b, "createTab", &format!(r#"{{"url":"{url}process"}}"#))?;
    loaded(b, app, "/process", "Loaded");
    let tab = format_id(b.active().unwrap());
    run(b, "getProcessSnapshot", "{}")?;
    let mut id = String::new();
    let snapshot = heard.hears("processSnapshotUpdated", |_| true);
    for process in snapshot.get("processes").and_then(Value::as_array).unwrap() {
        let tabs = process.get("tabs").and_then(Value::as_array);
        if tabs
            .unwrap_or_default()
            .iter()
            .any(|row| text(row, "id") == tab)
        {
            text(process, "id").clone_into(&mut id);
        }
    }
    assert!(id.starts_with("webContent-"), "{snapshot}");
    let done = |action: &str, level: &str| {
        let event = heard.hears("processManagerActionCompleted", |event| {
            text(event, "action") == action
        });
        assert_eq!(text(&event, "level"), level, "{event}");
        assert!(!text(&event, "message").is_empty());
    };
    let on_tab = format!(r#"{{"tabId":"{tab}"}}"#);
    run(b, "reloadProcessTab", &on_tab)?;
    done("reloadProcessTab", "info");
    loaded(b, app, "/process", "Loaded");
    for (confirmed, level) in [(false, "error"), (true, "info")] {
        let payload = format!(r#"{{"processId":"{id}","confirmed":{confirmed}}}"#);
        run(b, "terminateProcess", &payload)?;
        done("terminateProcess", level);
    }
    run(b, "closeProcessTab", &on_tab)?;
    done("closeProcessTab", "info");
    run(b, "reloadProcessTab", &on_tab)?;
    done("reloadProcessTab", "error");
    b.command("switchToRecentTab", &crate::payload("id", first))
}

/// A press that moves on the bare part of the sidebar's header moves the window, and a double click zooms it.
fn header(b: &Browser, app: &WindowApp, around: &Around) -> Result<()> {
    around.did("");
    let (window, child) = (b.window(), b.child());
    let (x, y) = (150., 14.);
    window.dispatch_ui_mouse(child, MousePhase::Move, x, y)?;
    window.dispatch_ui_mouse(child, MousePhase::Down, x, y)?;
    for step in 1..=3 {
        window.dispatch_ui_mouse(child, MousePhase::Drag, x + 10. * f64::from(step), y)?;
    }
    let moved = app.run_until(Duration::from_secs(5), || !around.did("drag").is_empty());
    window.dispatch_ui_mouse(child, MousePhase::Up, x + 30., y)?;
    assert!(moved, "the window does not follow its header");
    run(b, "maximizeWindow", "{}")?;
    assert_eq!(around.did("zoom").len(), 1);
    Ok(())
}

/// A terminal at work asks before it closes and before Lilo quits, never when the machine shuts down.
fn quit(b: &Browser, app: &WindowApp, root: &Path, around: &Around) -> Result<()> {
    // Terminals of other steps can still be at work.
    let idle = || {
        around.say(true);
        around.did("");
        assert!(b.may_quit(Quit::User));
        around
            .did("confirm")
            .iter()
            .all(|asked| !asked.contains("cat"))
    };
    assert!(idle());
    let home = root.join("quit");
    fs::create_dir(&home)?;
    b.terminals_in(Path::new("/bin/sh"), &home);
    b.choose("newTerminal");
    let tab = b.active().unwrap();
    let printed = |text: &str| {
        let shows = || {
            b.terminal_text(tab)
                .is_some_and(|screen| screen.contains(text))
        };
        wait(app, text, shows);
    };
    wait(app, "no prompt", || {
        b.terminal_text(tab).is_some_and(|text| !text.is_empty())
    });
    let typed = format!(
        r#"{{"tabId":"{}","text":"echo at$((1+1)); cat\r"}}"#,
        format_id(tab)
    );
    run(b, "answerTerminal", &typed)?;
    printed("at2");
    wait(app, "the shell does not start `cat`", || !idle());
    for sure in [false, true] {
        around.say(sure);
        assert_eq!(b.may_quit(Quit::User), sure);
        let asked = around.did("confirm");
        assert!(asked[0].starts_with("Quit Lilo?|"), "{asked:?}");
        assert!(
            asked[0].contains("cat") && asked[0].ends_with("|Quit|Cancel"),
            "{asked:?}"
        );
    }
    assert!(b.may_quit(Quit::System));
    assert!(around.did("confirm").is_empty());
    for sure in [false, true] {
        around.say(sure);
        b.choose("closeTab");
        let asked = around.did("confirm");
        assert!(
            asked[0].starts_with("Close this terminal?|cat"),
            "{asked:?}"
        );
        assert!(asked[0].ends_with("|Close|Cancel"), "{asked:?}");
        assert_eq!(b.active() == Some(tab), !sure);
    }
    assert!(idle(), "a closed terminal is still at work");
    Ok(())
}

/// Screen Time counts the page of each pane, never one of a private space, and silences one it covers.
fn screen_time(b: &Browser, app: &WindowApp) -> Result<()> {
    let first = b.active().unwrap();
    let url = fixture::serve(events::PAGE.as_bytes())?;
    run(b, "createTab", &format!(r#"{{"url":"{url}sound"}}"#))?;
    loaded(b, app, "/sound", "Silent");
    b.command("muteTab", &crate::payload("id", b.active().unwrap()))?;
    let (width, height) = b.window().content_size();
    b.window()
        .dispatch_ui_mouse_click(b.child(), width * 0.65, height * 0.5)?;
    loaded(b, app, "/sound", "Playing");
    let usage = b.usage();
    let [(pane, Some(page))] = usage.as_slice() else {
        panic!("{usage:?}");
    };
    assert_eq!(
        (page.url.as_str(), page.private),
        (&*format!("{url}sound"), false)
    );
    b.block("another pane")?;
    loaded(b, app, "/sound", "Playing");
    b.block(pane)?;
    loaded(b, app, "/sound", "Paused");

    b.choose("newSplitView");
    run(b, "navigate", &format!(r#"{{"url":"{url}beside"}}"#))?;
    loaded(b, app, "/beside", "Rose");
    let panes = b.usage();
    let mut pages: Vec<_> = panes
        .iter()
        .map(|pane| pane.1.as_ref().unwrap().url.as_str())
        .collect();
    pages.sort_unstable();
    assert_eq!(pages, [format!("{url}beside"), format!("{url}sound")]);
    b.choose("closeSplitPane");
    b.command("closeTab", &Value::Null)?;

    b.choose("newPrivateSpace");
    run(b, "navigate", &format!(r#"{{"url":"{url}private"}}"#))?;
    loaded(b, app, "/private", "Rose");
    assert!(b.usage()[0].1.as_ref().unwrap().private);
    let shown = filled(b, "spaces")
        .into_iter()
        .find(|item| item.2)
        .unwrap()
        .1;
    let space = shown.split('"').find(|part| part.len() == 36).unwrap();
    run(b, "deleteSpace", &format!(r#"{{"id":"{space}"}}"#))?;
    b.command("switchToRecentTab", &crate::payload("id", first))
}

/// Folders nest five deep and no deeper, and a tab goes to the last one.
fn sidebar(b: &Browser, app: &WindowApp, url: &str) -> Result<()> {
    let ears = Context::new()?;
    let heard = Heard::new(app, &ears, 1)?;
    let first = b.active().unwrap();
    run(b, "createTab", &format!(r#"{{"url":"{url}deep"}}"#))?;
    loaded(b, app, "/deep", "Loaded");
    let tab = b.active().unwrap();
    let id = format_id(tab);
    run(
        b,
        "createFolder",
        &format!(r#"{{"name":"One","ids":["{id}"]}}"#),
    )?;
    let into = command(&filled(b, "moveToFolder"), "One");
    let mut folder = into
        .split('"')
        .rfind(|part| part.len() == 36)
        .unwrap()
        .to_owned();
    let top = folder.clone();
    let menu = |folder: &str| {
        context(
            b,
            "showFolderContextMenu",
            &format!(r#"{{"id":"{folder}"}}"#),
        )
        .unwrap()
    };
    for depth in 2..=5 {
        b.choose(&command(&menu(&folder), "New Folder"));
        let made = heard.hears("editTabFolder", |_| true);
        text(&made, "id").clone_into(&mut folder);
        // The sidebar waits for its name.
        app.run_until(Duration::from_millis(400), || false);
        type_in(b, &format!("Level {depth}\r"))?;
        heard.hears("browserStatePatch", |event| {
            event.to_string().contains(&format!("Level {depth}"))
        });
    }
    assert!(menu(&folder).iter().all(|item| item.0 != "New Folder"));
    let into = filled(b, "moveToFolder");
    let deepest = into.iter().find(|item| item.1.contains(&folder)).unwrap();
    b.choose(&deepest.1);
    run(b, "requestBrowserStateSync", "{}")?;
    let event = heard.hears("browserStateChanged", |_| true);
    let state = &event.get("states").and_then(Value::as_array).unwrap()[0];
    let items = state.get("treeItems").and_then(Value::as_array).unwrap();
    let (mut at, mut depth) = (id, 0);
    while let Some(parent) = items
        .iter()
        .find(|item| text(item, "itemId") == at)
        .map(|item| text(item, "parentFolderId"))
        .filter(|parent| !parent.is_empty())
    {
        parent.clone_into(&mut at);
        depth += 1;
    }
    assert_eq!((at, depth), (top.clone(), 5));
    drop(heard);
    delete_folder(b, app, &format!(r#"{{"id":"{top}"}}"#))?;
    assert!(menu(&folder).is_empty(), "the folders inside stay");
    b.command("switchToRecentTab", &crate::payload("id", first))
}

pub fn exercise(
    b: &Browser,
    app: &WindowApp,
    url: &str,
    root: &Path,
    around: &Around,
) -> Result<()> {
    let first = b.active().unwrap();
    run(b, "createTab", &format!(r#"{{"url":"{url}shell"}}"#))?;
    loaded(b, app, "/shell", "Loaded");
    news(b, app, root)?;
    header(b, app, around)?;
    let context = Context::new()?;
    let heard = Heard::new(app, &context, 1)?;
    settings(b, &heard, around)?;
    window(b, app, &heard)?;
    processes(b, app, &heard, url)?;
    drop(heard);
    sidebar(b, app, url)?;
    quit(b, app, root, around)?;
    screen_time(b, app)?;
    b.command("switchToRecentTab", &crate::payload("id", first))
}

/// A run that did not end well is told once the interface has its state: its notice holds the news of the version back.
pub fn after_crash(context: &'static Context, app: &Rc<WindowApp>, dir: &Path) -> Result<()> {
    lilo_store::drain();
    let root = fixture::root(dir);
    let home = AppCore::open(root)?;
    home.settings.set("sessionCleanShutdown", Some("false"));
    drop(home);
    lilo_store::drain();
    let b = Browser::open(
        app,
        context,
        root,
        fixture::offscreen,
        |_| Ok([42; 32]),
        None,
    )?;
    wait(app, "chrome did not render", || b.ready());
    super::around::set(&b, "whatsNewVersion", "0.1.0");
    b.choose("showWhatsNew");
    app.run_until(Duration::from_millis(2500), || false);
    assert_eq!(
        seen(root).as_deref(),
        Some("0.1.0"),
        "nothing says that Lilo crashed"
    );
    wait(app, "no news after the notice", || {
        seen(root).as_deref() == Some(version())
    });
    let ears = Context::new()?;
    let heard = Heard::new(app, &ears, 1)?;
    run(&b, "initialStateApplied", "{}")?;
    let told = heard.rest();
    assert!(
        told.iter().all(|name| name != "crashRecoveryDetected"),
        "told twice"
    );
    Ok(())
}
