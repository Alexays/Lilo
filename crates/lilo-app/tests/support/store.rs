//! Extensions from a loopback stand-in of the Chrome Web Store, whose one extension, Clock, is signed with a key of its
//! own: asked for as the interface does, as the store's page does and by an import, then updated.
use super::{Browser, Result, WAIT, WindowApp, desk, json::Value};
use desk::{Desk, text};
use std::{
    fs,
    path::Path,
    sync::{Arc, Mutex},
};
use stitch_sdk::Context;

/// The id Chrome makes of the key.
const CLOCK: &str = "iljfcmadmaoogkaiocphdpijogenjdde";
const KEY: &str = include_str!("store/clock.key");
const FIRST: &[u8] = include_bytes!("store/clock-1.crx");
const SECOND: &[u8] = include_bytes!("store/clock-2.crx");
/// Bitwarden's, one of the password managers of the onboarding. The stand-in does not have it.
const MANAGER: &str = "nngceckbapebfimnlniiiahkandclblb";
const TABS: &str = "See the list and content of your open tabs";

/// What the store has: the version of Clock, and the packages asked for.
struct Shelf {
    newer: bool,
    asked: Vec<String>,
}

fn answer(shelf: &Mutex<Shelf>, request: &str) -> Option<(&'static str, Vec<u8>)> {
    let path = request.split(' ').nth(1)?;
    if !path.contains("clients2.google.com/service/update2/crx?") {
        return None;
    }
    let (_, id) = path.split_once("x=id%3D")?;
    let id = id.get(..32)?;
    let mut shelf = shelf.lock().unwrap();
    if path.contains("response=updatecheck") {
        let version = if shelf.newer { "2.0" } else { "1.0" };
        drop(shelf);
        let found = format!(
            r#"<gupdate><app appid="{id}" status="ok"><updatecheck status="ok" version="{version}"/></app></gupdate>"#
        );
        return Some(("text/xml", found.into()));
    }
    shelf.asked.push(id.to_owned());
    let package = if shelf.newer { SECOND } else { FIRST };
    drop(shelf);
    (id == CLOCK).then(|| ("application/x-chrome-extension", package.to_vec()))
}

fn version(b: &Browser) -> Option<String> {
    let row = b.extension_row(CLOCK)?;
    let row = stitch_sdk::json::parse(&row).ok()?;
    Some(text(&row, "version").to_owned())
}

