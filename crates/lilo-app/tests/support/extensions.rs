//! An extension from the folder it is loaded from to its own request to go, and the bookmarks it gives the search.
use super::{
    Browser, Result, WAIT, WindowApp,
    around::{Around, Heard, on, run, text, type_in, wait},
    menus::filled,
};
use lilo_core::handler::tabs::format_id;
use std::{fs, path::Path, time::Duration};
use stitch_sdk::{Context, json::Value, window::MenuItem};

const MANIFEST: &str = r#"{"manifest_version":3,"name":"Helper","version":"1.0",
"permissions":["bookmarks","contextMenus"],"optional_permissions":["history"],
"action":{"default_popup":"index.html"},"background":{"service_worker":"worker.js"}}"#;
const WORKER: &str = r#"chrome.runtime.onInstalled.addListener(() =>
  chrome.contextMenus.create({ id: "one", title: "One", contexts: ["action"] }));"#;
/// Each key asks for something, and the title says how it ended.
const POPUP: &str = r#"
const say = text => document.title = text;
const run = {
  p: () => chrome.permissions.request({ permissions: ["history"] }).then(on => say("permission " + on)),
  b: () => chrome.bookmarks.create({ title: "Kept", url: "https://example.com/kept" }).then(() => say("bookmarked")),
  c: () => chrome.bookmarks.create({ title: "Other", url: "https://example.com/other" }).then(() => say("bookmarked too")),
  u: () => chrome.management.uninstallSelf({ showConfirmDialog: true }),
};
document.onkeydown = e => run[e.key]?.()?.catch(error => say(error.message));
if (document.hasFocus()) say("Helper");
else addEventListener("focus", () => say("Helper"), { once: true });"#;

/// The command of an item inside the menu of the extension.
fn own_item(b: &Browser, wanted: &str) -> Option<String> {
    b.menu("extensions")
        .into_iter()
        .find_map(|item| match item {
            MenuItem::Submenu { title, items, .. } if title == "Helper" => {
                items.into_iter().find_map(|item| match item {
                    MenuItem::Item {
                        title,
                        action: stitch_sdk::window::MenuAction::Command(command),
                        ..
                    } if title == wanted => Some(command),
                    _ => None,
                })
            }
            _ => None,
        })
}

