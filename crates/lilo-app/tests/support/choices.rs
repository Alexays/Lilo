//! What the settings of the terminal, of privacy and of the app itself change once they are set.
use super::{
    Browser, Result, Value, WAIT, WindowApp,
    around::Around,
    desk::{self, Desk, text},
    fixture, json,
    terminal::printed,
    terminals::{shell, shows},
    tools::ask,
};
use lilo_core::{handler::tabs::format_id, page};
use std::{fs, path::Path, time::Duration};
use stitch_sdk::{
    Context,
    window::{LoginItem, MenuItem, Power},
};

/// Shows what a frame of another site could keep.
const AROUND: &str = "<!doctype html><title>Around</title><script>
onmessage = e => document.title = `kept ${e.data}`;
document.write(`<iframe src='http://localhost:${location.port}/frame'></iframe>`);</script>";
const FRAME: &str = "<!doctype html><script>
document.cookie = 'third=1; SameSite=None; Secure';
parent.postMessage(document.cookie, '*');</script>";

fn terminals(b: &Browser, app: &WindowApp, desk: &Desk<'_>, root: &Path) -> Result<()> {
    let home = root.join("choices");
    fs::create_dir(&home)?;
    b.terminals_in(&shell(&home)?, &home);
    let web = b.active();
    desk.set("terminalEnabled", "false");
    b.choose("newTerminal");
    assert_eq!(b.active(), web);
    desk.set("terminalEnabled", "true");

    b.choose("newTerminal");
    let one = printed(b, app, "ready>");
    let answer = |tab, keys: &str| {
        let payload = format!(r#"{{"tabId":"{}","text":"{keys}"}}"#, format_id(tab));
        b.command("answerTerminal", &json::parse(&payload)?)
    };
    let look = "document.getElementById('look').textContent";
    let has = |part: &str| shows(b, app, &format!("{look}.includes('{part}')"), "true");
    has("--size:13px")?;
    desk.set("terminalFontSize", "20");
    has("--size:20px")?;
    desk.set("terminalFontFamily", "Courier");
    has("--family:\"Courier\"")?;
    desk.set("terminalFontFamily", "");
    desk.set("terminalFontSize", "13");
    has("--size:13px")?;

    // Option types a character, or escapes the key.
    answer(one, r"cat -v\r")?;
    let press = "dispatchEvent(new KeyboardEvent('keydown', {key: '\u{222b}', code: 'KeyB', altKey: true}))";
    ask(app, b.view().unwrap(), press)?;
    // A key goes through the page: the terminal shows it before the next one is sent straight to it.
    printed(b, app, "\u{222b}");
    answer(one, r"\r")?;
    printed(b, app, "M-^H");
    desk.set("terminalOptionAsMeta", "both");
    has("--size:13px")?;
    ask(app, b.view().unwrap(), press)?;
    printed(b, app, "\n^[b");
    answer(one, r"\r")?;
    answer(one, r"\u0003")?;
    let ended = |tab| {
        let ended = || b.terminal_text(tab).unwrap().matches("ready>").count() > 1;
        assert!(app.run_until(WAIT, ended), "{:?}", b.terminal_text(tab));
    };
    ended(one);

    // How much of what scrolled away is kept.
    let kept = |line: &str| b.terminal_text(one).unwrap().contains(line);
    answer(one, r"seq 1 4000\r")?;
    printed(b, app, "\n4000");
    assert!(kept("\n2\n3\n"));
    desk.set("terminalScrollbackMB", "1");
    answer(one, r"seq 5001 9000\r")?;
    printed(b, app, "\n9000");
    assert!(!kept("\n2\n3\n"));
    desk.set("terminalScrollbackMB", "10");

    // A long command tells its end out of sight, unless it is not to.
    b.choose("newTerminal");
    let two = printed(b, app, "ready>");
    assert_eq!(desk.notified(), []);
    answer(one, r"sleep 10.2\r")?;
    answer(two, r"sleep 11.5\r")?;
    b.command("switchTab", &crate::payload("id", web.unwrap()))?;

    // Meanwhile it keeps the machine awake, with the lid closed too once a daemon allows it and the battery does.
    let around = Around::install();
    let daemon = |status: &str| {
        desk.hears("keepAwakeChanged", |e| text(e, "helperStatus") == status);
    };
    let lids = || around.lids.take().last().copied();
    around.daemon.set(Some(LoginItem::Off));
    desk.set("terminalLidClosed", "true");
    daemon("enabled");
    // The command starts when its shell gets to it.
    assert!(app.run_until(WAIT, || lids() == Some(true)));
    around.power.set(Power {
        battery: Some(15),
        critically_hot: false,
    });
    desk.set("terminalLidBatteryFloor", "10");
    assert_eq!((lids(), desk.notified().len()), (None, 0));
    desk.set("terminalLidBatteryFloor", "20");
    assert_eq!(lids(), Some(false));
    let why = "The battery is below 20%.".to_owned();
    assert_eq!(desk.notified(), [("Sleep is back on".to_owned(), why)]);
    around.power.set(Power::default());
    desk.set("terminalLidClosed", "false");
    daemon("notRegistered");
    around.daemon.set(None);

    // For so long, unless it is not to.
    let quiet = || app.run_until(Duration::from_millis(700), || false);
    desk.set("terminalPreventSleep", "false");
    desk.set("terminalLidMaxHours", "0.0001");
    quiet();
    assert_eq!(desk.notified(), []);
    desk.set("terminalPreventSleep", "true");
    let told = || -> (String, String) {
        let mut told = Vec::new();
        let wait = Duration::from_secs(20);
        app.run_until(wait, || {
            told.extend(desk.notified());
            !told.is_empty()
        });
        assert_eq!(told.len(), 1, "{told:?}");
        told.remove(0)
    };
    assert_eq!(told().0, "Sleep is back on");
    desk.set("terminalLidMaxHours", "8");

    let (title, text) = told();
    assert!(
        title == "Command finished" && text.starts_with("sleep 10.2 "),
        "{title} {text}"
    );
    desk.set("terminalNotifyLongCommands", "false");
    ended(two);
    quiet();
    assert_eq!(desk.notified(), []);
    desk.set("terminalNotifyLongCommands", "true");
    for tab in [one, two] {
        b.command("closeTab", &crate::payload("id", tab))?;
    }
    Ok(())
}

pub fn exercise(b: &Browser, app: &WindowApp, root: &Path) -> Result<()> {
    let context = Context::new()?;
    let desk = Desk::new(b, app, &context)?;
    terminals(b, app, &desk, root)?;

    let url = desk::serve(|request| match request.split(' ').nth(1)? {
        "/around" => Some(("text/html", AROUND.into())),
        "/frame" => Some(("text/html", FRAME.into())),
        _ => None,
    })?;
    for (key, kept) in [
        ("true", "kept"),
        ("false", "kept third=1"),
        ("true", "kept"),
    ] {
        desk.set("preventCrossSiteTracking", key);
        desk.open(&format!("{url}around"), kept)?;
        desk.run("closeTab", "null")?;
    }

    // Four hidden pages stay awake, the last ones seen.
    let first = b.active().unwrap();
    let plain = fixture::serve(b"<!doctype html><title>Plain</title>")?;
    let mut tabs = Vec::new();
    for at in 0..6 {
        desk.open(&format!("{plain}{at}"), "Plain")?;
        tabs.push(b.active().unwrap());
    }
    app.run_until(Duration::from_millis(1500), || false);
    assert!(page::view(tabs[0]).is_some());
    desk.set("lifecyclePreset", "aggressive");
    assert!(app.run_until(WAIT, || page::view(tabs[0]).is_none()));
    assert!(tabs[1..].iter().all(|&tab| page::view(tab).is_some()));
    desk.set("lifecyclePreset", "balanced");
    for tab in tabs {
        b.command("closeTab", &crate::payload("id", tab))?;
    }
    b.command("switchTab", &crate::payload("id", first))?;

    // The menus speak the language chosen.
    let on = json::parse(&format!(r#"{{"id":"{}"}}"#, format_id(first)))?.into_owned();
    let titles = || {
        let items = b.context_menu("showTabContextMenu", &on).into_iter();
        let titles = items.filter_map(|item| match item {
            MenuItem::Item { title, .. } => Some(title),
            _ => None,
        });
        titles.collect::<Vec<_>>()
    };
    let english = titles();
    desk.set("locale", "fr");
    assert_ne!(titles(), english);
    desk.set("locale", "en");
    assert_eq!(titles(), english);

    // The shortcut heard from every app, and the icon by its name and season.
    assert!(b.hears_anywhere());
    desk.set("littleWindowHotKey", "false");
    assert!(!b.hears_anywhere());
    desk.set("littleWindowHotKey", "true");
    assert!(b.hears_anywhere());
    desk.set("seasonalAppIcon", "false");
    assert_eq!(b.icon(), "");
    desk.set("appIcon", "night");
    assert_eq!(b.icon(), "night.png");
    desk.set("appIcon", "classic");
    desk.set("seasonalAppIcon", "true");

    // Watching the devices tells the displays they are kept for.
    desk.forget("deviceSetupLoaded");
    for on in ["true", "false"] {
        desk.set("autoDeviceSwitching", on);
        desk.hears("deviceSetupLoaded", |e| {
            e.get("label").and_then(Value::as_str).is_some()
        });
    }
    desk.idle();
    Ok(())
}
