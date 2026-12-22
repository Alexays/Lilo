//! The commands of the settings, the menus and the address bar, on the extension "Popup" and on one that calls back.
use super::super::{around, fixture};
use super::{Browser, Path, Result, Value, WAIT, WindowApp, fs, json};
use crate::restore::probe;
use stitch_sdk::{
    Context,
    window::{MenuAction, MenuItem},
};

const ID: &str = "unpacked-2";
/// Each event the worker hears, and what it finds out, comes back as its badge.
const WORKER: &str = r#"
const show = text => chrome.action.setBadgeText({ text });
chrome.runtime.onInstalled.addListener(() =>
  chrome.contextMenus.create({ id: "count", title: "Count tabs", contexts: ["action"] }));
chrome.contextMenus.onClicked.addListener(async () =>
  show("tabs" + (await chrome.tabs.query({ active: true, currentWindow: true })).length));
chrome.commands.onCommand.addListener(async name => {
  show(name);
  if (name === "find") return chrome.search.query({ text: "red rose", disposition: "NEW_TAB" });
  if (name !== "debug") return;
  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
  await chrome.debugger.attach({ tabId: tab.id }, "1.3"); });
chrome.action.onClicked.addListener(async () =>
  show("allowed " + await chrome.permissions.request({ permissions: ["bookmarks"] })));
chrome.debugger.onDetach.addListener((_, reason) => show(reason));
chrome.omnibox.onInputStarted.addListener(() => show("started"));
chrome.omnibox.onInputChanged.addListener((text, suggest) => {
  suggest([{ content: text, description: text }]); show("changed " + text); });
chrome.omnibox.onInputEntered.addListener(text => show("entered " + text));
chrome.omnibox.onInputCancelled.addListener(() => show("cancelled"));
chrome.omnibox.onDeleteSuggestion.addListener(text => show("deleted " + text));
"#;

fn send(b: &Browser, action: &str, payload: &str) -> Result<()> {
    b.command(action, &json::parse(payload)?)
}

fn field(b: &Browser, id: &str, key: &str) -> Option<Value<'static>> {
    let row = b.extension_row(id)?;
    let row = json::parse(&row).ok()?;
    row.get(key).cloned().map(Value::into_owned)
}

fn command(items: &[MenuItem], wanted: &str) -> Option<String> {
    items.iter().find_map(|item| match item {
        MenuItem::Item {
            title,
            action: MenuAction::Command(command),
            ..
        } if title == wanted => Some(command.clone()),
        MenuItem::Submenu { items, .. } => command(items, wanted),
        _ => None,
    })
}

