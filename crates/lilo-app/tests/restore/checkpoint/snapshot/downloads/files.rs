use super::{Browser, Path, Result, WAIT, WindowApp, fs, probe};
use stitch_sdk::{
    ScriptedPage,
    json::{self, Value},
    window::{MenuAction, MenuItem},
};

/// Waits for the event `name` that `seen` accepts.
fn wait(
    app: &WindowApp,
    page: &mut ScriptedPage<'_>,
    name: &str,
    mut seen: impl FnMut(&Value<'_>) -> bool,
) {
    let mut found = false;
    let arrived = app.run_until(WAIT, || {
        probe::drain(page, |msg| {
            found |= msg.get("event").and_then(Value::as_str) == Some(name) && seen(msg);
        })
        .unwrap();
        found
    });
    assert!(arrived, "no {name}");
}

/// Files deleted behind the list and from it, then the profile's permissions and sizes.
pub(super) fn check(
    b: &Browser,
    app: &WindowApp,
    page: &mut ScriptedPage<'_>,
    dir: &Path,
) -> Result<()> {
    let path = dir.join("report (1).txt");
    fs::remove_file(&path)?;
    for action in ["openDownload", "removeDownloadFile"] {
        let (w, h) = b.window().content_size();
        b.window()
            .dispatch_ui_mouse_click(b.child(), w * 0.65, h * 0.5)?;
        let mut id = 0;
        wait(app, page, "downloadUpdated", |msg| {
            id = msg.get("id").and_then(Value::as_i64).unwrap();
            msg.get("state").and_then(Value::as_str) == Some("complete")
        });
        assert!(path.exists());
        let row = json::parse(&format!(r#"{{"id":{id}}}"#))?.into_owned();
        let menu = b.context_menu("showDownloadContextMenu", &row);
        let Some(MenuItem::Item {
            action: MenuAction::Command(open),
            ..
        }) = menu.first()
        else {
            panic!("{menu:?}");
        };
        assert!(open.contains("downloadMenuAction"), "{open}");
        // Opening a file that is there would start another app.
        if action == "openDownload" {
            fs::remove_file(&path)?;
        }
        b.command(action, &row)?;
        wait(app, page, "downloadUpdated", |msg| {
            msg.get("id").and_then(Value::as_i64) == Some(id)
                && matches!(msg.get("fileMissing"), Some(Value::Bool(true)))
        });
        assert!(!path.exists());
        assert!(b.context_menu("showDownloadContextMenu", &row).len() < menu.len());
        b.command("eraseDownload", &row)?;
    }

    b.command("allowPopups", &Value::Null)?;
    b.command("getSitePermissions", &Value::Null)?;
    wait(app, page, "sitePermissionsLoaded", |msg| {
        let list = msg.get("permissions").and_then(Value::as_array).unwrap();
        list.iter()
            .any(|p| p.get("type").and_then(Value::as_str) == Some("popups"))
    });
    b.command("getBrowsingDataSizes", &Value::Null)?;
    wait(app, page, "browsingDataSizesLoaded", |msg| {
        msg.get("historyEntries").and_then(Value::as_i64) > Some(0)
    });
    b.command("getWebsiteData", &Value::Null)?;
    wait(app, page, "websiteDataLoaded", |_| true);
    b.command(
        "removeWebsiteData",
        &json::parse(r#"{"name":"127.0.0.1"}"#)?,
    )?;
    wait(app, page, "websiteDataLoaded", |msg| {
        let sites = msg.get("sites").and_then(Value::as_array).unwrap();
        let name = |site: &Value<'_>| site.get("name").and_then(Value::as_str) == Some("127.0.0.1");
        !sites.iter().any(name)
    });
    b.command("getContentBlockerStatus", &Value::Null)?;
    wait(app, page, "contentBlockerStatus", |msg| {
        msg.get("lists").and_then(Value::as_i64) == Some(0)
    });
    // The engine's part ends later, the history's alone at once: each answers its dialog.
    for kinds in [r#""cache""#, ""] {
        let ask = format!(r#"{{"kinds":[{kinds}],"range":"hour"}}"#);
        b.command("clearBrowsingData", &json::parse(&ask)?)?;
        wait(app, page, "settingsActionCompleted", |msg| {
            let text = |key| msg.get(key).and_then(Value::as_str);
            text("action") == Some("clearBrowsingData") && text("level") == Some("success")
        });
    }
    Ok(())
}