pub fn exercise(b: &Browser, app: &WindowApp, dir: &Path, around: &Around) -> Result<()> {
    let first = b.active().unwrap();
    let folder = dir.join("Helper");
    fs::create_dir(&folder)?;
    let write = |file: &str, content: &str| fs::write(folder.join(file), content);
    write("manifest.json", MANIFEST)?;
    write("worker.js", WORKER)?;
    write(
        "index.html",
        "<body tabindex=0><script src=popup.js></script>",
    )?;
    write("popup.js", POPUP)?;
    let id = || {
        let known = (1..50).map(|n| format!("unpacked-{n}"));
        let mut known = known.filter(|id| {
            let row = b.extension_row(id);
            row.is_some_and(|row| row.contains(r#""name":"Helper""#))
        });
        known.next()
    };

    // The menu asks for a folder, then says what the extension can do.
    around.did("");
    around.pick(None);
    b.choose("loadUnpackedExtension");
    assert!(around.did("confirm").is_empty(), "no folder was chosen");
    for sure in [false, true] {
        around.pick(folder.to_str());
        around.say(sure);
        b.choose("loadUnpackedExtension");
        let asked = around.did("confirm");
        assert!(asked[0].starts_with("Install Helper?|"), "{asked:?}");
        assert!(asked[0].to_lowercase().contains("bookmarks"), "{asked:?}");
        assert!(asked[0].ends_with("|Install|Cancel"), "{asked:?}");
        if !sure {
            assert_eq!(id(), None);
        }
    }
    wait(app, "the extension is not there", || id().is_some());
    let id = id().unwrap();
    wait(app, "the extension does not run", || b.extension_ready(&id));
    wait(app, "no menu of its own", || own_item(b, "One").is_some());

    let context = Context::new()?;
    let heard = Heard::new(app, &context, 1)?;
    let ours = |event: &Value<'_>| text(event, "id") == id;
    let title = |wanted: &str| {
        let shown = || {
            let state = b.extension_view().and_then(|view| view.state().ok());
            state.map(|state| state.title().to_owned())
        };
        heard.wait(wanted, || shown().as_deref() == Some(wanted));
    };
    let open = || -> Result<()> {
        b.choose(&own_item(b, "Open Popup").unwrap());
        heard.hears("extensionSurfaceChanged", ours);
        title("Helper");
        Ok(())
    };
    open()?;
    // The keys come back to the popup from the interface.
    b.window().focus_embedded(b.child(), "")?;
    type_in(b, "p")?;
    app.run_until(Duration::from_millis(300), || false);
    title("Helper");
    assert!(
        !heard
            .rest()
            .iter()
            .any(|name| name == "extensionPermissionRequested")
    );
    run(b, "focusExtensionSurface", "{}")?;
    for granted in [false, true] {
        type_in(b, "p")?;
        let asked = heard.hears("extensionPermissionRequested", |event| {
            text(event, "extensionId") == id && text(event, "extensionName") == "Helper"
        });
        let permissions = asked.get("permissions").and_then(Value::as_array).unwrap();
        assert_eq!(permissions[0].as_str(), Some("history"));
        let request = text(&asked, "requestId");
        let answer = format!(r#"{{"requestId":"{request}","granted":{granted}}}"#);
        run(b, "extensionPermissionResponse", &answer)?;
        title(&format!("permission {granted}"));
    }

    // A bookmark that cannot be written says so, and the next one that can.
    let log = dir.join("bookmarks.log");
    fs::create_dir(&log)?;
    type_in(b, "b")?;
    heard.hears("storesSaved", |event| !on(event, "saved"));
    fs::remove_dir(&log)?;
    // The search starts from nothing, then gets each change alone.
    let group = format!("bookmarks.{}", format_id(1));
    let mut sent = Vec::new();
    let mut until = |wanted: String| {
        app.run_until(WAIT, || {
            heard.drain();
            sent.extend(around.indexed.take());
            sent.contains(&wanted)
        });
        assert!(sent.contains(&wanted), "{sent:#?} without {wanted}");
        sent.clear();
    };
    until(format!("{group}|+https://example.com/kept Kept"));
    type_in(b, "c")?;
    heard.hears("storesSaved", |event| on(event, "saved"));
    title("bookmarked too");
    until(format!("{group}|+https://example.com/other Other"));
    heard.wait("what the search holds is not kept", || {
        fs::read_to_string(dir.join("spotlight")).is_ok_and(|kept| kept.contains("/other"))
    });
    run(b, "closeExtensionSurface", "{}")?;
    heard.hears("extensionSurfaceChanged", |event| event.get("id").is_none());

    // One that no longer loads is in the diagnostics, which copy as text.
    let on_it = format!(r#"{{"id":"{id}"}}"#);
    write("manifest.json", "{")?;
    run(b, "reloadExtension", &on_it)?;
    run(b, "getExtensionDiagnostics", "{}")?;
    heard.hears("extensionDiagnosticsLoaded", |event| {
        let entries = event.get("entries").and_then(Value::as_array).unwrap();
        let entry = entries
            .iter()
            .find(|entry| text(entry, "extensionId") == id);
        entry.is_some_and(|entry| {
            text(entry, "level") == "error" && !text(entry, "message").is_empty()
        })
    });
    around.did("");
    run(b, "copyExtensionDiagnostics", "{}")?;
    let copied = around.did("copy").remove(0);
    assert!(
        copied.contains(&format!("({id})")) && copied.contains("[error]"),
        "{copied}"
    );
    heard.hears("settingsActionCompleted", |event| {
        text(event, "action") == "copyExtensionDiagnostics" && text(event, "level") == "success"
    });
    write("manifest.json", MANIFEST)?;
    run(b, "reloadExtension", &on_it)?;
    heard.wait("it does not come back", || b.extension_ready(&id));

    // The settings of a window on another profile list it.
    run(
        b,
        "createSpace",
        r#"{"name":"Elsewhere","icon":"star","newProfileName":"Elsewhere"}"#,
    )?;
    assert_eq!(b.extension_row(&id), None);
    let other = format!(r#"{{"profileId":"{}"}}"#, format_id(1));
    run(b, "getProfileExtensions", &other)?;
    heard.hears("profileExtensionsLoaded", |event| {
        let rows = event.get("extensions").and_then(Value::as_array).unwrap();
        assert_eq!(text(event, "profileId"), format_id(1));
        on(event, "live") && rows.iter().any(ours)
    });
    let shown = filled(b, "spaces")
        .into_iter()
        .find(|item| item.2)
        .unwrap()
        .1;
    let space = shown.split('"').find(|part| part.len() == 36).unwrap();
    b.command("switchToRecentTab", &crate::payload("id", first))?;
    run(b, "deleteSpace", &format!(r#"{{"id":"{space}"}}"#))?;

    // It asks to go: the user is asked, by its name.
    heard.wait("no menu of its own", || own_item(b, "Open Popup").is_some());
    open()?;
    around.did("");
    for sure in [false, true] {
        around.say(sure);
        type_in(b, "u")?;
        let mut asked = Vec::new();
        heard.wait("it leaves without a question", || {
            asked.extend(around.did("confirm"));
            !asked.is_empty()
        });
        assert_eq!(asked, ["Helper||Remove|Cancel"]);
        if sure {
            heard.wait("it is still there", || b.extension_row(&id).is_none());
            assert!(b.extension_view().is_none(), "its popup outlives it");
        } else {
            title("User canceled uninstall");
        }
    }
    assert!(folder.exists(), "the user's own folder stays");
    drop(heard);
    Ok(())
}