pub fn exercise(b: &Browser, app: &WindowApp, dir: &Path) -> Result<()> {
    let on = format!(r#"{{"id":"{ID}"}}"#);
    send(b, "disableExtension", &on)?;
    assert!(!b.extension_ready(ID));
    assert_eq!(field(b, ID, "isEnabled"), Some(Value::Bool(false)));
    for action in ["enableExtension", "reloadExtension"] {
        send(b, action, &on)?;
        assert!(app.run_until(WAIT, || b.extension_ready(ID)), "{action}");
    }
    let hosts = format!(r#"{{"id":"{ID}","hosts":["https://www.a.example/x"]}}"#);
    send(b, "setExtensionSiteAccess", &hosts)?;
    let access = field(b, ID, "siteAccess").unwrap();
    assert_eq!(access.to_string(), r#"["a.example"]"#);
    let allowed = format!(r#"{{"id":"{ID}","allowed":true}}"#);
    for (action, key) in [
        ("setExtensionPrivateAccess", "allowsPrivateAccess"),
        ("setExtensionUserScripts", "allowsUserScripts"),
    ] {
        send(b, action, &allowed)?;
        assert_eq!(field(b, ID, key), Some(Value::Bool(true)), "{action}");
    }
    assert!(app.run_until(WAIT, || b.extension_ready(ID)));
    // What there is no request, dialog or other profile for changes nothing.
    send(b, "acceptExtensionHostAccessRequest", &on)?;
    send(
        b,
        "extensionPermissionResponse",
        r#"{"requestId":"99","granted":true}"#,
    )?;
    send(b, "getProfileExtensions", r#"{"profileId":"","live":true}"#)?;
    for action in ["getExtensionDiagnostics", "clearExtensionDiagnostics"] {
        b.command(action, &Value::Null)?;
    }
    for _ in 0..2 {
        send(b, "toggleBlockerAllowlist", r#"{"host":"a.example"}"#)?;
    }
    let store = r#"{"path":"https://chromewebstore.google.com/detail/x"}"#;
    send(b, "installExtension", store)?;

    let menu = b.context_menu("showExtensionContextMenu", &json::parse(&on)?);
    assert!(
        command(&menu, "Remove…")
            .unwrap()
            .contains("extensionMenuAction")
    );
    let menu = b.menu("extensions");
    b.choose(&command(&menu, "Popup").unwrap());
    assert!(app.run_until(WAIT, || b.extension_view().is_some()));
    b.command("closeExtensionSurface", &Value::Null)?;
    assert_eq!(
        command(&menu, "Manage Extensions").as_deref(),
        Some("openExtensions")
    );
    assert!(
        command(&menu, "Add Extension…")
            .unwrap()
            .contains("createTab")
    );
    // No extension comes from the store here, so nothing is asked of it.
    let context = Context::new()?;
    let mut observer = probe::watch(&context)?;
    b.choose(&command(&menu, "Check for Extension Updates").unwrap());
    probe::wait(app, &mut observer, "extensionsChanged", |event| {
        let last = event.get("updateCheck").and_then(|c| c.get("lastCheck"));
        last.and_then(Value::as_f64).is_some_and(|last| last > 0.)
    });
    // A folder of the user is never replaced.
    send(b, "updateExtension", &on)?;
    probe::wait(app, &mut observer, "extensionActionCompleted", |event| {
        event.get("action").and_then(Value::as_str) == Some("update")
            && event.get("success") == Some(&Value::Bool(false))
    });
    drop(observer);
    assert!(b.extension_ready(ID));
    calls(b, app, dir)
}

fn calls(b: &Browser, app: &WindowApp, dir: &Path) -> Result<()> {
    let path = dir.join("Calls");
    fs::create_dir(&path)?;
    fs::write(
        path.join("manifest.json"),
        r#"{"manifest_version":3,"name":"Calls","version":"1.0","permissions":["contextMenus","tabs","debugger","search"],"optional_permissions":["bookmarks"],"action":{},
"background":{"service_worker":"worker.js"},"omnibox":{"keyword":"docs"},"commands":{"run":{"description":"Run"}}}"#,
    )?;
    fs::write(path.join("worker.js"), WORKER)?;
    let id = b.load_unpacked(&path)?;
    assert!(app.run_until(WAIT, || b.extension_ready(&id)));
    let badge = |text: &str| {
        let shown = || field(b, &id, "badgeText").is_some_and(|badge| badge.as_str() == Some(text));
        assert!(
            app.run_until(WAIT, shown),
            "{text}: {:?}",
            b.extension_row(&id)
        );
    };
    let count = || command(&b.menu("extensions"), "Count tabs");
    assert!(app.run_until(WAIT, || count().is_some()));
    b.choose(&count().unwrap());
    badge("tabs1");
    let button = format!(r#"{{"id":"{id}","pinned":true}}"#);
    let button = b.context_menu("showExtensionContextMenu", &json::parse(&button)?);
    assert_eq!(command(&button, "Count tabs"), count());
    let keys = format!(r#"{{"id":"{id}","command":"run","key":"9","modifiers":786432}}"#);
    send(b, "setExtensionCommandShortcut", &keys)?;
    let commands = field(b, &id, "commands").unwrap();
    assert!(commands.to_string().contains(r#""key":"9""#));
    send(
        b,
        "extensionCommand",
        &format!(r#"{{"id":"{id}","command":"run"}}"#),
    )?;
    badge("run");
    let url = fixture::serve(b"<!doctype html><title>Results</title>")?;
    let engine = format!(r#"[{{"id":"mine","name":"Mine","urlTemplate":"{url}find?%s"}}]"#);
    let set = |key: &str, value: &str| around::set(b, key, value);
    set("searchEngines", &engine);
    set("searchEngine", "mine");
    let before = b.active();
    send(
        b,
        "extensionCommand",
        &format!(r#"{{"id":"{id}","command":"find"}}"#),
    )?;
    super::super::loaded(b, app, "/find?red%20rose", "Results");
    assert_ne!(b.active(), before);
    b.command("closeTab", &Value::Null)?;
    set("searchEngine", "google");
    set("searchEngines", "");
    let context = Context::new()?;
    let mut observer = probe::watch(&context)?;
    for granted in [false, true] {
        // Only a click on its button lets a worker ask.
        send(b, "openExtensionPopup", &format!(r#"{{"id":"{id}"}}"#))?;
        let mut request = String::new();
        probe::wait(
            app,
            &mut observer,
            "extensionPermissionRequested",
            |event| {
                let asked = event.get("permissions").map(ToString::to_string);
                assert_eq!(asked.as_deref(), Some(r#"["bookmarks"]"#));
                let named = event.get("requestId").and_then(Value::as_str);
                named.unwrap_or_default().clone_into(&mut request);
                true
            },
        );
        let answer = format!(r#"{{"requestId":"{request}","granted":{granted}}}"#);
        send(b, "extensionPermissionResponse", &answer)?;
        badge(&format!("allowed {granted}"));
    }
    let mut debuggers = |count| {
        let mut first = String::new();
        probe::wait(app, &mut observer, "extensionDebuggers", |event| {
            let rows = event.get("debuggers").and_then(Value::as_array);
            let rows = rows.unwrap_or_default();
            let id = rows.first().and_then(|row| row.get("id")?.as_str());
            id.unwrap_or_default().clone_into(&mut first);
            rows.len() == count
        });
        first
    };
    send(
        b,
        "extensionCommand",
        &format!(r#"{{"id":"{id}","command":"debug"}}"#),
    )?;
    let owner = debuggers(1);
    assert!(owner.ends_with(&format!("/{id}")), "{owner}");
    b.command("getExtensionDebuggers", &Value::Null)?;
    assert_eq!(debuggers(1), owner);
    send(
        b,
        "cancelExtensionDebugging",
        &format!(r#"{{"id":"{owner}"}}"#),
    )?;
    debuggers(0);
    badge("canceled_by_user");
    for (action, fields, told) in [
        ("omniboxInputStarted", r#""query":"docs ""#, "started"),
        ("omniboxInputChanged", r#""query":"docs a""#, "changed a"),
        (
            "omniboxDeleteSuggestion",
            r#""query":"docs a","text":"a""#,
            "deleted a",
        ),
        ("omniboxInputCancelled", r#""query":"""#, "cancelled"),
        ("omniboxInputEntered", r#""query":"docs b""#, "entered b"),
    ] {
        send(b, action, &format!(r#"{{"sessionId":"s",{fields}}}"#))?;
        badge(told);
    }
    send(b, "uninstallExtension", &format!(r#"{{"id":"{id}"}}"#))?;
    assert_eq!(b.extension_row(&id), None);
    assert!(path.exists(), "the user's own folder stays");
    Ok(())
}