pub fn exercise(b: &Browser, app: &WindowApp, dir: &Path, root: &Path) -> Result<()> {
    let shelf = Arc::new(Mutex::new(Shelf {
        newer: false,
        asked: Vec::new(),
    }));
    let served = Arc::clone(&shelf);
    let url = desk::serve(move |request| answer(&served, request))?;
    let context = Context::new()?;
    let desk = Desk::new(b, app, &context)?;
    desk.web(&url);
    let copies = dir.join("Extensions");
    let front = b.active();
    let asked = || std::mem::take(&mut shelf.lock().unwrap().asked);
    let ready = || app.run_until(WAIT, || b.extension_ready(CLOCK));
    // As the address bar on a page of the store and the onboarding's password managers do.
    let ask = |id: &str| {
        let page = format!(r#"{{"path":"https://chromewebstore.google.com/detail/{id}"}}"#);
        desk.run("installExtension", &page)
    };
    let ended = |id: &str| {
        let ended = desk.hears("extensionActionCompleted", |e| {
            text(e, "action") == "install"
        });
        assert_eq!(text(&ended, "id"), id);
        let done = ended.get("success") == Some(&Value::Bool(true));
        (done, text(&ended, "error").to_owned())
    };
    let uninstall = || {
        desk.run("uninstallExtension", &format!(r#"{{"id":"{CLOCK}"}}"#))?;
        assert!(!copies.join(CLOCK).exists() && version(b).is_none());
        Result::Ok(())
    };

    // A package another key signed never gets as far as the question.
    ask(CLOCK)?;
    let (done, error) = ended(CLOCK);
    assert!(!done && error.contains(CLOCK), "{error}");
    desk.trust(KEY);
    desk.pick(None);
    ask(CLOCK)?;
    assert!(desk.takes("confirm").0.contains(TABS));
    assert_eq!(ended(CLOCK), (false, String::new()));
    assert!(version(b).is_none());
    assert_eq!(fs::read_dir(&copies)?.count(), 0, "nothing is left of it");
    ask(MANAGER)?;
    let (done, error) = ended(MANAGER);
    assert!(!done && error.contains(MANAGER), "{error}");
    assert_eq!(asked(), [CLOCK, CLOCK, MANAGER]);
    desk.pick(Some("Install"));
    // Asked twice, it comes once.
    ask(CLOCK)?;
    ask(CLOCK)?;
    desk.takes("confirm");
    assert_eq!(ended(CLOCK), (true, String::new()));
    assert_eq!(ended(CLOCK), (true, String::new()));
    assert!(ready() && copies.join(CLOCK).is_dir());
    assert_eq!(asked(), [CLOCK]);
    let row = b.extension_row(CLOCK).unwrap();
    assert!(row.contains(&format!("google.com/detail/{CLOCK}")), "{row}");
    super::loaded(b, app, "/welcome.html", "Welcome");
    b.command("closeTab", &Value::Null)?;

    // The store has a newer one, which asks for nothing more.
    shelf.lock().unwrap().newer = true;
    desk.set("autoUpdateExtensions", "false");
    desk.forget("extensionsChanged");
    desk.run("checkExtensionUpdates", "null")?;
    desk.hears("extensionsChanged", |event| {
        let listed = event
            .get("updateCheck")
            .and_then(|check| check.get("available"));
        listed.and_then(Value::as_i64) == Some(1)
    });
    assert_eq!(version(b).as_deref(), Some("1.0"));
    desk.set("autoUpdateExtensions", "true");
    desk.forget("extensionsChanged");
    desk.run("checkExtensionUpdates", "null")?;
    desk.hears("extensionsChanged", |event| {
        let updated = event
            .get("updateCheck")
            .and_then(|check| check.get("updated"));
        updated.and_then(Value::as_i64) == Some(1)
    });
    assert!(ready());
    assert_eq!(version(b).as_deref(), Some("2.0"));
    desk.idle();
    assert_eq!(b.active(), front, "an update is not an install");
    uninstall()?;
    asked();

    page(b, &desk)?;
    assert!(ready());
    assert_eq!(asked(), [CLOCK]);
    super::loaded(b, app, "/welcome.html", "Welcome");
    b.command("closeTab", &Value::Null)?;
    uninstall()?;

    import(b, app, &desk, root)?;
    assert!(ready());
    assert_eq!(asked(), [CLOCK, MANAGER]);
    uninstall()?;
    desk.set("pinnedExtensions", "");
    desk.idle();
    assert_eq!(b.active(), front);
    Ok(())
}

/// The calls of the button on the store's page, which only the store's own address can make.
fn page(b: &Browser, desk: &Desk<'_>) -> Result<()> {
    let manifest = r#"{\"manifest_version\":3,\"name\":\"Clock\",\"version\":\"2.0\",\"permissions\":[\"tabs\"]}"#;
    let details = format!(r#"[{{"id":"{CLOCK}","manifest":"{manifest}"}}]"#);
    let begin = || b.store_page("webstorePrivate.beginInstallWithManifest3", &details);
    let complete = || {
        b.store_page(
            "webstorePrivate.completeInstall",
            &format!(r#"["{CLOCK}"]"#),
        )
    };
    desk.pick(None);
    begin()?;
    assert!(desk.takes("confirm").0.contains(TABS));
    complete()?;
    desk.idle();
    assert!(version(b).is_none(), "the user said no");
    desk.pick(Some("Install"));
    begin()?;
    desk.takes("confirm");
    complete()
}

/// An invented Chrome has Clock, pinned, and an extension the store no longer has.
fn import(b: &Browser, app: &WindowApp, desk: &Desk<'_>, root: &Path) -> Result<()> {
    let home = root.join("chrome-home");
    let profile = home.join("Library/Application Support/Google/Chrome/Default");
    fs::create_dir_all(home.join("Applications/Google Chrome.app"))?;
    for (id, name) in [(CLOCK, "Clock"), (MANAGER, "Gone")] {
        let kept = profile.join("Extensions").join(id).join("1.0_0");
        fs::create_dir_all(&kept)?;
        let manifest = format!(
            r#"{{"manifest_version":3,"name":"{name}","version":"1.0","update_url":"https://clients2.google.com/service/update2/crx"}}"#
        );
        fs::write(kept.join("manifest.json"), manifest)?;
    }
    fs::write(profile.join("Bookmarks"), r#"{"roots":{}}"#)?;
    let pinned = format!(r#"{{"extensions":{{"pinned_extensions":["{MANAGER}","{CLOCK}"]}}}}"#);
    fs::write(profile.join("Preferences"), pinned)?;
    b.import_from(&home);
    desk.run("scanImportSources", "null")?;
    let offered = desk.hears("importSourcesLoaded", |_| true).to_string();
    let listed = format!(
        r#""extensions":[{{"id":"{CLOCK}","name":"Clock"}},{{"id":"{MANAGER}","name":"Gone"}}]"#
    );
    assert!(offered.contains(&listed), "{offered}");

    let front = b.active();
    desk.forget("browserStatePatch");
    let selection = format!(
        r#"{{"selections":[{{"sourceId":"chrome","profileId":"Default","kinds":["extensions"],"extensionIds":["{CLOCK}","{MANAGER}"]}}]}}"#
    );
    desk.run("runImport", &selection)?;
    for step in 0..2 {
        let told = desk.hears("importProgress", |_| true);
        let at = |key| told.get(key).and_then(Value::as_i64);
        assert_eq!((at("done"), at("total")), (Some(step), Some(2)));
    }
    let ended = desk.hears("importFinished", |_| true).to_string();
    let summary = r#""kind":"extensions","imported":1,"error":"other""#;
    assert!(ended.contains(summary), "{ended}");
    desk.hears("settingsLoaded", |event| {
        let settings = event.get("settings");
        settings.is_some_and(|settings| text(settings, "pinnedExtensions") == CLOCK)
    });
    // Its welcome page opens behind the import.
    desk.hears("browserStatePatch", |event| {
        event.to_string().contains("/welcome.html")
    });
    assert_eq!(b.active(), front);
    desk.run("closeImport", "null")?;
    b.choose("tab.select9");
    super::loaded(b, app, "/welcome.html", "Welcome");
    b.command("closeTab", &Value::Null)
}
