use super::{
    Browser, Result, Value, WAIT, WindowApp,
    around::{Heard, text},
    json,
};
use std::{fs, path::Path};
use stitch_sdk::{
    Context,
    window::{MenuAction, MenuItem},
};

const SIDEBAR: &[u8] = include_bytes!("../../../lilo-store/fuzz/corpus/arc/sidebar.json");

/// The spaces the menu lists, with the command that shows each.
fn spaces(b: &Browser) -> Vec<(String, String)> {
    let mut spaces = Vec::new();
    for item in b.menu("spaces") {
        if let MenuItem::Item {
            title,
            action: MenuAction::Command(command),
            ..
        } = item
        {
            spaces.push((title, command));
        }
    }
    spaces
}

/// An invented Arc of an invented user becomes spaces of the window's profile, and a second import adds nothing.
pub fn exercise(b: &Browser, app: &WindowApp, root: &Path) -> Result<()> {
    let home = root.join("home");
    let arc = home.join("Library/Application Support/Arc");
    fs::create_dir_all(home.join("Applications/Arc.app"))?;
    fs::create_dir_all(arc.join("User Data/Default"))?;
    fs::write(arc.join("StorableSidebar.json"), SIDEBAR)?;
    b.import_from(&home);
    let before = spaces(b);
    let selection = json::parse(
        r#"{"selections":[{"sourceId":"arc","profileId":"Default","kinds":["tabs"],"extensionIds":[]}]}"#,
    )?;
    let imported = || {
        let mut now = spaces(b);
        now.retain(|space| !before.contains(space));
        now
    };
    let context = Context::new()?;
    let heard = Heard::new(app, &context, 1)?;
    for _ in 0..2 {
        b.command("scanImportSources", &Value::Null)?;
        b.command("runImport", &selection)?;
        let of_step = |event: &Value<'_>| {
            let step = ["sourceId", "profileId", "kind"].map(|key| text(event, key).to_owned());
            step == ["arc", "Default", "tabs"]
        };
        heard.hears("importProgress", of_step);
        heard.hears("importFinished", |event| {
            let steps = event.get("summary").and_then(Value::as_array).unwrap();
            assert!(steps.len() == 1 && steps[0].get("error").is_none());
            let imported = steps[0].get("imported").and_then(Value::as_i64);
            of_step(&steps[0]) && imported.is_some()
        });
        assert!(
            app.run_until(WAIT, || imported().len() == 3),
            "{:?}",
            imported()
        );
        app.run_until(std::time::Duration::from_millis(100), || false);
    }
    drop(heard);
    // Nothing is offered any more.
    b.command("scanImportSources", &Value::Null)?;
    b.command("closeImport", &Value::Null)?;
    b.command("runImport", &selection)?;
    app.run_until(std::time::Duration::from_millis(100), || false);
    let imported = imported();
    assert_eq!(imported.len(), 3);
    for (_, command) in imported {
        let id = command.split('"').find(|part| part.len() == 36).unwrap();
        b.command("deleteSpace", &json::parse(&format!(r#"{{"id":"{id}"}}"#))?)?;
    }
    assert_eq!(spaces(b), before);
    assert!(b.menu_state("reportBrokenPage").unwrap().enabled);
    b.command("getUpdaterStatus", &Value::Null)?;
    b.command("dismissWhatsNew", &Value::Null)
}
